use core::f32;
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};

use crate::entity::player::Player;
use crate::entity::{Entity, EntityBase, MoverType, living::LivingEntity};
use crate::plugin::api::events::player::player_teleport::TeleportCause;
use crate::server::Server;
use crate::world::World;
use pumpkin_data::BlockDirection;
use pumpkin_data::damage::DamageType;
use pumpkin_data::data_component_impl::CustomNameImpl;
use pumpkin_data::entity::EntityType;
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::painting_variant::PaintingVariant;
use pumpkin_data::sound::{Sound, SoundCategory};
use pumpkin_nbt::compound::NbtCompound;
use pumpkin_protocol::codec::var_int::VarInt;
use pumpkin_protocol::java::client::play::Metadata;
use pumpkin_util::math::boundingbox::BoundingBox;
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::math::vector3::Vector3;
use pumpkin_util::version::JavaMinecraftVersion;
use std::sync::Arc;

/// The world stores a painting facing as a horizontal value: 0 south, 1 west,
/// 2 north, 3 east (`Direction.get2DDataValue`). The entity data, and the spawn
/// packet built from it, use the 3D index instead: north 2, south 3, west 4,
/// east 5. Sending the raw horizontal value makes the client read 0 as down,
/// fail the horizontal check in `HangingEntity.setDirection` and disconnect.
const fn facing_from_horizontal(value: u8) -> BlockDirection {
    match value & 3 {
        1 => BlockDirection::West,
        2 => BlockDirection::North,
        3 => BlockDirection::East,
        _ => BlockDirection::South,
    }
}

/// Vanilla reads the field with `getByte`, which yields 0 (south) when it is
/// absent, so a partial entity file keeps a horizontal default.
fn facing_from_nbt(nbt: &NbtCompound) -> BlockDirection {
    facing_from_horizontal(nbt.get_byte("facing").unwrap_or(0) as u8)
}

const fn facing_to_horizontal(direction: BlockDirection) -> u8 {
    match direction {
        BlockDirection::West => 1,
        BlockDirection::North => 2,
        BlockDirection::East => 3,
        _ => 0,
    }
}

pub struct PaintingEntity {
    pub(crate) last_damage: std::sync::OnceLock<super::LastDamage>,
    pub entity: Entity,
    variant_id: AtomicU32,
    ticks_since_last_check: AtomicI32,
}

impl PaintingEntity {
    #[must_use]
    pub const fn new(entity: Entity) -> Self {
        Self::new_with_variant(entity, PaintingVariant::Alban)
    }

    #[must_use]
    pub const fn new_with_variant(entity: Entity, variant: PaintingVariant) -> Self {
        Self {
            last_damage: std::sync::OnceLock::new(),
            entity,
            variant_id: AtomicU32::new(variant.id()),
            ticks_since_last_check: AtomicI32::new(0),
        }
    }

    #[must_use]
    pub fn variant(&self) -> PaintingVariant {
        let id = self.variant_id.load(Ordering::Relaxed);
        PaintingVariant::all()
            .get(id as usize)
            .copied()
            .unwrap_or(PaintingVariant::Alban)
    }

    pub fn set_variant(&self, variant: PaintingVariant) {
        self.variant_id.store(variant.id(), Ordering::Relaxed);
        self.sync_variant();
    }

    /// Painting variant is a Holder with an inline form: 0 = inline data, registry id is sent +1.
    fn variant_holder_id(&self) -> VarInt {
        VarInt(self.variant_id.load(Ordering::Relaxed) as i32 + 1)
    }

    pub fn sync_variant(&self) {
        self.entity.set_synced_data(
            pumpkin_data::tracked_data::painting::DATA_PAINTING_VARIANT_ID,
            self.variant_holder_id(),
        );
    }

    /// Calculates the exact floating-point center position for a painting of given width and height (in blocks),
    /// placed on `face` of `location`.
    #[must_use]
    pub fn calculate_center_pos(
        location: BlockPos,
        face: BlockDirection,
        width: u32,
        height: u32,
    ) -> Vector3<f64> {
        super::hanging_position(location.offset(face.to_offset()), face, width, height)
    }

