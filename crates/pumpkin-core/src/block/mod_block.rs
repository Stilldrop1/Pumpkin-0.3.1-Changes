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
use pumpkin_data::block_rotation::{Mirror, Rotation};
use pumpkin_data::fluid::Fluid;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::mod_blocks::{Rules, rules, signal};
use pumpkin_data::{Block, BlockDirection, BlockState, BlockStateId};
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

    fn is_supported(&self, world: &dyn BlockAccessor, position: &BlockPos) -> bool {
        !self.rules.needs_support || can_support_center(world, &position.down(), BlockDirection::Up)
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
        let state = self.like.on_place(args);
        let filled = in_water.then(|| block.set_waterlogged(state, true));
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
        own.or_else(|| self.like.get_comparator_output(args))
    }

    same_as_like! {
        is_valid_bonemeal_target(args: BonemealArgs<'_>) -> bool;
        is_bonemeal_success(args: BonemealArgs<'_>) -> bool;
        perform_bonemeal(args: BonemealArgs<'_>);
        normal_use(args: NormalUseArgs<'_>) -> BlockActionResult;
        get_screen_handler_factory(args: GetScreenHandlerFactoryArgs<'_>) -> Option<Box<dyn ScreenHandlerFactory>>;
        use_with_item(args: UseWithItemArgs<'_>) -> BlockActionResult;
        on_entity_collision(args: OnEntityCollisionArgs<'_>);
        on_projectile_hit(args: OnProjectileHitArgs<'_>);
        on_entity_step(args: OnEntityStepArgs<'_>);
        should_drop_items_on_explosion() -> bool;
        remove_on_explosion(args: &ExplodeArgs<'_>, state: BlockStateId) -> ExplosionRemoval;
        explode(args: ExplodeArgs<'_>);
        on_synced_block_event(args: OnSyncedBlockEventArgs<'_>) -> bool;
        random_tick(args: RandomTickArgs<'_>);
        can_update_at(args: CanUpdateAtArgs<'_>) -> bool;
        on_state_placed(args: PlacedArgs<'_>);
        placed(args: PlacedArgs<'_>);
        player_placed(args: PlayerPlacedArgs<'_>);
        on_landed_upon(args: OnLandedUponArgs<'_>);
        bounce_on(args: BounceOnArgs<'_>);
        is_sticky() -> bool;
        can_stick_to(other: &Block) -> bool;
        launches_entities_when_moved() -> bool;
        is_sticky_for_entities() -> bool;
        attack(args: AttackArgs<'_>);
        broken(args: BrokenArgs<'_>);
        on_neighbor_update(args: OnNeighborUpdateArgs<'_>);
        prepare(args: PrepareArgs<'_>);
        on_scheduled_tick(args: OnScheduledTickArgs<'_>);
        should_changed_state_keep_block_entity(old: &Block) -> bool;
        on_state_replaced(args: OnStateReplacedArgs<'_>);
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
    use crate::test_support::TestWorld;
    use pumpkin_data::Flammable;
    use pumpkin_data::block_properties::{OakDoorLikeProperties, Property};
    use pumpkin_data::mod_blocks::{Declaration, Rules, StateChange, publish};
    use pumpkin_data::{Block, BlockDirection};
    use pumpkin_util::math::{position::BlockPos, vector2::Vector2};
    use pumpkin_world::chunk::ChunkData;
    use pumpkin_world::world::BlockFlags;
    use std::sync::Once;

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
            random_ticks: false,
            item_id: 0,
            retired: false,
            states: Vec::new(),
        }
    }

    /// The blocks of a mod for all tests, because blocks are only taken once. Call this before
    /// making a world.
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
                enchanting_power: Some(2.5),
            };
            lamp.flammable = Some(Flammable {
                spread_chance: 5,
                burn_chance: 20,
            });
            lamp.states = vec![StateChange {
                when: vec![Property::Lit(true)],
                light: Some(15),
                power: Some(9),
                comparator: Some(4),
                shape: None,
            }];
            let mut door = block("test:door", &Block::OAK_DOOR);
            door.inherits = true;
            publish(vec![lamp, door]).unwrap();
        });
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
}
