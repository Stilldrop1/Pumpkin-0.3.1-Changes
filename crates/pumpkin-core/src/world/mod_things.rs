//! What mods make or start in a world besides single changes: boss bars, menus, areas that stay
//! loaded, explosions, loot and features. None of it is saved, so it is gone after a restart.
use super::World;
use super::bossbar::{Bossbar, BossbarColor, BossbarDivisions, BossbarFlags};
use super::explosion::ExplosionInteraction;
use super::generation_cache::WorldGenerationCache;
use super::loot::LootContextParameters;
use super::mod_requests::RequestRefusal;
use crate::block::entities::mod_stores::StoresBlockEntity;
use crate::command::CommandSender;
use crate::command::context::command_source::CommandSource;
use crate::entity::player::Player;
use crate::mods::fields::{Input, Value};
use crate::mods::hooks::Call;
use crate::plugin::api::gui::{PluginGui, PluginInventory, PluginScreenHandler};
use crate::stores::menu::{self, Layout, Shown, StoreScreenHandler};
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::placed_feature::PlacedFeature;
use pumpkin_data::screen::WindowType;
use pumpkin_inventory::Inventory;
use pumpkin_inventory::screen_handler::ScreenHandler;
use pumpkin_protocol::java::server::play::{SClickSlot, SlotActionType};
use pumpkin_util::math::{position::BlockPos, vector2::Vector2, vector3::Vector3};
use pumpkin_util::random::{RandomGenerator, xoroshiro128::Xoroshiro};
use pumpkin_util::text::TextComponent;
use pumpkin_world::generation::feature::pack_features;
use pumpkin_world::generation::feature::placed_features::Feature;
use pumpkin_world::generation::height_limit::HeightLimitView;
use rustc_hash::{FxHashMap, FxHashSet};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tracing::warn;
use uuid::Uuid;

/// The most chunks that the areas of one mod can have in a world.
const MAX_HELD_CHUNKS: usize = 1024;
const MAX_BARS: usize = 1024;
const MAX_AREA_RADIUS: u8 = 15;
const MAX_POWER: f32 = 128.0;

/// Whose stores a screen shows.
#[derive(Clone, Copy, Debug)]
pub enum Place {
    Block(BlockPos),
    /// A slot of the player.
    Slot(u32),
    Mob(Uuid),
}

/// Something that a mod asks for. Names belong to the mod that uses them.
#[derive(Clone)]
pub enum ModAction {
    /// Shows a boss bar, or changes the one with this name.
    ShowBar {
        name: String,
        title: TextComponent,
        health: f32,
        /// The places of the color and of the division in the lists of vanilla.
        look: (u8, u8),
        flags: u8,
        players: Vec<Uuid>,
        /// The bar goes away with this entity.
        owner: Option<Uuid>,
    },
    HideBar {
        name: String,
    },
    /// The mod is asked about clicks and is told when the menu is closed.
    OpenMenu {
        name: String,
        player: Uuid,
        title: TextComponent,
        rows: u8,
        items: Vec<ItemStack>,
        /// Whether players can take items out and put them in.
        moves: (bool, bool),
        /// The menu closes with this entity.
        owner: Option<Uuid>,
    },
    /// Shows the stores of a block, a mob or an item. The mod hears of clicks, buttons and closing.
    OpenStores {
        name: String,
        player: Uuid,
        title: TextComponent,
        place: Place,
        layout: Layout,
    },
    /// Keeps the chunks around a place loaded, for some ticks or until it is let go.
    HoldArea {
        name: String,
        position: BlockPos,
        radius: u8,
        ticks: Option<u32>,
    },
    ReleaseArea {
        name: String,
    },
    Explode {
        position: Vector3<f64>,
        power: f32,
        breaks_blocks: bool,
        source: Option<Uuid>,
    },
    /// Drops what a loot table gives.
    RollLoot {
        table: String,
        position: Vector3<f64>,
        tool: Option<ItemStack>,
        luck: f32,
        entity: Option<Uuid>,
    },
    PlaceFeature {
        name: String,
        position: BlockPos,
    },
    /// Runs a command with the rights of a data pack function.
    Command {
        text: String,
        position: Vector3<f64>,
    },
}