    /// The direction the painting faces, from the spawn packet's data field.
    pub(super) fn facing(&self) -> BlockDirection {
        BlockDirection::from_index(self.entity.data.load(Ordering::Relaxed) as u8)
            .unwrap_or(BlockDirection::South)
    }

    /// The block the painting hangs in (vanilla `HangingEntity.pos`).
    fn hanging_block(&self, position: Vector3<f64>) -> BlockPos {
        let variant = self.variant();
        super::hanging_block(position, self.facing(), variant.width(), variant.height())
    }

    /// The space the painting takes.
    pub(super) fn space(&self) -> BoundingBox {
        let variant = self.variant();
        super::hanging_box(
            self.entity.pos.load(),
            self.facing(),
            f64::from(variant.width()),
            f64::from(variant.height()),
        )
    }

    /// Checks if a painting of the specified variant fits on the wall at `location` facing `face`.
    /// The wall blocks behind the painting must be solid or a diode, and nothing may be in its space.
    /// `own` is the painting itself when it hangs already.
    #[must_use]
    pub fn painting_fits(
        world: &crate::world::World,
        own: Option<&Entity>,
        location: BlockPos,
        face: BlockDirection,
        variant: PaintingVariant,
    ) -> bool {
        let width = variant.width();
        let height = variant.height();
        let face_ccw = face.rotate_counter_clockwise();
        let ccw_offset = face_ccw.to_offset();

        let k = -((width as i32 - 1) / 2);
        let l = -((height as i32 - 1) / 2);

        for x_idx in 0..width {
            for y_idx in 0..height {
                let wall_pos = BlockPos(Vector3::new(
                    location.0.x + ccw_offset.x * (x_idx as i32 + k),
                    location.0.y + (y_idx as i32 + l),
                    location.0.z + ccw_offset.z * (x_idx as i32 + k),
                ));
                let (block, state) = world.get_block_and_state(&wall_pos);
                if !state.is_solid() && !super::is_diode(block) {
                    return false;
                }
            }
        }
        let space = super::hanging_box(
            Self::calculate_center_pos(location, face, width, height),
            face,
            f64::from(width),
            f64::from(height),
        );
        world.no_block_collision(space)
            && super::can_coexist(world, own, &EntityType::PAINTING, face, &space, true)
    }

    /// Vanilla `HangingEntity.survives`.
    fn survives(&self) -> bool {
        // The size of a variant from a data pack is not known here.
        if self.variant_id.load(Ordering::Relaxed) as usize >= PaintingVariant::all().len() {
            return true;
        }
        let variant = self.variant();
        let face = self.facing();
        let world = self.entity.world.load();
        let block = self.hanging_block(self.entity.pos.load());
        let reach = variant.width().max(variant.height()) as i32;
        // Nothing breaks while part of the wall is not loaded.
        !world.has_chunks_at(
            block.0.x - reach,
            block.0.z - reach,
            block.0.x + reach,
            block.0.z + reach,
        ) || Self::painting_fits(
            &world,
            Some(&self.entity),
            block.offset(face.opposite().to_offset()),
            face,
            variant,
        )
    }

    /// Chooses a placeable painting variant that fits the wall at `location` facing `face`.
    /// Matches vanilla Minecraft: filters to variants that fit, selects the subset with
    /// the largest area (width * height), and randomly picks one from that subset.
    #[must_use]
    pub fn choose_variant(
        world: &crate::world::World,
        location: BlockPos,
        face: BlockDirection,
    ) -> Option<PaintingVariant> {
        use rand::seq::IndexedRandom;

        let mut fitting_variants = Vec::new();
        let mut max_area = 0;

        for &variant in PaintingVariant::all_placeable() {
            if Self::painting_fits(world, None, location, face, variant) {
                let area = variant.width() * variant.height();
                if area > max_area {
                    max_area = area;
                    fitting_variants.clear();
                    fitting_variants.push(variant);
                } else if area == max_area {
                    fitting_variants.push(variant);
                }
            }
        }

        let mut rng = rand::rng();
        fitting_variants.choose(&mut rng).copied()
    }

