//! What blocks of mods do. Everything that a mod does not say is left to the vanilla block that
//! its block inherits from.
use super::{
    AttackArgs, BlockActionResult, BlockBehaviour, BonemealArgs, BounceOnArgs, BrokenArgs,
    CanPlaceAtArgs, CanUpdateAtArgs, EmitsRedstonePowerArgs, ExplodeArgs, ExplosionRemoval,
    GetComparatorOutputArgs, GetInsideCollisionShapeArgs, GetRedstonePowerArgs,
    GetScreenHandlerFactoryArgs, GetStateForNeighborUpdateArgs, NormalUseArgs,
    OnEntityCollisionArgs, OnEntityStepArgs, OnLandedUponArgs, OnNeighborUpdateArgs, OnPlaceArgs,
    OnProjectileHitArgs, OnScheduledTickArgs, OnStateReplacedArgs, OnSyncedBlockEventArgs,
    PathComputationType, PlacedArgs, PlayerPlacedArgs, PrepareArgs, RandomTickArgs,
    UseWithItemArgs, can_support_center,
};
use crate::block::blocks::weathering_copper;
use crate::block::entities::mod_stores::StoresBlockEntity;
use crate::entity::EntityBase;
use crate::mods::hooks::{BlockHook, Call, Use};
use crate::stores::hand;
use crate::world::World;
use pumpkin_data::block_rotation::{Mirror, Rotation};
use pumpkin_data::fluid::Fluid;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::mod_blocks::{Rules, content, rules, signal, stores, with_content};
use pumpkin_data::{Block, BlockDirection, BlockState, BlockStateId};
use pumpkin_data::{damage::DamageType, data_maps, tag::RegistryKey};
use pumpkin_inventory::screen_handler::ScreenHandlerFactory;
use pumpkin_util::math::boundingbox::BoundingBox;
use pumpkin_util::math::position::BlockPos;
use pumpkin_world::tick::TickPriority;
use pumpkin_world::world::BlockAccessor;
use std::sync::Arc;

pub struct ModBlock {
    like: Arc<dyn BlockBehaviour>,
    rules: Rules,
    gives_power: bool,
}

/// What the data map `pumpkin:contact` says a block does to those who touch it.
#[derive(serde::Deserialize)]
struct Contact {
    #[serde(default)]
    damage: f32,
    /// Such as `minecraft:hot_floor`.
    #[serde(default)]
    damage_type: Option<String>,
    #[serde(default)]
    fire_seconds: f32,
}

impl Contact {
    fn of(block: &Block) -> Option<Self> {
        let id = block.id.as_u16();
        serde_json::from_value(data_maps::value(RegistryKey::Block, "pumpkin:contact", id)?).ok()
    }

    fn apply(&self, entity: &dyn EntityBase) {
        if self.fire_seconds > 0.0 {
            entity.set_on_fire_for(self.fire_seconds);
        }
        if self.damage > 0.0 {
            let own = self.damage_type.as_deref();
            let own = own.map(|name| name.strip_prefix("minecraft:").unwrap_or(name));
            let kind = own.and_then(DamageType::from_name);
            entity.damage(entity, self.damage, kind.unwrap_or(DamageType::GENERIC));
        }
    }
}

/// Does nothing.
struct Plain;

impl BlockBehaviour for Plain {}

impl ModBlock {
    #[must_use]
    pub fn new(block: &'static Block, like: Option<Arc<dyn BlockBehaviour>>) -> Self {
        let power = |state: &BlockState| signal(state.id).power > 0;
        Self {
            like: like.unwrap_or_else(|| Arc::new(Plain)),
            rules: rules(block.id).unwrap_or_default(),
            gives_power: block.states.iter().any(power),
        }
    }

    /// Runs the code of the mod for this. Nothing comes back if it has none.
    fn hook(
        &self,
        hook: BlockHook,
        world: &World,
        state: BlockStateId,
        position: &BlockPos,
        more: impl FnOnce(Call) -> Call,
    ) -> Option<Vec<u8>> {
        if self.rules.hooks & hook.bit() == 0 {
            return None;
        }
        let call = Call::new(hook.name());
        let call = more(call.with(world).with(position).with(&state));
        call.run(world, state.to_block().name)
    }

    fn is_supported(&self, world: &dyn BlockAccessor, position: &BlockPos) -> bool {
        !self.rules.needs_support || can_support_center(world, &position.down(), BlockDirection::Up)
    }
}

/// Tells the mod of a block that a structure turned it, so that the mod can turn its data.
pub fn tell_turned(world: &World, position: &BlockPos, turned: &str) {
    let state = world.get_block_state_id(position);
    let block = state.to_block();
    let hook = BlockHook::Structure;
    let wants = rules(block.id).is_some_and(|rules| rules.hooks & hook.bit() != 0);
    if wants && let Some((rotation, mirror)) = turned.split_once(' ') {
        let call = Call::new(hook.name()).with(world).with(position);
        let call = call.with(&state).with(&rotation.to_owned());
        // There is no reply.
        drop(call.with(&mirror.to_owned()).run(world, block.name));
    }
}

macro_rules! same_as_like {
    ($($name:ident($($arg:ident: $kind:ty),*) $(-> $out:ty)?;)*) => {$(
        fn $name(&self, $($arg: $kind),*) $(-> $out)? {
            self.like.$name($($arg),*)
        }
    )*};
}

