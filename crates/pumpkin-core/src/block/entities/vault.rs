use super::BlockEntity;
use crate::block::blocks::redstone::dispenser::DispenserBlock;
use crate::entity::EntityBase;
use crate::entity::player::Player;
use crate::plugin::api::events::block::block_dispense_loot::BlockDispenseLootEvent;
use crate::plugin::api::events::block::vault_display_item::VaultDisplayItemEvent;
use crate::world::World;
use crate::world::loot::{LootContextParameters, generate_loot_from_handle};
use pumpkin_data::BlockId;
use pumpkin_data::attributes::Attributes;
use pumpkin_data::block_properties::{Facing, VaultLikeProperties, VaultState};
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::sound::{Sound, SoundCategory};
use pumpkin_data::statistic::StatisticCategory;
use pumpkin_data::world::WorldEvent;
use pumpkin_nbt::compound::NbtCompound;
use pumpkin_nbt::tag::NbtTag;
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::math::vector3::Vector3;
use pumpkin_world::world::BlockFlags;
use rand::seq::IndexedRandom;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use uuid::Uuid;

const ACTIVATION_RANGE: f64 = 4.0;
const DEACTIVATION_RANGE: f64 = 4.5;
/// Ticks between two items, two looks for players and two displayed items.
const STEP_TICKS: i64 = 20;
const UNLOCKING_TICKS: i64 = 14;
const FAIL_SOUND_TICKS: i64 = 15;
const MAX_REWARDED_PLAYERS: usize = 128;

pub struct VaultBlockEntity {
    pub position: BlockPos,
    data: Mutex<VaultData>,
    dirty: AtomicBool,
    /// Whether clients have to hear of a new displayed item or new players nearby.
    unsent: AtomicBool,
}

#[derive(Default)]
struct VaultData {
    config: Option<NbtCompound>,
    rewarded_players: Vec<Uuid>,
    /// The game time from which the vault goes on.
    resumes_at: i64,
    /// What the vault still throws out, the next item last.
    items_to_eject: Vec<ItemStack>,
    total_ejections: usize,
    last_fail_sound: i64,
    display_item: Option<ItemStack>,
    connected_players: Vec<Uuid>,
}

impl VaultData {
    fn range(&self, name: &str, default: f64) -> f64 {
        self.config
            .as_ref()
            .and_then(|config| config.get_double(name))
            .unwrap_or(default)
    }

    fn is_key(&self, stack: &ItemStack, ominous: bool) -> Option<u8> {
        let key = self
            .config
            .as_ref()
            .and_then(|config| ItemStack::read_item_stack(config.get_compound("key_item")?))
            .unwrap_or_else(|| {
                let key = if ominous {
                    &Item::OMINOUS_TRIAL_KEY
                } else {
                    &Item::TRIAL_KEY
                };
                ItemStack::new(1, key)
            });
        let fits = stack.are_items_and_components_equal(&key) && stack.item_count >= key.item_count;
        fits.then_some(key.item_count)
    }

    /// How far the vault is with throwing out items, from 0 to 1.
    fn ejection_progress(&self) -> f32 {
        if self.total_ejections <= 1 {
            return 1.0;
        }
        let left = self.items_to_eject.len().saturating_sub(1) as f32;
        1.0 - left / (self.total_ejections - 1) as f32
    }
}

fn read_uuids(nbt: Option<&NbtCompound>, name: &str) -> Vec<Uuid> {
    nbt.and_then(|nbt| nbt.get_list(name))
        .unwrap_or_default()
        .iter()
        .filter_map(NbtTag::extract_uuid)
        .collect()
}

fn write_uuids(nbt: &mut NbtCompound, name: &str, uuids: &[Uuid]) {
    if !uuids.is_empty() {
        let uuids = uuids.iter().copied().map(NbtTag::uuid).collect();
        nbt.put_list(name, uuids);
    }
}