struct Bar {
    shown: Bossbar,
    players: Vec<Uuid>,
    owner: Option<Uuid>,
}

struct Area {
    chunks: Vec<Vector2<i32>>,
    /// The age of the world when it is let go.
    end: Option<i64>,
}

struct Menu {
    /// The name with the id of the mod in front.
    name: String,
    player: Uuid,
    owner: Option<Uuid>,
    inventory: Arc<dyn Inventory>,
    screen: Arc<Mutex<dyn ScreenHandler>>,
}

impl Menu {
    fn is_open(&self, player: &Player) -> bool {
        let current = player.current_screen_handler.lock();
        Arc::ptr_eq(
            &current.unwrap_or_else(PoisonError::into_inner),
            &self.screen,
        )
    }

    fn call(&self, hook: &str, world: &World) -> Call {
        let slots = (0..self.inventory.size()).map(|slot| self.inventory.get_stack(slot));
        let slots: Vec<_> = slots.collect();
        let call = Call::new(hook).with(world).with(&self.player);
        call.with(&slots)
    }
}

type Named<T> = FxHashMap<(String, String), T>;

#[derive(Default)]
pub(super) struct ModThings {
    bars: Mutex<Named<Bar>>,
    areas: Mutex<Named<Area>>,
    menus: Mutex<Vec<Arc<Menu>>>,
}

fn lock<T>(things: &Mutex<T>) -> MutexGuard<'_, T> {
    things.lock().unwrap_or_else(PoisonError::into_inner)
}

const fn menu_type(rows: u8) -> Option<WindowType> {
    Some(match rows {
        1 => WindowType::Generic9x1,
        2 => WindowType::Generic9x2,
        3 => WindowType::Generic9x3,
        4 => WindowType::Generic9x4,
        5 => WindowType::Generic9x5,
        6 => WindowType::Generic9x6,
        _ => return None,
    })
}

const fn look((color, division): (u8, u8)) -> Option<(BossbarColor, BossbarDivisions)> {
    let color = match color {
        0 => BossbarColor::Pink,
        1 => BossbarColor::Blue,
        2 => BossbarColor::Red,
        3 => BossbarColor::Green,
        4 => BossbarColor::Yellow,
        5 => BossbarColor::Purple,
        6 => BossbarColor::White,
        _ => return None,
    };
    let division = match division {
        0 => BossbarDivisions::NoDivision,
        1 => BossbarDivisions::Notches6,
        2 => BossbarDivisions::Notches10,
        3 => BossbarDivisions::Notches12,
        4 => BossbarDivisions::Notches20,
        _ => return None,
    };
    Some((color, division))
}

fn area(position: BlockPos, radius: u8) -> impl Iterator<Item = Vector2<i32>> {
    let (middle, radius) = (position.chunk_position(), i32::from(radius));
    (-radius..=radius).flat_map(move |x| {
        (-radius..=radius).map(move |z| Vector2::new(middle.x + x, middle.y + z))
    })
}