    /// Vanilla `Painting.dropItem`.
    fn drop_painting(&self, caused_by: Option<&dyn EntityBase>) {
        let entity = &self.entity;
        let world = entity.world.load();
        if !world.level_info.load().game_rules.entity_drops {
            return;
        }
        world.play_sound(
            Sound::EntityPaintingBreak,
            SoundCategory::Blocks,
            &entity.pos.load(),
        );

        let is_creative = caused_by.is_some_and(|c| {
            c.cast_any()
                .downcast_ref::<Player>()
                .is_some_and(Player::is_creative)
        });

        if !is_creative {
            let mut stack = ItemStack::new(1, &Item::PAINTING);
            if let Some(name) = entity.custom_name.load().as_ref().clone() {
                stack.set_data_component(CustomNameImpl { name });
            }
            super::drop_in_front(entity, stack, self.facing(), 0.0);
        }
    }
}

impl EntityBase for PaintingEntity {
    fn ignore_explosion(
        &self,
        explosion: &crate::world::Explosion<'_>,
        world: &crate::world::World,
    ) -> bool {
        super::attachment_ignores_explosion(explosion, world)
    }

    fn write_custom_nbt(&self, nbt: &mut NbtCompound) {
        let index = self.entity.data.load(Ordering::Relaxed) as u8;
        let direction = BlockDirection::from_index(index).unwrap_or(BlockDirection::South);
        nbt.put_byte("facing", facing_to_horizontal(direction) as i8);
        let variant_id = self.variant_id.load(Ordering::Relaxed);
        let variant_str =
            self.entity
                .resolve_dynamic_entry_id("minecraft:painting_variant", variant_id, |_id| {
                    self.variant().asset_id().to_string()
                });
        nbt.put_string("variant", variant_str);
    }

    fn read_custom_nbt(&self, nbt: &NbtCompound) {
        let facing = facing_from_nbt(nbt);
        self.entity
            .data
            .store(i32::from(facing.to_index()), Ordering::Relaxed);
        if let Some(variant_str) = nbt
            .get_string("variant")
            .or_else(|| nbt.get_string("Motive"))
            && let Some(raw_id) =
                self.entity
                    .resolve_dynamic_raw_id("minecraft:painting_variant", variant_str, |n| {
                        PaintingVariant::from_name(n).map(|v| v.id())
                    })
        {
            self.variant_id.store(raw_id, Ordering::Relaxed);
            self.sync_variant();
        }
    }

    fn get_entity(&self) -> &Entity {
        &self.entity
    }

    /// Vanilla `HangingEntity.trackingPosition`: the block it hangs in.
    fn tracking_position(&self) -> Vector3<f64> {
        self.hanging_block(self.entity.pos.load()).0.to_f64()
    }

    /// Vanilla `BlockAttachedEntity.setPos`: it hangs in the block containing the
    /// target and takes its place there.
    fn teleport_with_cause(
        &self,
        position: Vector3<f64>,
        yaw: Option<f32>,
        pitch: Option<f32>,
        world: Arc<World>,
        cause: TeleportCause,
    ) -> Option<Vector3<f64>> {
        let position = self.entity.fire_teleport_event(position)?;
        let variant = self.variant();
        let position = super::hanging_position(
            BlockPos::floored_v(position),
            self.facing(),
            variant.width(),
            variant.height(),
        );
        self.entity
            .teleport_and_return(position, yaw, pitch, &world, cause)?;
        Some(position)
    }

    fn get_living_entity(&self) -> Option<&LivingEntity> {
        None
    }

    fn init_data_tracker(&self) {
        self.sync_variant();
    }