impl BlockEntity for VaultBlockEntity {
    fn resource_location(&self) -> &'static str {
        Self::ID
    }

    fn get_position(&self) -> BlockPos {
        self.position
    }

    fn from_nbt(nbt: &NbtCompound, position: BlockPos) -> Self
    where
        Self: Sized,
    {
        let server = nbt.get_compound("server_data");
        let shared = nbt.get_compound("shared_data");
        let vault = Self::new(position);
        *vault.data() = VaultData {
            config: nbt.get_compound("config").cloned(),
            rewarded_players: read_uuids(server, "rewarded_players"),
            resumes_at: server
                .and_then(|nbt| nbt.get_long("state_updating_resumes_at"))
                .unwrap_or(0),
            items_to_eject: server
                .and_then(|nbt| nbt.get_list("items_to_eject"))
                .unwrap_or_default()
                .iter()
                .filter_map(|item| ItemStack::read_item_stack(item.extract_compound()?))
                .collect(),
            total_ejections: server
                .and_then(|nbt| nbt.get_int("total_ejections_needed"))
                .and_then(|total| usize::try_from(total).ok())
                .unwrap_or(0),
            last_fail_sound: 0,
            display_item: shared
                .and_then(|nbt| ItemStack::read_item_stack(nbt.get_compound("display_item")?)),
            connected_players: read_uuids(shared, "connected_players"),
        };
        vault
    }

    fn write_nbt(&self, nbt: &mut NbtCompound) {
        let data = self.data();
        if let Some(config) = &data.config {
            nbt.put_compound("config", config.clone());
        }
        let mut server = NbtCompound::new();
        write_uuids(&mut server, "rewarded_players", &data.rewarded_players);
        server.put_long("state_updating_resumes_at", data.resumes_at);
        let items = data
            .items_to_eject
            .iter()
            .map(ItemStack::write_item_stack_template);
        server.put_list("items_to_eject", items.collect());
        let total = i32::try_from(data.total_ejections).unwrap_or(i32::MAX);
        server.put_int("total_ejections_needed", total);
        nbt.put_compound("server_data", server);
        drop(data);
        nbt.put_compound("shared_data", self.shared_nbt());
    }

    fn chunk_data_nbt(&self) -> Option<NbtCompound> {
        let mut nbt = NbtCompound::new();
        nbt.put_compound("shared_data", self.shared_nbt());
        Some(nbt)
    }

    fn is_ticking(&self) -> bool {
        true
    }

    fn tick(&self, world: &Arc<World>) {
        let state = world.get_block_state_id(&self.position);
        if state.to_block_id() != BlockId::VAULT {
            return;
        }
        let props = VaultLikeProperties::from_state_id(state);
        let now = world.get_world_age();
        if now % STEP_TICKS == 0 && props.vault_state == VaultState::Active {
            self.cycle_display_item(world, props.ominous);
        }
        if now >= self.data().resumes_at {
            let next = self.next_state(world, props.vault_state, now);
            self.change_state(world, props, next);
        }
        self.send_changes(world);
    }

    fn is_dirty(&self) -> bool {
        self.dirty.load(Ordering::Relaxed)
    }

    fn clear_dirty(&self) {
        self.dirty.store(false, Ordering::Relaxed);
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl VaultBlockEntity {
    pub const ID: &'static str = "minecraft:vault";

    #[must_use]
    pub fn new(position: BlockPos) -> Self {
        Self {
            position,
            data: Mutex::default(),
            dirty: AtomicBool::new(false),
            unsent: AtomicBool::new(false),
        }
    }

    fn data(&self) -> MutexGuard<'_, VaultData> {
        self.data.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn shared_nbt(&self) -> NbtCompound {
        let data = self.data();
        let mut nbt = NbtCompound::new();
        if let Some(item) = &data.display_item {
            nbt.put("display_item", item.write_item_stack_template());
        }
        write_uuids(&mut nbt, "connected_players", &data.connected_players);
        let range = data.range("deactivation_range", DEACTIVATION_RANGE);
        nbt.put_double("connected_particles_range", range);
        nbt
    }

    fn send_changes(&self, world: &Arc<World>) {
        if self.unsent.swap(false, Ordering::Relaxed)
            && let Some(block_entity) = world.get_block_entity(&self.position)
        {
            self.dirty.store(true, Ordering::Relaxed);
            world.update_block_entity(&block_entity);
        }
    }

    fn show(&self, item: Option<ItemStack>) {
        self.data().display_item = item;
        self.unsent.store(true, Ordering::Relaxed);
    }

    /// Notes who is near enough for the vault to be open to them.
    fn connect_players(&self, world: &World, range: &str, default: f64) -> bool {
        let mut data = self.data();
        let range = data.range(range, default);
        let near: Vec<Uuid> = world
            .players
            .load()
            .iter()
            .filter(|player| {
                let pos = player.get_entity().block_pos.load();
                !player.is_spectator()
                    && f64::from(pos.squared_distance(&self.position)) < range * range
                    && !data.rewarded_players.contains(&player.gameprofile.id)
            })
            .map(|player| player.gameprofile.id)
            .collect();
        if near != data.connected_players {
            data.connected_players = near;
            self.unsent.store(true, Ordering::Relaxed);
        }
        !data.connected_players.is_empty()
    }

    fn state_for_players(&self, world: &World, range: &str, default: f64) -> VaultState {
        if self.connect_players(world, range, default) {
            VaultState::Active
        } else {
            VaultState::Inactive
        }
    }

    fn next_state(&self, world: &Arc<World>, state: VaultState, now: i64) -> VaultState {
        self.data().resumes_at = now + STEP_TICKS;
        match state {
            VaultState::Inactive => {
                self.state_for_players(world, "activation_range", ACTIVATION_RANGE)
            }
            VaultState::Active => {
                self.state_for_players(world, "deactivation_range", DEACTIVATION_RANGE)
            }
            VaultState::Unlocking => VaultState::Ejecting,
            VaultState::Ejecting => {
                let (progress, item, next) = {
                    let mut data = self.data();
                    let progress = data.ejection_progress();
                    let item = data.items_to_eject.pop();
                    (progress, item, data.items_to_eject.last().cloned())
                };
                let Some(item) = item else {
                    self.data().total_ejections = 0;
                    self.dirty.store(true, Ordering::Relaxed);
                    return self.state_for_players(world, "deactivation_range", DEACTIVATION_RANGE);
                };
                self.eject(world, item, progress);
                self.show(next);
                VaultState::Ejecting
            }
        }
    }

    fn eject(&self, world: &Arc<World>, item: ItemStack, progress: f32) {
        let center = self.position.to_centered_f64();
        DispenserBlock::spawn_item(
            world,
            item,
            2.0,
            Facing::Up,
            center + Vector3::new(0.0, 0.7, 0.0),
            0,
            |entity, stack| world.fire_item_spawn_event(entity, stack),
        );
        world.sync_world_event(WorldEvent::AnimationVaultEjectItem, self.position, 0);
        world.play_sound_fine(
            Sound::BlockVaultEjectItem,
            SoundCategory::Blocks,
            &center,
            1.0,
            0.4f32.mul_add(progress, 0.8),
        );
    }

    fn change_state(&self, world: &Arc<World>, mut props: VaultLikeProperties, next: VaultState) {
        let before = props.vault_state;
        if before == next {
            return;
        }
        props.vault_state = next;
        let state = props.to_state_id(&pumpkin_data::Block::VAULT);
        world.set_block_state(&self.position, state, BlockFlags::NOTIFY_ALL);
        self.dirty.store(true, Ordering::Relaxed);

        let sound = |sound| world.play_block_sound(sound, SoundCategory::Blocks, self.position);
        if before == VaultState::Ejecting {
            sound(Sound::BlockVaultCloseShutter);
        }
        let ominous = i32::from(props.ominous);
        match next {
            VaultState::Inactive => {
                self.show(None);
                let event = WorldEvent::AnimationVaultDeactivate;
                world.sync_world_event(event, self.position, ominous);
            }
            VaultState::Active => {
                if self.data().display_item.is_none() {
                    self.cycle_display_item(world, props.ominous);
                }
                let event = WorldEvent::AnimationVaultActivate;
                world.sync_world_event(event, self.position, ominous);
            }
            VaultState::Unlocking => sound(Sound::BlockVaultInsertItem),
            VaultState::Ejecting => sound(Sound::BlockVaultOpenShutter),
        }
    }

    fn loot(
        &self,
        world: &World,
        ominous: bool,
        display: bool,
        params: &LootContextParameters<'_>,
    ) -> Vec<ItemStack> {
        let table = {
            let data = self.data();
            let config = data.config.as_ref();
            let named = |name| config.and_then(|config| config.get_string(name));
            let table = display
                .then(|| named("override_loot_table_to_display"))
                .flatten()
                .or_else(|| named("loot_table"));
            table.map(str::to_owned)
        };
        let table = table.as_deref().unwrap_or(if ominous {
            "minecraft:chests/trial_chambers/reward_ominous"
        } else {
            "minecraft:chests/trial_chambers/reward"
        });
        world
            .get_loot_table(table)
            .map(|table| generate_loot_from_handle(&table, rand::random(), params))
            .unwrap_or_default()
    }

    /// Shows a random item of the loot table, unless a plugin keeps the one that is there.
    fn cycle_display_item(&self, world: &Arc<World>, ominous: bool) {
        let params = LootContextParameters {
            world: Some(world),
            position: Some(self.position.to_centered_f64()),
            ..Default::default()
        };
        let loot = self.loot(world, ominous, true, &params);
        let item = loot.choose(&mut rand::rng()).cloned();
        if let Some(item) = &item
            && world.cancelled_by_plugin(|| {
                VaultDisplayItemEvent::new(self.position, world.clone(), item.clone())
            })
        {
            return;
        }
        self.show(item);
    }

    /// Opens the vault for the player if they hold its key. Returns whether the vault was active.
    pub fn insert_key(&self, world: &Arc<World>, player: &Player, stack: &mut ItemStack) -> bool {
        let state = world.get_block_state_id(&self.position);
        let props = VaultLikeProperties::from_state_id(state);
        if props.vault_state != VaultState::Active {
            return false;
        }
        let Some(key_count) = self.data().is_key(stack, props.ominous) else {
            self.play_fail_sound(world, Sound::BlockVaultInsertItemFail);
            return true;
        };
        let player_id = player.gameprofile.id;
        if self.data().rewarded_players.contains(&player_id) {
            self.play_fail_sound(world, Sound::BlockVaultRejectRewardedPlayer);
            return true;
        }
        let params = LootContextParameters {
            world: Some(world),
            position: Some(self.position.to_centered_f64()),
            this_entity: Some(player as &dyn EntityBase),
            luck: player.living_entity.get_attribute_value(&Attributes::LUCK) as f32,
            tool: Some(stack.clone()),
            ..Default::default()
        };
        let items = self.loot(world, props.ominous, false, &params);
        if items.is_empty()
            || world.cancelled_by_plugin(|| {
                BlockDispenseLootEvent::new(self.position, world.clone(), items.clone())
            })
        {
            return true;
        }
        player.increment_stat(StatisticCategory::Used, i32::from(stack.item.id), 1);
        stack.decrement_unless_creative(player.gamemode.load(), key_count);
        {
            let mut data = self.data();
            data.total_ejections = items.len();
            data.items_to_eject = items;
            data.display_item = data.items_to_eject.last().cloned();
            data.resumes_at = world.get_world_age() + UNLOCKING_TICKS;
            data.rewarded_players.push(player_id);
            if data.rewarded_players.len() > MAX_REWARDED_PLAYERS {
                data.rewarded_players.remove(0);
            }
        }
        self.unsent.store(true, Ordering::Relaxed);
        self.change_state(world, props, VaultState::Unlocking);
        self.connect_players(world, "deactivation_range", DEACTIVATION_RANGE);
        self.send_changes(world);
        true
    }

    fn play_fail_sound(&self, world: &World, sound: Sound) {
        let now = world.get_world_age();
        let mut data = self.data();
        if now >= data.last_fail_sound + FAIL_SOUND_TICKS {
            data.last_fail_sound = now;
            drop(data);
            world.play_block_sound(sound, SoundCategory::Blocks, self.position);
        }
    }
}