impl World {
    /// Whether this can be done now. Nothing is changed.
    pub(super) fn check_mod_action(
        &self,
        mod_id: &str,
        action: &ModAction,
    ) -> Result<(), RequestRefusal> {
        let there = |id: &Uuid| {
            let entity = self.get_entity_by_uuid(*id);
            let there = entity.is_some_and(|entity| !entity.get_entity().is_removed());
            there.then_some(()).ok_or(RequestRefusal::NoEntity)
        };
        let loaded = |position: BlockPos| {
            let fits = self.is_in_build_limit(position) && self.is_loaded(&position);
            fits.then_some(()).ok_or(RequestRefusal::NoPlace)
        };
        let number = |fits: bool| fits.then_some(()).ok_or(RequestRefusal::BadNumber);
        match action {
            ModAction::ShowBar {
                name,
                health,
                look: parts,
                players,
                owner,
                ..
            } => {
                number((0.0..=1.0).contains(health) && look(*parts).is_some())?;
                players.iter().chain(owner).try_for_each(there)?;
                let bars = lock(&self.mod_things.bars);
                let known = bars.contains_key(&(mod_id.to_owned(), name.clone()));
                if !known && bars.len() >= MAX_BARS {
                    return Err(RequestRefusal::Full);
                }
            }
            ModAction::OpenMenu {
                player,
                rows,
                items,
                owner,
                ..
            } => {
                number(menu_type(*rows).is_some() && items.len() <= usize::from(*rows) * 9)?;
                self.get_player_by_uuid(*player)
                    .ok_or(RequestRefusal::NoEntity)?;
                owner.iter().try_for_each(there)?;
            }
            ModAction::OpenStores {
                player,
                place,
                layout,
                ..
            } => {
                let player = self.get_player_by_uuid(*player);
                let player = player.ok_or(RequestRefusal::NoEntity)?;
                if let Place::Block(position) = place {
                    loaded(*position)?;
                }
                number(self.fits_stores(&player, *place, layout)?)?;
            }
            ModAction::HoldArea {
                name,
                position,
                radius,
                ..
            } => {
                number(*radius <= MAX_AREA_RADIUS)?;
                if !Self::is_valid(*position) {
                    return Err(RequestRefusal::NoPlace);
                }
                let areas = lock(&self.mod_things.areas);
                let others = areas
                    .iter()
                    .filter(|((owner, other), _)| owner == mod_id && other != name);
                let held: usize = others.map(|(_, area)| area.chunks.len()).sum();
                if held + area(*position, *radius).count() > MAX_HELD_CHUNKS {
                    return Err(RequestRefusal::Full);
                }
            }
            ModAction::Explode {
                position,
                power,
                source,
                ..
            } => {
                number((0.0..=MAX_POWER).contains(power))?;
                loaded(BlockPos::floored_v(*position))?;
                source.iter().try_for_each(there)?;
            }
            ModAction::RollLoot {
                table,
                position,
                luck,
                entity,
                ..
            } => {
                number(luck.is_finite())?;
                loaded(BlockPos::floored_v(*position))?;
                entity.iter().try_for_each(there)?;
                self.get_loot_table(table).ok_or(RequestRefusal::Unknown)?;
            }
            ModAction::PlaceFeature { name, position } => {
                loaded(*position)?;
                PlacedFeature::from_name(name).ok_or(RequestRefusal::Unknown)?;
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn run_mod_action(self: &Arc<Self>, mod_id: &str, action: ModAction) {
        let key = |name: String| (mod_id.to_owned(), name);
        match action {
            ModAction::ShowBar {
                name,
                title,
                health,
                look: parts,
                flags,
                players,
                owner,
            } => {
                let mut bar = Bossbar::new(title);
                bar.health = health;
                bar.flags = BossbarFlags::from_bits_truncate(flags);
                if let Some((color, division)) = look(parts) {
                    (bar.color, bar.division) = (color, division);
                }
                self.hide_mod_bar(&key(name.clone()));
                for player in players.iter().filter_map(|id| self.get_player_by_uuid(*id)) {
                    player.send_bossbar(&bar);
                }
                let bar = Bar {
                    shown: bar,
                    players,
                    owner,
                };
                lock(&self.mod_things.bars).insert(key(name), bar);
            }
            ModAction::HideBar { name } => self.hide_mod_bar(&key(name)),
            ModAction::OpenMenu {
                name,
                player,
                title,
                rows,
                items,
                moves,
                owner,
            } => {
                if let Some(player) = self.get_player_by_uuid(player)
                    && let Some(kind) = menu_type(rows)
                {
                    let name = format!("{mod_id}:{name}");
                    self.open_mod_menu(name, &player, &title, kind, items, moves, owner);
                }
            }
            ModAction::OpenStores {
                name,
                player,
                title,
                place,
                layout,
            } => {
                if let Some(player) = self.get_player_by_uuid(player) {
                    self.open_stores(format!("{mod_id}:{name}"), &player, &title, place, &layout);
                }
            }
            ModAction::HoldArea {
                name,
                position,
                radius,
                ticks,
            } => {
                let area = Area {
                    chunks: area(position, radius).collect(),
                    end: ticks.map(|ticks| self.get_world_age() + i64::from(ticks)),
                };
                lock(&self.mod_things.areas).insert(key(name), area);
            }
            ModAction::ReleaseArea { name } => {
                lock(&self.mod_things.areas).remove(&key(name));
            }
            ModAction::Explode {
                position,
                power,
                breaks_blocks,
                source,
            } => {
                let interaction = if breaks_blocks {
                    ExplosionInteraction::Tnt
                } else {
                    ExplosionInteraction::None
                };
                match source.and_then(|id| self.get_entity_by_uuid(id)) {
                    Some(source) => {
                        self.explode_from(source.as_ref(), position, power, interaction);
                    }
                    None => self.explode(position, power, interaction),
                }
            }
            ModAction::RollLoot {
                table,
                position,
                tool,
                luck,
                entity,
            } => self.roll_mod_loot(&table, position, tool, luck, entity),
            ModAction::PlaceFeature { name, position } => self.place_mod_feature(&name, position),
            ModAction::Command { text, position } => self.run_mod_command(mod_id, &text, position),
        }
    }

    fn run_mod_command(self: &Arc<Self>, mod_id: &str, command: &str, position: Vector3<f64>) {
        let Some(server) = self.server.upgrade() else {
            return;
        };
        // This sender has the rights of a function, and nobody reads the answers.
        let source = CommandSource::new(
            CommandSender::Dummy,
            self.clone(),
            None,
            position,
            Vector2::default(),
            mod_id.to_owned(),
            TextComponent::text(mod_id.to_owned()),
            server.clone(),
        );
        let command = command.strip_prefix('/').unwrap_or(command);
        let dispatcher = server.command_dispatcher.load_full();
        let word = command.split_whitespace().next().unwrap_or_default();
        if dispatcher.is_disabled(word) {
            warn!("The mod {mod_id} can not run /{word}, as this server has it turned off");
        } else if let Err(error) = dispatcher.execute_input(command, &source) {
            let reason = error.message.get_text();
            warn!("The command /{command} of the mod {mod_id} failed: {reason}");
        }
    }

    fn hide_mod_bar(&self, key: &(String, String)) {
        let Some(old) = lock(&self.mod_things.bars).remove(key) else {
            return;
        };
        self.hide_bar_from(&old, &old.players);
    }

    fn hide_bar_from(&self, bar: &Bar, players: &[Uuid]) {
        let server = self.server.upgrade();
        for id in players {
            // They can be in another world by now.
            let player = server
                .as_ref()
                .and_then(|server| server.get_player_by_uuid(*id));
            if let Some(player) = player {
                player.remove_bossbar(bar.shown.uuid);
            }
        }
    }

    #[expect(clippy::too_many_arguments, reason = "the parts of the request")]
    fn open_mod_menu(
        &self,
        name: String,
        player: &Arc<Player>,
        title: &TextComponent,
        kind: WindowType,
        items: Vec<ItemStack>,
        (take, put): (bool, bool),
        owner: Option<Uuid>,
    ) {
        let inventory = Arc::new(PluginInventory::new(PluginGui::inventory_size(kind)));
        for (slot, stack) in items.into_iter().enumerate() {
            inventory.set_stack(slot, stack);
        }
        player.increment_screen_handler_sync_id();
        let id = player.screen_handler_sync_id.load(Ordering::Relaxed);
        let screen = PluginScreenHandler::new(id, kind, player.inventory(), &inventory, take, put);
        let screen: Arc<Mutex<dyn ScreenHandler>> = Arc::new(Mutex::new(screen));
        player.open_handled_screen_direct(screen.clone(), title);
        lock(&self.mod_things.menus).push(Arc::new(Menu {
            name,
            player: player.gameprofile.id,
            owner,
            inventory,
            screen,
        }));
    }

    fn fits_stores(
        &self,
        player: &Player,
        place: Place,
        layout: &Layout,
    ) -> Result<bool, RequestRefusal> {
        let shown = self.shown_stores(player, place);
        let stores = shown.and_then(|shown| shown.stores());
        let stores = stores.ok_or(RequestRefusal::NoPlace)?;
        Ok(layout.plan(stores).is_some())
    }

    fn shown_stores(&self, player: &Player, place: Place) -> Option<Shown> {
        match place {
            Place::Block(position) => {
                let entity = self.get_block_entity(&position)?;
                let holds = entity.as_any().is::<StoresBlockEntity>();
                holds.then_some(Shown::Block(entity))
            }
            Place::Slot(slot) => menu::held(player, slot as usize),
            Place::Mob(id) => {
                let mob = self.get_entity_by_uuid(id)?;
                let holds = mob.get_entity().carried.is_some();
                holds.then_some(Shown::Mob(mob))
            }
        }
    }

    fn open_stores(
        &self,
        name: String,
        player: &Arc<Player>,
        title: &TextComponent,
        place: Place,
        layout: &Layout,
    ) {
        let shown = self.shown_stores(player, place);
        let plan = shown
            .as_ref()
            .and_then(|shown| layout.plan(shown.stores()?));
        let Some((shown, plan)) = shown.zip(plan) else {
            return;
        };
        player.increment_screen_handler_sync_id();
        let id = player.screen_handler_sync_id.load(Ordering::Relaxed);
        let screen = StoreScreenHandler::new(id, player.inventory(), &shown, plan);
        let screen: Arc<Mutex<dyn ScreenHandler>> = Arc::new(Mutex::new(screen));
        player.open_handled_screen_direct(screen.clone(), title);
        lock(&self.mod_things.menus).push(Arc::new(Menu {
            name,
            player: player.gameprofile.id,
            owner: match place {
                Place::Mob(id) => Some(id),
                Place::Block(_) | Place::Slot(_) => None,
            },
            inventory: shown.inventory(),
            screen,
        }));
    }

    fn open_menu(&self, player: &Player) -> Option<Arc<Menu>> {
        let menus = lock(&self.mod_things.menus).clone();
        let own = |menu: &Arc<Menu>| menu.player == player.gameprofile.id && menu.is_open(player);
        menus.into_iter().find(own)
    }

    /// Tells the mod that a button of its menu was clicked. Whether the menu is one of a mod.
    pub(crate) fn tell_menu_button(&self, player: &Player, button: i32) -> bool {
        let Some(menu) = self.open_menu(player) else {
            return false;
        };
        let _ = menu
            .call("menu_button", self)
            .with(&button)
            .run(self, &menu.name);
        true
    }

    /// Asks the mod about a click in its menu. Whether the click goes on.
    pub(crate) fn allows_menu_click(&self, player: &Player, click: &SClickSlot) -> bool {
        let Some(menu) = self.open_menu(player) else {
            return true;
        };
        let kind = match click.mode {
            SlotActionType::Pickup => 0u8,
            SlotActionType::QuickMove => 1,
            SlotActionType::Swap => 2,
            SlotActionType::Clone => 3,
            SlotActionType::Throw => 4,
            SlotActionType::QuickCraft => 5,
            SlotActionType::PickupAll => 6,
        };
        let call = menu.call("menu_click", self).with(&click.slot);
        let call = call.with(&kind).with(&(click.button as u8));
        let reply = call.run(self, &menu.name).unwrap_or_default();
        // The reply is whether the click is refused, and then maybe the new items.
        let mut input = Input(&reply);
        let refused = <bool as Value>::read(&mut input).unwrap_or_default();
        if let Some(items) = <Vec<ItemStack> as Value>::read(&mut input) {
            for (slot, stack) in items.into_iter().enumerate() {
                menu.inventory.set_stack(slot, stack);
            }
        }
        !refused
    }

    fn roll_mod_loot(
        self: &Arc<Self>,
        table: &str,
        position: Vector3<f64>,
        tool: Option<ItemStack>,
        luck: f32,
        entity: Option<Uuid>,
    ) {
        let Some(table) = self.get_loot_table(table) else {
            return;
        };
        let entity = entity.and_then(|id| self.get_entity_by_uuid(id));
        let params = LootContextParameters {
            world: Some(self),
            position: Some(position),
            tool,
            luck,
            this_entity: entity.as_deref(),
            ..LootContextParameters::default()
        };
        for stack in table.generate_loot_with_context(rand::random(), &params) {
            self.spawn_item_at(position, stack);
        }
    }

    fn place_mod_feature(self: &Arc<Self>, name: &str, position: BlockPos) {
        let portal = self.level.world_portal.load_full();
        let (Some(key), Some(portal)) = (PlacedFeature::from_name(name), portal.as_ref()) else {
            return;
        };
        let configured = pack_features::placed(&key).and_then(|placed| match &placed.feature {
            Feature::Named(name) => pack_features::configured(name),
            Feature::Inlined(feature) => Some(feature.as_ref()),
        });
        let Some(feature) = configured else {
            return;
        };
        let mut cache = WorldGenerationCache::new(self.clone(), &position);
        let mut random = RandomGenerator::Xoroshiro(Xoroshiro::from_seed(rand::random()));
        let (bottom, height) = (cache.bottom_y(), cache.height());
        feature.generate(
            &mut cache,
            &**portal,
            bottom,
            height,
            key,
            &mut random,
            position,
        );
        cache.apply();
    }

    /// Takes away what belongs to entities that are gone, and tells mods about closed menus.
    pub(super) fn tick_mod_things(&self) {
        let gone = |owner: Option<Uuid>| {
            owner.is_some_and(|id| {
                let entity = self.get_entity_by_uuid(id);
                entity.is_none_or(|entity| entity.get_entity().is_removed())
            })
        };
        let ownerless: Vec<_> = {
            let mut bars = lock(&self.mod_things.bars);
            for bar in bars.values_mut() {
                let here = |id: &Uuid| self.get_player_by_uuid(*id).is_some();
                let (players, left) = bar.players.iter().partition(|id| here(id));
                bar.players = players;
                let left: Vec<Uuid> = left;
                self.hide_bar_from(bar, &left);
            }
            let all = bars.iter().filter(|(_, bar)| gone(bar.owner));
            all.map(|(key, _)| key.clone()).collect()
        };
        for key in ownerless {
            self.hide_mod_bar(&key);
        }

        let menus = lock(&self.mod_things.menus).clone();
        for menu in menus {
            let player = self.get_player_by_uuid(menu.player);
            let open = player.filter(|player| menu.is_open(player));
            if let Some(player) = &open {
                if !gone(menu.owner) {
                    continue;
                }
                player.close_handled_screen();
            }
            lock(&self.mod_things.menus).retain(|other| !Arc::ptr_eq(other, &menu));
            let _ = menu.call("menu_closed", self).run(self, &menu.name);
        }
    }

    /// Adds the chunks that mods hold, and lets go those whose time is up.
    pub(super) fn collect_mod_areas(&self, active: &mut FxHashSet<Vector2<i32>>) {
        let now = self.get_world_age();
        let mut areas = lock(&self.mod_things.areas);
        areas.retain(|_, area| area.end.is_none_or(|end| now < end));
        active.extend(areas.values().flat_map(|area| &area.chunks));
    }

    pub(super) fn is_held_by_mod(&self, chunk: Vector2<i32>) -> bool {
        let areas = lock(&self.mod_things.areas);
        areas.values().any(|area| area.chunks.contains(&chunk))
    }
}

#[cfg(test)]
mod tests {
    use super::{ModAction, menu_type};
    use crate::test_support::TestWorld;
    use crate::world::mod_requests::{ModRequest, RequestRefusal};
    use pumpkin_util::math::{position::BlockPos, vector3::Vector3};
    use pumpkin_util::text::TextComponent;
    use pumpkin_world::chunk::ChunkData;
    use rustc_hash::FxHashSet;
    use std::sync::mpsc::channel;
    use uuid::Uuid;

    #[tokio::test]
    async fn a_mod_makes_an_explosion() {
        use pumpkin_data::Block;
        use pumpkin_world::world::BlockFlags;

        let world = TestWorld::new();
        let place = BlockPos::new(8, 70, 8);
        let chunks = &world.level.loaded_chunks;
        chunks.insert(place.chunk_position(), ChunkData::empty_sync(0, 0));
        let dirt = Block::DIRT.default_state.id;
        world.set_block_state(&place.east(), dirt, BlockFlags::FORCE_STATE);
        for breaks_blocks in [false, true] {
            let blast = ModAction::Explode {
                position: place.to_centered_f64(),
                power: 4.0,
                breaks_blocks,
                source: None,
            };
            assert_eq!(world.check_mod_action("kit", &blast), Ok(()));
            world.run_mod_action("kit", blast);
            let left = world.get_block_state_id(&place.east()) == dirt;
            assert_eq!(left, !breaks_blocks);
        }
    }

    #[tokio::test]
    async fn an_area_is_held_until_its_time_is_up() {
        let world = TestWorld::new();
        let hold = |name: &str, radius, ticks| ModAction::HoldArea {
            name: name.to_owned(),
            position: BlockPos::new(8, 0, 8),
            radius,
            ticks,
        };
        world.run_mod_action("kit", hold("short", 1, Some(0)));
        world.run_mod_action("kit", hold("long", 0, None));
        let held = || {
            let mut chunks = FxHashSet::default();
            world.collect_mod_areas(&mut chunks);
            chunks.len()
        };
        assert_eq!(held(), 1);
        assert!(world.is_held_by_mod(BlockPos::ZERO.chunk_position()));

        assert_eq!(world.check_mod_action("kit", &hold("b", 15, None)), Ok(()));
        world.run_mod_action("kit", hold("b", 15, None));
        let full = world.check_mod_action("kit", &hold("c", 5, None));
        assert_eq!(full, Err(RequestRefusal::Full));
        assert_eq!(world.check_mod_action("other", &hold("c", 5, None)), Ok(()));
        for name in ["long", "b"] {
            let name = name.to_owned();
            world.run_mod_action("kit", ModAction::ReleaseArea { name });
        }
        assert_eq!(held(), 0);
    }

    #[tokio::test]
    async fn a_mod_drops_loot_and_its_bar_goes_with_the_owner() {
        let world = TestWorld::new();
        let chunk = ChunkData::empty_sync(0, 0);
        let place = BlockPos::ZERO.chunk_position();
        world.level.loaded_chunks.insert(place, chunk);
        let bar = |owner| ModAction::ShowBar {
            name: "boss".to_owned(),
            title: TextComponent::text("Boss"),
            health: 0.5,
            look: (6, 0),
            flags: 0,
            players: Vec::new(),
            owner,
        };
        let nobody = world.check_mod_action("kit", &bar(Some(Uuid::new_v4())));
        assert_eq!(nobody, Err(RequestRefusal::NoEntity));
        world.run_mod_action("kit", bar(Some(Uuid::new_v4())));
        world.tick_mod_things();
        assert!(super::lock(&world.mod_things.bars).is_empty());

        let roll = |table: &str| ModAction::RollLoot {
            table: table.to_owned(),
            position: Vector3::new(1.5, 64.0, 1.5),
            tool: None,
            luck: 0.0,
            entity: None,
        };
        let (send, answers) = channel();
        for table in ["minecraft:blocks/no_block", "minecraft:blocks/dirt"] {
            let send = send.clone();
            let request = ModRequest::Action(roll(table));
            world.queue_mod_requests("kit".to_owned(), vec![request], move |answer| {
                let _ = send.send(answer);
            });
        }
        world.run_mod_requests();
        assert_eq!(answers.try_recv(), Ok(Err(RequestRefusal::Unknown)));
        assert_eq!(answers.try_recv(), Ok(Ok(())));
        assert_eq!(world.entities.load().len(), 1);
        assert!(menu_type(0).is_none() && menu_type(6).is_some());
    }
}