    fn java_spawn_metadata(&self, version: JavaMinecraftVersion) -> Option<Box<[u8]>> {
        let mut metadata = Vec::new();
        Metadata::new(
            pumpkin_data::tracked_data::painting::DATA_PAINTING_VARIANT_ID,
            self.variant_holder_id(),
        )
        .write(&mut metadata, &version)
        .ok()?;
        metadata.push(255);
        Some(metadata.into_boxed_slice())
    }

    fn set_variant_name(&self, name: &str) {
        if let Some(variant) = PaintingVariant::from_name(name) {
            self.set_variant(variant);
        } else if let Some(server) = self.entity.world.load().server.upgrade()
            && let Some(raw_id) = server
                .datapack_manager
                .get_dynamic_registry_raw_id("minecraft:painting_variant", name)
        {
            self.variant_id.store(raw_id, Ordering::Relaxed);
            self.sync_variant();
        }
    }

    fn tick(&self, caller: &dyn EntityBase, server: &Server) {
        self.entity.tick(caller, server);
        if super::support_check_due(&self.ticks_since_last_check)
            && !self.entity.is_removed()
            && !self.survives()
            && super::may_break(&self.entity, None)
        {
            self.entity.remove();
            self.drop_painting(None);
        }
    }

    /// Vanilla `BlockAttachedEntity.move`: what moves it takes it off its block.
    fn move_by(&self, _caller: &dyn EntityBase, _mover: MoverType, motion: Vector3<f64>) {
        if motion.length_squared() > 0.0
            && !self.entity.is_removed()
            && super::may_break(&self.entity, None)
            && super::kill_with_damage(self, &self.last_damage, None)
        {
            self.drop_painting(None);
        }
    }

    fn damage_with_context(
        &self,
        _caller: &dyn EntityBase,
        _amount: f32,
        damage_type: DamageType,
        _position: Option<Vector3<f64>>,
        _source: Option<&dyn EntityBase>,
        cause: Option<&dyn EntityBase>,
    ) -> bool {
        if self.entity.is_invulnerable_to(&damage_type, cause)
            || super::mob_damage_blocked(&self.entity, cause)
            || (!self.entity.is_removed() && !super::may_break(&self.entity, cause))
        {
            return false;
        }
        if super::kill_with_damage(self, &self.last_damage, cause) {
            self.drop_painting(cause);
        }
        true
    }

    fn can_hit(&self) -> bool {
        self.entity.is_alive()
    }

    fn cast_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn horizontal_and_3d_facings_round_trip() {
        for horizontal in 0u8..4 {
            let direction = facing_from_horizontal(horizontal);
            assert!(direction.is_horizontal(), "{direction:?} is vertical");
            assert_eq!(facing_to_horizontal(direction), horizontal);
        }
    }

    #[test]
    fn south_two_is_not_down_zero() {
        // The old bug: south (0 in the world file) was sent as index 0, which the
        // client reads as down and rejects.
        assert_eq!(facing_from_horizontal(0), BlockDirection::South);
        assert_eq!(facing_from_horizontal(0).to_index(), 3);
    }

    #[test]
    fn missing_facing_defaults_to_south() {
        let nbt = NbtCompound::new();
        assert_eq!(facing_from_nbt(&nbt), BlockDirection::South);
        assert_eq!(facing_from_nbt(&nbt).to_index(), 3);

        let mut with_facing = NbtCompound::new();
        with_facing.put_byte("facing", 1);
        assert_eq!(facing_from_nbt(&with_facing), BlockDirection::West);
    }

    #[test]
    fn out_of_range_values_wrap_into_horizontal_directions() {
        assert!(facing_from_horizontal(4).is_horizontal());
        assert!(facing_from_horizontal(255).is_horizontal());
    }