impl BlockBehaviour for ModBlock {
    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        let (block, in_water) = (args.block, args.replacing.water_source());
        let hook = BlockHook::Place;
        let (first, position) = (block.default_state.id, args.position);
        let own = self.hook(hook, args.world, first, position, |call| {
            call.with(args.player).with(&args.direction)
        });
        let own = own.and_then(|reply| {
            let number = u16::from_be_bytes(reply.try_into().ok()?);
            BlockStateId::from_number(number).filter(|state| state.to_block() == block)
        });
        let state = own.unwrap_or_else(|| self.like.on_place(args));
        let filled = in_water.then(|| {
            let filled = block.set_waterlogged(state, true);
            filled.or_else(|| with_content(state, Some(&Fluid::WATER)))
        });
        filled.flatten().unwrap_or(state)
    }

    fn can_place_at(&self, args: CanPlaceAtArgs<'_>) -> bool {
        self.is_supported(args.block_accessor, args.position) && self.like.can_place_at(args)
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        if args.state_id.is_waterlogged() {
            args.world.schedule_fluid_tick(
                &Fluid::WATER,
                *args.position,
                Fluid::WATER.flow.tick_delay,
                TickPriority::Normal,
            );
        }
        if let Some(fluid) = content(args.state_id) {
            let delay = fluid.flow.tick_delay;
            args.world
                .schedule_fluid_tick(fluid, *args.position, delay, TickPriority::Normal);
        }
        if args.direction == BlockDirection::Down
            && !self.is_supported(args.world.as_ref(), args.position)
        {
            return Block::AIR.default_state.id;
        }
        self.like.get_state_for_neighbor_update(args)
    }

    fn emits_redstone_power(&self, args: EmitsRedstonePowerArgs<'_>) -> bool {
        self.gives_power || self.like.emits_redstone_power(args)
    }

    fn get_weak_redstone_power(&self, args: GetRedstonePowerArgs<'_>) -> u8 {
        let own = signal(args.state.id).power;
        own.max(self.like.get_weak_redstone_power(args))
    }

    fn get_comparator_output(&self, args: GetComparatorOutputArgs<'_>) -> Option<u8> {
        let own = signal(args.state.id).comparator;
        own.or_else(|| {
            if stores(args.block.id).is_none() {
                return self.like.get_comparator_output(args);
            }
            let entity = args.world.get_block_entity(args.position)?;
            let entity = entity.as_any().downcast_ref::<StoresBlockEntity>()?;
            Some(entity.comparator_output())
        })
    }

    fn normal_use(&self, args: NormalUseArgs<'_>) -> BlockActionResult {
        let state = args.world.get_block_state_id(args.position);
        let hook = BlockHook::Use;
        let reply = self.hook(hook, args.world, state, args.position, |call| {
            let call = call.with(args.player).with(args.hit.face);
            call.with(args.hit.cursor_pos)
        });
        match Use::read(&reply.unwrap_or_default()) {
            Use::Pass => self.like.normal_use(args),
            Use::Done => BlockActionResult::Success,
            Use::Refused => BlockActionResult::Consume,
        }
    }

    fn use_with_item(&self, args: UseWithItemArgs<'_>) -> BlockActionResult {
        let state = args.world.get_block_state_id(args.position);
        let hook = BlockHook::UseItem;
        let reply = self.hook(hook, args.world, state, args.position, |call| {
            let call = call.with(args.player).with(args.hit.face);
            call.with(args.hit.cursor_pos).with(&*args.item_stack)
        });
        match Use::read_with_stack(&reply.unwrap_or_default(), args.item_stack) {
            Use::Pass
                if hand::use_item(args.world, args.position, args.player, args.item_stack) =>
            {
                BlockActionResult::Success
            }
            Use::Pass => self.like.use_with_item(args),
            Use::Done => BlockActionResult::Success,
            Use::Refused => BlockActionResult::Consume,
        }
    }

    fn placed(&self, args: PlacedArgs<'_>) {
        let hook = BlockHook::Placed;
        self.hook(hook, args.world, args.state_id, args.position, |call| {
            call.with(&args.old_state_id)
        });
        self.like.placed(args);
    }

    fn on_state_placed(&self, args: PlacedArgs<'_>) {
        if args.old_state_id.to_block() == args.block {
            self.like.on_state_placed(args);
        } else {
            self.placed(args);
        }
    }

    fn on_state_replaced(&self, args: OnStateReplacedArgs<'_>) {
        // What it held can lie on the ground now.
        if stores(args.block.id).is_some()
            && let Some(server) = args.world.server.upgrade()
        {
            server.journal.block(args.world, *args.position);
            server.journal.keep_spawned(args.world);
        }
        if args.world.get_block(args.position) != args.block {
            let (hook, state) = (BlockHook::Removed, args.old_state_id);
            self.hook(hook, args.world, state, args.position, |call| call);
        }
        self.like.on_state_replaced(args);
    }

    fn on_neighbor_update(&self, args: OnNeighborUpdateArgs<'_>) {
        let state = args.world.get_block_state_id(args.position);
        let hook = BlockHook::Neighbor;
        self.hook(hook, args.world, state, args.position, |call| {
            call.with(&Block::from_id(args.source_block.id))
        });
        self.like.on_neighbor_update(args);
    }

    fn random_tick(&self, args: RandomTickArgs<'_>) {
        let hook = BlockHook::RandomTick;
        self.hook(hook, args.world, args.state_id, args.position, |call| call);
        if weathering_copper::is_weathering(args.block) {
            weathering_copper::change_over_time(args.world, args.position, args.block);
        } else {
            self.like.random_tick(args);
        }
    }

    fn on_scheduled_tick(&self, args: OnScheduledTickArgs<'_>) {
        let hook = BlockHook::ScheduledTick;
        self.hook(hook, args.world, args.state_id, args.position, |call| call);
        self.like.on_scheduled_tick(args);
    }

    fn attack(&self, args: AttackArgs<'_>) {
        let hook = BlockHook::Attack;
        self.hook(hook, args.world, args.state.id, args.position, |call| {
            call.with(args.player)
        });
        self.like.attack(args);
    }

    fn on_entity_step(&self, args: OnEntityStepArgs<'_>) {
        let hook = BlockHook::Step;
        self.hook(hook, args.world, args.state.id, args.position, |call| {
            call.with(args.entity)
        });
        self.like.on_entity_step(args);
    }

    fn on_entity_collision(&self, args: OnEntityCollisionArgs<'_>) {
        let hook = BlockHook::Touch;
        self.hook(hook, args.world, args.state.id, args.position, |call| {
            call.with(args.entity)
        });
        if let Some(contact) = Contact::of(args.block) {
            contact.apply(args.entity);
        }
        self.like.on_entity_collision(args);
    }

    fn on_projectile_hit(&self, args: OnProjectileHitArgs<'_>) {
        let hook = BlockHook::Projectile;
        self.hook(hook, args.world, args.state.id, args.position, |call| {
            call.with(args.projectile).with(args.hit_pos)
        });
        self.like.on_projectile_hit(args);
    }

    fn explode(&self, args: ExplodeArgs<'_>) {
        let (hook, state) = (BlockHook::Explode, args.block.default_state.id);
        self.hook(hook, args.world, state, args.position, |call| call);
        self.like.explode(args);
    }

    fn is_sticky(&self) -> bool {
        self.rules.sticky.is_some() || self.like.is_sticky()
    }

    fn can_stick_to(&self, other: &Block) -> bool {
        let own = self.rules.sticky;
        own.map_or_else(|| self.like.can_stick_to(other), |own| own.takes(other))
    }

    same_as_like! {
        is_valid_bonemeal_target(args: BonemealArgs<'_>) -> bool;
        is_bonemeal_success(args: BonemealArgs<'_>) -> bool;
        perform_bonemeal(args: BonemealArgs<'_>);
        get_screen_handler_factory(args: GetScreenHandlerFactoryArgs<'_>) -> Option<Box<dyn ScreenHandlerFactory>>;
        should_drop_items_on_explosion() -> bool;
        remove_on_explosion(args: &ExplodeArgs<'_>, state: BlockStateId) -> ExplosionRemoval;
        on_synced_block_event(args: OnSyncedBlockEventArgs<'_>) -> bool;
        can_update_at(args: CanUpdateAtArgs<'_>) -> bool;
        player_placed(args: PlayerPlacedArgs<'_>);
        on_landed_upon(args: OnLandedUponArgs<'_>);
        bounce_on(args: BounceOnArgs<'_>);
        launches_entities_when_moved() -> bool;
        is_sticky_for_entities() -> bool;
        broken(args: BrokenArgs<'_>);
        prepare(args: PrepareArgs<'_>);
        should_changed_state_keep_block_entity(old: &Block) -> bool;
        get_strong_redstone_power(args: GetRedstonePowerArgs<'_>) -> u8;
        collect_pick_item_components(state: BlockStateId, stack: &mut ItemStack);
        get_inside_collision_shape(args: GetInsideCollisionShapeArgs<'_>) -> BoundingBox;
        mirror(block: &Block, state: BlockStateId, mirror: Mirror) -> &'static BlockState;
        rotate(block: &Block, state: BlockStateId, rotation: Rotation) -> &'static BlockState;
        is_pathfindable(state: &BlockState, kind: PathComputationType) -> bool;
    }
}

#[cfg(test)]
pub mod tests {
    use super::{Contact, RegistryKey, data_maps};
    use crate::block::{RandomTickArgs, blocks::tnt::TNTBlock};
    use crate::entity::ai::pathfinder::node::PathType;
    use crate::entity::ai::test_support::server_with_mods;
    use crate::entity::{Entity, ai::test_support::server, living::LivingEntity};
    use crate::item::items::bucket::{dispense_filled_bucket_at, try_pickup_fluid_at};
    use crate::mods::hooks::{BlockHook, Call, tests::HookMods};
    use crate::stores::moves::tests::add_test_items;
    use crate::test_support::TestWorld;
    use crate::world::block_placer::WorldBlockPlacer;
    use pumpkin_data::Flammable;
    use pumpkin_data::block_properties::{OakDoorLikeProperties, Property};
    use pumpkin_data::block_rotation::{Mirror, Rotation};
    use pumpkin_data::dimension::Dimension;
    use pumpkin_data::entity::EntityType;
    use pumpkin_data::fluid::{Fluid, FluidFlow};
    use pumpkin_data::item::Item;
    use pumpkin_data::item_stack::ItemStack;
    use pumpkin_data::mod_blocks::{Blast, Declaration, Rules, StateChange, Sticky, publish};
    use pumpkin_data::mod_fluids;
    use pumpkin_data::mod_stores::{Access, FLUID, Holds, POWER, Store, Stores};
    use pumpkin_data::{Block, BlockDirection};
    use pumpkin_nbt::compound::NbtCompound;
    use pumpkin_util::math::boundingbox::BoundingBox;
    use pumpkin_util::math::vector3::Vector3;
    use pumpkin_util::math::{position::BlockPos, vector2::Vector2};
    use pumpkin_world::chunk::ChunkData;
    use pumpkin_world::generation::structure::template::{BlockPlacer, mark_turned};
    use pumpkin_world::world::BlockFlags;
    use std::sync::atomic::Ordering::Relaxed;
    use std::sync::{Arc, Once};

    fn block(name: &str, like: &'static Block) -> Declaration {
        Declaration {
            name: name.into(),
            like,
            inherits: false,
            properties: Vec::new(),
            hardness: None,
            blast_resistance: None,
            slipperiness: None,
            flammable: None,
            piston_behavior: None,
            rules: Rules::default(),
            stores: Stores::default(),
            fluid: None,
            random_ticks: false,
            item_id: 0,
            retired: false,
            states: Vec::new(),
        }
    }

    /// It takes water and oil.
    fn basin() -> Declaration {
        let mut basin = block("test:basin", &Block::STONE);
        basin.properties = vec![
            vec![Property::Lit(false), Property::Lit(true)],
            (0..=2).map(Property::Level).collect(),
        ];
        let filled = |level, fluid: &str| StateChange {
            when: vec![Property::Level(level)],
            light: None,
            power: None,
            comparator: None,
            shape: None,
            fluid: Some(fluid.to_owned()),
            sounds: None,
        };
        basin.states = vec![filled(1, "water"), filled(2, "test:oil")];
        basin
    }
    /// As high as a fence.
    fn high() -> StateChange {
        StateChange {
            when: Vec::new(),
            light: None,
            power: None,
            comparator: None,
            shape: Some(vec![BoundingBox::new_array([0.0; 3], [1.0, 1.5, 1.0])]),
            sounds: None,
            fluid: None,
        }
    }
    /// The blocks of a mod for all tests, because blocks are only taken once. Call this before
    /// making a world.
    #[expect(clippy::too_many_lines)]
    pub fn add_test_blocks() {
        static DONE: Once = Once::new();
        DONE.call_once(|| {
            let mut lamp = block("test:lamp", &Block::STONE);
            lamp.properties = vec![
                vec![Property::Lit(false), Property::Lit(true)],
                vec![Property::Waterlogged(false), Property::Waterlogged(true)],
            ];
            lamp.rules = Rules {
                needs_support: true,
                scaffolding: false,
                blast: None,
                path_type: Some(PathType::DamageOther.number()),
                adjacent_path_type: Some(PathType::DangerOther.number()),
                enchanting_power: Some(2.5),
                moves_with_stores: false,
                sticky: None,
                flag: None,
                hooks: BlockHook::RandomTick.bit() | BlockHook::Placed.bit(),
            };
            lamp.random_ticks = true;
            lamp.flammable = Some(Flammable {
                spread_chance: 5,
                burn_chance: 20,
            });
            lamp.states = vec![StateChange {
                sounds: Some(quiet()),
                when: vec![Property::Lit(true)],
                light: Some(15),
                power: Some(9),
                comparator: Some(4),
                shape: None,
                fluid: None,
            }];
            let mut door = block("test:door", &Block::OAK_DOOR);
            door.inherits = true;
            let mut press = block("test:press", &Block::STONE);
            press.rules.hooks = BlockHook::Structure.bit();
            let access = |puts, takes| Access { puts, takes };
            let store = |name: &str, holds, sides| Store {
                name: name.to_owned(),
                holds,
                only: Vec::new(),
                sides,
                by_hand: name == "tank",
            };
            let fluid = Holds::Amount {
                unit: FLUID.to_owned(),
                capacity: 4000,
            };
            let power = Holds::Amount {
                unit: POWER.to_owned(),
                capacity: 100,
            };
            let mut mold = store("a_mold", Holds::Items(1), [Access::default(); 6]);
            mold.only = vec!["minecraft:brick".to_owned(), "#minecraft:planks".to_owned()];
            let mut sides = [Access::default(); 6];
            sides[BlockDirection::Up.to_index() as usize] = access(true, false);
            let input = store("in", Holds::Items(1), sides);
            let output = store("out", Holds::Items(1), [access(false, true); 6]);
            let tank = store("tank", fluid, [access(true, true); 6]);
            let battery = store("power", power, [access(true, false); 6]);
            press.rules.moves_with_stores = true;
            press.rules.scaffolding = true;
            press.states = vec![high()];
            press.stores = Stores::new(vec![mold, input, output, tank, battery]).unwrap();
            let mut bomb = block("test:bomb", &Block::TNT);
            bomb.inherits = true;
            bomb.rules.blast = Some(Blast {
                power: 6.0,
                fuse: 20,
            });
            let mut cauldron = block("test:oil_cauldron", &Block::CAULDRON);
            cauldron.properties = vec![(1..=3).map(Property::Level).collect()];
            let mut oil = block("test:oil", &Block::WATER);
            oil.inherits = true;
            oil.rules.hooks = BlockHook::Placed.bit()
                | BlockHook::Neighbor.bit()
                | BlockHook::ScheduledTick.bit();
            oil.states = glowing();
            oil.fluid = Some(mod_fluids::Rules {
                flow: Some(FluidFlow {
                    drop_off: 3,
                    ..Fluid::WATER.flow
                }),
                extinguishes: Some(false),
                drowns: Some(false),
                friction: Some(0.25),
                hydrates: Some(false),
                boats: Some(false),
                push: Some(0.2),
                sink: Some(0.5),
                item_friction: Some(0.5),
                slows_mining: Some(false),
                vaporizes: Some(false),
                fill_sound: Some(pumpkin_data::sound::Sound::BlockHoneyBlockHit),
                empty_sound: Some(pumpkin_data::sound::Sound::BlockHoneyBlockPlace),
                cauldron: Some("test:oil_cauldron"),
                drip_chance: Some(1.0),
                meets: Box::leak(Box::new([mod_fluids::Meeting {
                    with: "minecraft:lava".to_owned(),
                    source: "stone".to_owned(),
                    flowing: "gravel".to_owned(),
                }])),
                bucket: add_test_items(),
                ..mod_fluids::Rules::default()
            });
            let mut glue = block("test:glue", &Block::STONE);
            glue.rules.sticky = Some(Sticky {
                only: &[],
                never: Box::leak(Box::new([
                    "minecraft:dirt".to_owned(),
                    "#minecraft:planks".to_owned(),
                ])),
            });
            let mut brine = block("test:brine", &Block::WATER);
            brine.inherits = true;
            brine.fluid = Some(mod_fluids::Rules {
                hydrates: Some(true),
                ..mod_fluids::Rules::default()
            });
            let hears = |name| {
                let mut block = block(name, &Block::STONE);
                block.rules.hooks = BlockHook::Neighbor.bit();
                block
            };
            let mut blocks = vec![oil, cauldron, bomb, lamp, door, press, basin(), glue, brine];
            blocks.extend([hears("test:alarm"), hears("test:deaf")]);
            blocks.push(block("test:mist", &Block::AIR));
            // Part of a circuit. Power does not go through it.
            let mut relay = block("test:relay", &Block::GLASS);
            relay.properties = vec![vec![Property::Lit(false), Property::Lit(true)]];
            relay.rules.hooks = BlockHook::Neighbor.bit() | BlockHook::ScheduledTick.bit();
            relay.states = vec![StateChange {
                sounds: None,
                when: vec![Property::Lit(true)],
                light: None,
                power: Some(15),
                comparator: None,
                shape: None,
                fluid: None,
            }];
            blocks.push(relay);
            for (name, like) in [
                ("test:pusher", &Block::POWERED_RAIL),
                ("test:tipper", &Block::ACTIVATOR_RAIL),
            ] {
                let mut rail = block(name, like);
                rail.inherits = true;
                blocks.push(rail);
            }
            blocks.extend(families());
            publish(blocks).unwrap();
        });
    }

    /// Only a source gives light.
    fn glowing() -> Vec<StateChange> {
        vec![StateChange {
            sounds: None,
            fluid: None,
            when: vec![Property::Level(0)],
            light: Some(7),
            power: None,
            comparator: None,
            shape: None,
        }]
    }

    fn quiet() -> pumpkin_data::block_state::SoundType {
        pumpkin_data::block_state::SoundType {
            volume: 0.25,
            ..pumpkin_data::block_state::SoundType::EMPTY
        }
    }

    #[test]
    fn states_have_the_sounds_of_the_mod() {
        add_test_blocks();
        let lamp = Block::from_name("test:lamp").unwrap();
        let quiet = quiet();
        assert!(
            lamp.states
                .iter()
                .any(|state| *state.get_sound_type() == quiet)
        );
        let press = Block::from_name("test:press").unwrap();
        assert!(
            press
                .states
                .iter()
                .all(|state| *state.get_sound_type() != quiet)
        );
    }

    /// One block for each kind that mods often need, with all behavior of its example.
    fn families() -> Vec<Declaration> {
        let kinds = [
            ("test:stairs", &Block::OAK_STAIRS),
            ("test:slab", &Block::OAK_SLAB),
            ("test:fence", &Block::OAK_FENCE),
            ("test:wall", &Block::COBBLESTONE_WALL),
            ("test:pane", &Block::GLASS_PANE),
            ("test:trapdoor", &Block::OAK_TRAPDOOR),
            ("test:gate", &Block::OAK_FENCE_GATE),
            ("test:button", &Block::OAK_BUTTON),
            ("test:plate", &Block::OAK_PRESSURE_PLATE),
            ("test:barrel", &Block::BARREL),
            ("test:hopper", &Block::HOPPER),
            ("test:furnace", &Block::FURNACE),
            ("test:chest", &Block::CHEST),
            ("test:rye", &Block::WHEAT),
            ("test:sign", &Block::OAK_SIGN),
            ("test:skull", &Block::SKELETON_SKULL),
        ];
        let own = |(name, like)| Declaration {
            inherits: true,
            item_id: if name == "test:rye" {
                add_test_items() + 15
            } else {
                0
            },
            ..block(name, like)
        };
        kinds.map(own).into()
    }

    #[test]
    fn a_block_of_a_mod_is_lit_like_tnt() {
        let world = world();
        let bomb = Block::from_name("test:bomb").unwrap();
        let place = BlockPos::new(3, 80, 3);
        world
            .level
            .loaded_chunks
            .insert(place.chunk_position(), ChunkData::empty_sync(0, 0));
        world.set_block_state(&place, bomb.default_state.id, BlockFlags::FORCE_STATE);
        assert!(TNTBlock::prime(&world, &place));
        assert!(!TNTBlock::prime(&world, &place));
        let near = world.get_entities_at_box(&BoundingBox::from_block(&place));
        let tnt = near
            .iter()
            .find(|entity| entity.get_entity().entity_type == &EntityType::TNT);
        let mut saved = NbtCompound::new();
        tnt.unwrap().write_custom_nbt(&mut saved);
        assert_eq!(saved.get_numeric_short("fuse"), Some(20));
        assert_eq!(saved.get_numeric_float("explosion_power"), Some(6.0));
        let state = saved.get_compound("block_state").unwrap();
        assert_eq!(state.get_string("Name"), Some("test:bomb"));
    }

    #[tokio::test]
    async fn blocks_of_mods_connect_and_open() {
        let world = world();
        let place = BlockPos::new(8, 70, 8);
        let own = |name: &str| Block::from_name(name).unwrap();
        for name in ["test:fence", "test:wall", "test:pane"] {
            let block = own(name);
            world.set_block_state(&place, block.default_state.id, BlockFlags::FORCE_STATE);
            let alone = world.get_block_state_id(&place);
            let stone = Block::STONE.default_state.id;
            world.set_block_state(&place.east(), stone, BlockFlags::NOTIFY_ALL);
            let connected = world.get_block_state_id(&place);
            assert_ne!(alone, connected, "{name}");
            assert_eq!(connected.to_block_id(), block.id, "{name}");
            let air = Block::AIR.default_state.id;
            world.set_block_state(&place.east(), air, BlockFlags::NOTIFY_ALL);
            assert_eq!(world.get_block_state_id(&place), alone, "{name}");
        }
        for name in ["test:trapdoor", "test:gate"] {
            let block = own(name);
            world.set_block_state(&place, block.default_state.id, BlockFlags::FORCE_STATE);
            let power = Block::REDSTONE_BLOCK.default_state.id;
            world.set_block_state(&place.east(), power, BlockFlags::NOTIFY_ALL);
            let state = world.get_block_state_id(&place);
            assert_eq!(state.to_block_id(), block.id, "{name}");
            assert_ne!(state, block.default_state.id, "{name}");
            let air = Block::AIR.default_state.id;
            world.set_block_state(&place.east(), air, BlockFlags::NOTIFY_ALL);
        }
    }

    #[tokio::test]
    async fn containers_of_mods_hold_items() {
        let world = world();
        let place = BlockPos::new(5, 75, 5);
        for name in ["test:barrel", "test:hopper", "test:furnace", "test:chest"] {
            let block = Block::from_name(name).unwrap();
            world.set_block_state(&place, block.default_state.id, BlockFlags::NOTIFY_ALL);
            let holder = world.get_block_entity(&place).expect(name);
            let inventory = holder.get_inventory().expect(name);
            let stick =
                pumpkin_data::item_stack::ItemStack::new(3, &pumpkin_data::item::Item::STICK);
            inventory.set_stack(0, stick);
            assert_eq!(inventory.get_stack(0).item_count, 3, "{name}");
        }
    }

    #[tokio::test]
    async fn signs_and_skulls_of_mods_keep_their_data() {
        let world = world();
        let place = BlockPos::new(5, 85, 5);
        for (name, like) in [
            ("test:sign", &Block::OAK_SIGN),
            ("test:skull", &Block::SKELETON_SKULL),
        ] {
            let block = Block::from_name(name).unwrap();
            let expected = {
                let state = like.default_state.id;
                crate::block::entities::create_block_entity_for_state(state, place).unwrap()
            };
            world.set_block_state(&place, block.default_state.id, BlockFlags::FORCE_STATE);
            let holder = world.get_block_entity(&place).expect(name);
            assert_eq!(holder.resource_location(), expected.resource_location());
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_fluid_has_code_and_light() -> Result<(), Box<dyn std::error::Error>> {
        add_test_blocks();
        let folder = tempfile::tempdir()?;
        let (told, heard) = std::sync::mpsc::channel();
        let mods = HookMods(Box::new(move |name, data| {
            let _ = told.send((name.to_owned(), data.to_vec()));
            Vec::new()
        }));
        let server = server_with_mods(&folder, Arc::new(mods)).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let chunk = ChunkData::empty_sync(0, 0);
        world.level.loaded_chunks.insert(Vector2::new(0, 0), chunk);
        let oil = Block::from_name("test:oil").ok_or("no oil")?;
        assert_eq!((oil.states[0].luminance, oil.states[1].luminance), (7, 0));
        let (place, state) = (BlockPos::new(6, 90, 6), oil.states[0].id);
        world.set_block_state(&place, state, BlockFlags::FORCE_STATE);
        let behavior = world.block_registry.get_pumpkin_block(oil.id);
        behavior
            .ok_or("no behavior")?
            .on_scheduled_tick(crate::block::OnScheduledTickArgs {
                world: &world,
                block: oil,
                state_id: state,
                position: &place,
            });
        let stone = Block::STONE.default_state.id;
        world.set_block_state(&place.east(), stone, BlockFlags::NOTIFY_ALL);
        let own: Vec<_> = heard
            .try_iter()
            .filter(|(name, _)| name == "test:oil")
            .collect();
        for hook in [
            BlockHook::Placed,
            BlockHook::ScheduledTick,
            BlockHook::Neighbor,
        ] {
            let start = Call::new(hook.name())
                .with(&world)
                .with(&place)
                .with(&state);
            let start = start.data();
            assert!(
                own.iter().any(|(_, data)| data.starts_with(start)),
                "{}",
                hook.name()
            );
        }
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test]
    async fn crops_of_mods_grow() {
        let world = world();
        let rye = Block::from_name("test:rye").unwrap();
        let place = BlockPos::new(3, 80, 3);
        let first = rye.default_state.id;
        world.set_block_state(&place, first, BlockFlags::FORCE_STATE);
        world.set_sky_light_level(&place, 15);
        let behavior = world.block_registry.get_pumpkin_block(rye.id).unwrap();
        for _ in 0..5000 {
            behavior.random_tick(RandomTickArgs {
                world: &world,
                block: rye,
                state_id: world.get_block_state_id(&place),
                position: &place,
            });
        }
        let ripe = world.get_block_state_id(&place);
        assert_eq!(ripe.to_block_id(), rye.id);
        assert_eq!(ripe.as_u16() - first.as_u16(), 7);
    }

    fn world() -> TestWorld {
        add_test_blocks();
        let world = TestWorld::new();
        let chunk = ChunkData::empty_sync(0, 0);
        world.level.loaded_chunks.insert(Vector2::new(0, 0), chunk);
        world
    }

    #[tokio::test]
    async fn a_mod_block_gives_signals_and_needs_support() {
        let world = world();
        let lamp = Block::from_name("test:lamp").unwrap();
        let lit = lamp
            .with_property(lamp.default_state.id, Property::Lit(true))
            .unwrap();
        let place = BlockPos::new(3, 70, 3);
        world.set_block_state(
            &place.down(),
            Block::STONE.default_state.id,
            BlockFlags::NOTIFY_ALL,
        );
        world.set_block_state(&place, lit, BlockFlags::NOTIFY_ALL);
        let state = lit.to_state();
        let registry = &world.block_registry;
        let power = |state| {
            registry.get_weak_redstone_power(lamp, &world, &place, state, BlockDirection::Up)
        };
        assert!(registry.emits_redstone_power(lamp, state, BlockDirection::Up));
        assert_eq!((power(state), power(lamp.default_state)), (9, 0));
        assert_eq!(
            lamp.flammable.as_ref().map(|fire| fire.burn_chance),
            Some(20)
        );

        world.set_block_state(
            &place.down(),
            Block::AIR.default_state.id,
            BlockFlags::NOTIFY_ALL,
        );
        assert!(world.get_block_state(&place).is_air());
    }

    /// The mod answers a random tick with the next state.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_block_grows_by_random_tick() -> Result<(), Box<dyn std::error::Error>> {
        add_test_blocks();
        let folder = tempfile::tempdir()?;
        let (told, heard) = std::sync::mpsc::channel();
        let mods = HookMods(Box::new(move |name, data| {
            let _ = told.send((name.to_owned(), data.to_vec()));
            Vec::new()
        }));
        let server = server_with_mods(&folder, Arc::new(mods)).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let chunk = ChunkData::empty_sync(0, 0);
        world.level.loaded_chunks.insert(Vector2::new(0, 0), chunk);
        let lamp = Block::from_name("test:lamp").ok_or("no lamp")?;
        let state = lamp.default_state.id;
        let place = BlockPos::new(3, 70, 3);
        world.set_block_state(
            &place,
            state,
            BlockFlags::FORCE_STATE | BlockFlags::NOTIFY_ALL,
        );
        let expected = |hook: BlockHook| {
            Call::new(hook.name())
                .with(&world)
                .with(&place)
                .with(&state)
        };
        let (name, data) = heard.try_recv()?;
        assert_eq!(name, "test:lamp");
        let placed = expected(BlockHook::Placed).with(&Block::AIR.default_state.id);
        assert_eq!(data, placed.data());

        let behavior = world.block_registry.get_pumpkin_block(lamp.id);
        behavior.ok_or("no behavior")?.random_tick(RandomTickArgs {
            world: &world,
            block: lamp,
            state_id: state,
            position: &place,
        });
        let (_, data) = heard.try_recv()?;
        assert_eq!(data, expected(BlockHook::RandomTick).data());
        assert!(heard.try_recv().is_err());
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_mod_hears_how_a_structure_turned_its_block() -> Result<(), Box<dyn std::error::Error>>
    {
        add_test_blocks();
        let folder = tempfile::tempdir()?;
        let (told, heard) = std::sync::mpsc::channel();
        let mods = HookMods(Box::new(move |name, data| {
            let _ = told.send((name.to_owned(), data.to_vec()));
            Vec::new()
        }));
        let server = server_with_mods(&folder, Arc::new(mods)).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let chunk = ChunkData::empty_sync(0, 0);
        world.level.loaded_chunks.insert(Vector2::new(0, 0), chunk);
        let press = Block::from_name("test:press").ok_or("no press")?;
        let place = |x, rotation| {
            let position = Vector3::new(x, 70, 3);
            let mut placer = WorldBlockPlacer::new(&world);
            placer.set_block_state(&position, press.default_state);
            let mut nbt = NbtCompound::new();
            nbt.put_string("id", "pumpkin:stores".to_owned());
            nbt.put_int("x", x);
            nbt.put_int("y", 70);
            nbt.put_int("z", 3);
            mark_turned(&mut nbt, press, rotation, Mirror::LeftRight);
            nbt
        };
        let mut placer = WorldBlockPlacer::new(&world);
        placer.add_block_entity(place(3, Rotation::Clockwise90));
        placer.finalize();
        let expected = |x| {
            let call = Call::new("structure").with(&world);
            let call = call.with(&BlockPos::new(x, 70, 3));
            let call = call.with(&press.default_state.id);
            call.with(&"clockwise_90".to_owned())
                .with(&"left_right".to_owned())
        };
        let (name, data) = heard.try_recv()?;
        assert_eq!(
            (name.as_str(), &data[..]),
            ("test:press", expected(3).data())
        );

        // In a generated chunk, the note waits until the chunk is used.
        let nbt = place(4, Rotation::Clockwise90);
        let position = BlockPos::new(4, 70, 3);
        world.level.read_chunk_sync(&Vector2::new(0, 0), |chunk| {
            chunk
                .pending_block_entities
                .lock()
                .unwrap()
                .insert(position, nbt.clone());
        });
        world.migrate_pending_block_entities(Vector2::new(0, 0));
        world.migrate_pending_block_entities(Vector2::new(0, 0));
        assert_eq!(heard.try_recv()?.1, expected(4).data());
        assert!(heard.try_recv().is_err());
        assert!(world.get_block_entity(&position).is_some());
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test]
    async fn an_inheriting_block_does_what_its_example_does() {
        let world = world();
        let door = Block::from_name("test:door").unwrap();
        let place = BlockPos::new(3, 70, 3);
        world.set_block_state(
            &place.down(),
            Block::STONE.default_state.id,
            BlockFlags::NOTIFY_ALL,
        );
        let lower = OakDoorLikeProperties::default(door);
        let mut upper = lower;
        upper.half = pumpkin_data::block_properties::DoubleBlockHalf::Upper;
        world.set_block_state(&place, lower.to_state_id(door), BlockFlags::FORCE_STATE);
        world.set_block_state(
            &place.up(),
            upper.to_state_id(door),
            BlockFlags::FORCE_STATE,
        );

        // Without one half, the other goes too.
        world.set_block_state(
            &place.up(),
            Block::AIR.default_state.id,
            BlockFlags::NOTIFY_ALL,
        );
        assert!(world.get_block_state(&place).is_air());
    }

    #[tokio::test]
    async fn one_moves_in_a_mod_block_like_in_scaffolding() {
        add_test_blocks();
        let world = TestWorld::new();
        let place = BlockPos::new(3, 70, 3);
        let chunk = ChunkData::empty_sync(0, 0);
        world
            .level
            .loaded_chunks
            .insert(place.chunk_position(), chunk);
        let cow = Entity::new(world.clone(), place.to_f64(), &EntityType::COW);
        let cow = LivingEntity::new(cow);
        for (name, like_scaffolding) in [("test:lamp", false), ("test:press", true)] {
            let state = Block::from_name(name).unwrap().default_state.id;
            world.set_block_state(&place, state, BlockFlags::FORCE_STATE);
            cow.entity.set_sneaking(false);
            assert_eq!(cow.on_climbable(), like_scaffolding);
            assert!(!cow.should_prevent_fall_damage());
            cow.entity.set_sneaking(true);
            assert_eq!(cow.should_prevent_fall_damage(), like_scaffolding);
        }
    }

    #[tokio::test]
    async fn buckets_fill_and_empty_a_block_with_the_fluids_it_takes() {
        add_test_blocks();
        let world = TestWorld::new();
        let place = BlockPos::new(3, 70, 3);
        let chunk = ChunkData::empty_sync(0, 0);
        world
            .level
            .loaded_chunks
            .insert(place.chunk_position(), chunk);
        let basin = Block::from_name("test:basin").unwrap();
        let lit = basin
            .with_property(basin.default_state.id, Property::Lit(true))
            .unwrap();
        world.set_block_state(&place, lit, BlockFlags::FORCE_STATE);
        let pour = |item: &'static Item| {
            let bucket = ItemStack::new(1, item);
            dispense_filled_bucket_at(&world, place.up(), BlockDirection::Down, &bucket)
        };
        let oil = Item::from_registry_key("test:oil_bucket").unwrap();
        for (bucket, level, fluid) in [(&Item::WATER_BUCKET, 1, "water"), (oil, 2, "test:oil")] {
            assert!(pour(bucket));
            let wanted = basin.with_property(lit, Property::Level(level));
            assert_eq!(Some(world.get_block_state_id(&place)), wanted);
            assert_eq!(world.get_fluid(&place).name, fluid);
            assert!(world.get_fluid_and_fluid_state(&place).1.is_source);
            // It is full.
            assert!(!pour(&Item::WATER_BUCKET));
            assert_eq!(try_pickup_fluid_at(&world, place), Some(bucket));
            assert_eq!(world.get_block_state_id(&place), lit);
        }
        assert!(!pour(&Item::LAVA_BUCKET));
        assert_eq!(world.get_block_state_id(&place), lit);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_block_of_a_mod_burns_those_who_touch_it() {
        add_test_blocks();
        let folder = tempfile::tempdir().unwrap();
        let server = server(&folder).await.unwrap();
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let lamp = Block::from_name("test:lamp").unwrap();
        let value = serde_json::json!({ "damage": 2, "fire_seconds": 3 });
        let values = [(lamp.id.as_u16(), ("test:lamp".to_owned(), value))];
        data_maps::add(vec![data_maps::DataMap {
            registry: RegistryKey::Block,
            name: "pumpkin:contact".to_owned(),
            for_clients: false,
            values: values.into(),
        }]);
        let cow = Entity::new(
            world.clone(),
            Vector3::new(3.0, 80.0, 3.0),
            &EntityType::COW,
        );
        let cow = LivingEntity::new(cow);
        let health = cow.health.load();
        Contact::of(lamp).unwrap().apply(&cow);
        assert!(cow.health.load() < health);
        assert_eq!(cow.entity.fire_ticks.load(Relaxed), 60);
        server.shutdown().await;
    }
}