    #[test]
    fn calculate_center_pos_works() {
        let location = BlockPos(Vector3::new(10, 64, 20));

        // 1x1 painting facing North: placed against block at (10, 64, 20)
        let pos_1x1 = PaintingEntity::calculate_center_pos(location, BlockDirection::North, 1, 1);
        assert_eq!(pos_1x1.x, 10.5);
        assert_eq!(pos_1x1.y, 64.5);
        assert!((pos_1x1.z - 19.96875).abs() < 1e-6);

        // 2x1 painting facing North: width is 2, shifts along counter-clockwise (West = -X)
        let pos_2x1 = PaintingEntity::calculate_center_pos(location, BlockDirection::North, 2, 1);
        assert_eq!(pos_2x1.x, 10.0);
        assert_eq!(pos_2x1.y, 64.5);
        assert!((pos_2x1.z - 19.96875).abs() < 1e-6);

        // 2x2 painting facing North: height is 2, shifts +0.5 along Y
        let pos_2x2 = PaintingEntity::calculate_center_pos(location, BlockDirection::North, 2, 2);
        assert_eq!(pos_2x2.x, 10.0);
        assert_eq!(pos_2x2.y, 65.0);
        assert!((pos_2x2.z - 19.96875).abs() < 1e-6);

        // 4x4 painting facing North
        let pos_4x4 = PaintingEntity::calculate_center_pos(location, BlockDirection::North, 4, 4);
        assert_eq!(pos_4x4.x, 10.0);
        assert_eq!(pos_4x4.y, 65.0);
        assert!((pos_4x4.z - 19.96875).abs() < 1e-6);

        // 1x1 painting facing South: placed on south face of (10, 64, 20) -> target is (10, 64, 21)
        let pos_south = PaintingEntity::calculate_center_pos(location, BlockDirection::South, 1, 1);
        assert_eq!(pos_south.x, 10.5);
        assert_eq!(pos_south.y, 64.5);
        assert!((pos_south.z - 21.03125).abs() < 1e-6);
    }

    #[test]
    fn variant_resolution() {
        assert_eq!(
            PaintingVariant::from_name("minecraft:kebab"),
            Some(PaintingVariant::Kebab)
        );
        assert_eq!(
            PaintingVariant::from_name("kebab"),
            Some(PaintingVariant::Kebab)
        );
        assert_eq!(PaintingVariant::from_name("invalid"), None);
        assert_eq!(PaintingVariant::Kebab.asset_id(), "minecraft:kebab");
    }

    #[test]
    fn a_broken_painting_drops_itself_with_its_name() -> Result<(), Box<dyn std::error::Error>> {
        use crate::entity::item::ItemEntity;

        use pumpkin_util::text::{TextComponent, color::NamedColor};

        let world = crate::test_support::TestWorld::new();
        let pos = Vector3::new(8.5, 65.5, 8.031_25);
        for drops in [true, false] {
            world.level_info.rcu(|info| {
                let mut info = (**info).clone();
                info.game_rules.entity_drops = drops;
                info
            });
            let painting = Arc::new(PaintingEntity::new(Entity::new(
                world.clone(),
                pos,
                &EntityType::PAINTING,
            )));
            let south = i32::from(BlockDirection::South.to_index());
            painting.entity.data.store(south, Ordering::Relaxed);
            let name = TextComponent::text("Sunset").color_named(NamedColor::Gold);
            painting.set_custom_name(name.clone());
            assert!(world.add_entity_silent(painting.clone()));
            painting.damage_with_context(
                painting.as_ref(),
                1.0,
                DamageType::GENERIC,
                None,
                None,
                None,
            );
            assert!(painting.entity.is_removed());
            let entities = world.entities.load();
            if !drops {
                assert!(entities.is_empty());
                continue;
            }
            let item = entities
                .first()
                .and_then(|entity| entity.cast_any().downcast_ref::<ItemEntity>())
                .ok_or("nothing dropped")?;
            let stack = item
                .get_item_stack()
                .lock()
                .map_err(|error| error.to_string())?
                .clone();
            assert_eq!(stack.item, &Item::PAINTING);
            assert_eq!(stack.get_custom_name(), Some(&name));
            let dropped = item.get_entity().pos.load();
            assert_eq!((dropped.x, dropped.y), (pos.x, pos.y));
            assert!((dropped.z - pos.z - 0.15).abs() < 1.0e-6);
            world.entities.store(Arc::new(Vec::new()));
        }
        Ok(())
    }
}
