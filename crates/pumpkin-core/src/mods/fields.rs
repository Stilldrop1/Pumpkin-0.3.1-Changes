//! How mods see the fields of an event. Numbers are big-endian, and lists and texts start with a
//! length. Things like players are given by their id. A mod can not replace those.
use crate::entity::EntityBase;
use crate::entity::player::Player;
use crate::plugin::api::events;
use crate::world::World;
use bytes::Bytes;
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::{Block, BlockDirection, BlockStateId, Enchantment, entity::EntityType};
use pumpkin_util::GameMode;
use pumpkin_util::math::{position::BlockPos, vector2::Vector2, vector3::Vector3};
use pumpkin_util::text::TextComponent;
use pumpkin_world::chunk::ChunkData;
use std::any::Any;
use std::fmt::Debug;
use std::sync::Arc;
use uuid::Uuid;

/// What is left of the data of a mod.
pub struct Input<'a>(pub &'a [u8]);

impl<'a> Input<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (head, tail) = self.0.split_at_checked(count)?;
        self.0 = tail;
        Some(head)
    }

    fn part(&mut self) -> Option<&'a [u8]> {
        let length = u32::read(self)?;
        self.take(length as usize)
    }
}

pub(super) fn write_part(part: &[u8], out: &mut Vec<u8>) {
    Value::write(&(part.len() as u32), out);
    out.extend(part);
}

/// A field of an event.
pub trait EventField {
    fn write(&self, out: &mut Vec<u8>);

    /// Nothing if this can not become what the mod sent.
    fn accepts(&self, input: &mut Input<'_>) -> Option<()> {
        self.same(input)
    }

    fn change(&mut self, input: &mut Input<'_>) -> Option<()> {
        self.same(input)
    }

    /// Takes the field from the input, where it has to be as it was.
    fn same(&self, input: &mut Input<'_>) -> Option<()> {
        let mut own = Vec::new();
        self.write(&mut own);
        same_bytes(&own, input)
    }
}

fn same_bytes(own: &[u8], input: &mut Input<'_>) -> Option<()> {
    (input.take(own.len())? == own).then_some(())
}

/// A field that a mod can replace.
pub trait Value: Sized {
    fn write(&self, out: &mut Vec<u8>);
    fn read(input: &mut Input<'_>) -> Option<Self>;

    /// Takes the value from the input, where it has to be as it was.
    fn same(&self, input: &mut Input<'_>) -> Option<()> {
        let mut own = Vec::new();
        Value::write(self, &mut own);
        same_bytes(&own, input)
    }
}

impl<T: Value> EventField for T {
    fn write(&self, out: &mut Vec<u8>) {
        Value::write(self, out);
    }

    fn accepts(&self, input: &mut Input<'_>) -> Option<()> {
        T::read(input).map(drop)
    }

    fn change(&mut self, input: &mut Input<'_>) -> Option<()> {
        *self = T::read(input)?;
        Some(())
    }

    fn same(&self, input: &mut Input<'_>) -> Option<()> {
        Value::same(self, input)
    }
}

macro_rules! numbers {
    ($($number:ty),*) => {$(
        impl Value for $number {
            fn write(&self, out: &mut Vec<u8>) {
                out.extend(self.to_be_bytes());
            }
            fn read(input: &mut Input<'_>) -> Option<Self> {
                let bytes = input.take(size_of::<Self>())?;
                Some(Self::from_be_bytes(bytes.try_into().ok()?))
            }
        }
    )*};
}
numbers!(u8, u16, i16, u32, i32, u64, i64);

macro_rules! finite_numbers {
    ($($number:ty),*) => {$(
        impl Value for $number {
            fn write(&self, out: &mut Vec<u8>) {
                out.extend(self.to_be_bytes());
            }
            fn read(input: &mut Input<'_>) -> Option<Self> {
                let bytes = input.take(size_of::<Self>())?;
                let number = Self::from_be_bytes(bytes.try_into().ok()?);
                number.is_finite().then_some(number)
            }
        }
    )*};
}
finite_numbers!(f32, f64);

impl Value for usize {
    fn write(&self, out: &mut Vec<u8>) {
        Value::write(&(*self as u64), out);
    }
    fn read(input: &mut Input<'_>) -> Option<Self> {
        u64::read(input)?.try_into().ok()
    }
}

impl Value for bool {
    fn write(&self, out: &mut Vec<u8>) {
        out.push(u8::from(*self));
    }
    fn read(input: &mut Input<'_>) -> Option<Self> {
        match u8::read(input)? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
}

impl Value for String {
    fn write(&self, out: &mut Vec<u8>) {
        write_part(self.as_bytes(), out);
    }
    fn read(input: &mut Input<'_>) -> Option<Self> {
        std::str::from_utf8(input.part()?).ok().map(str::to_owned)
    }
}

impl Value for Bytes {
    fn write(&self, out: &mut Vec<u8>) {
        write_part(self, out);
    }
    fn read(input: &mut Input<'_>) -> Option<Self> {
        input.part().map(Self::copy_from_slice)
    }
}

impl Value for Uuid {
    fn write(&self, out: &mut Vec<u8>) {
        out.extend(self.as_bytes());
    }
    fn read(input: &mut Input<'_>) -> Option<Self> {
        Self::from_slice(input.take(16)?).ok()
    }
}

impl Value for BlockPos {
    fn write(&self, out: &mut Vec<u8>) {
        Value::write(&self.0, out);
    }
    fn read(input: &mut Input<'_>) -> Option<Self> {
        Value::read(input).map(Self)
    }
}

impl<T: Value> Value for Vector3<T> {
    fn write(&self, out: &mut Vec<u8>) {
        for part in [&self.x, &self.y, &self.z] {
            Value::write(part, out);
        }
    }
    fn read(input: &mut Input<'_>) -> Option<Self> {
        Some(Self {
            x: T::read(input)?,
            y: T::read(input)?,
            z: T::read(input)?,
        })
    }
}

impl Value for Vector2<i32> {
    fn write(&self, out: &mut Vec<u8>) {
        Value::write(&self.x, out);
        Value::write(&self.y, out);
    }
    fn read(input: &mut Input<'_>) -> Option<Self> {
        Some(Self::new(i32::read(input)?, i32::read(input)?))
    }
}

impl Value for [i32; 3] {
    fn write(&self, out: &mut Vec<u8>) {
        for part in self {
            Value::write(part, out);
        }
    }
    fn read(input: &mut Input<'_>) -> Option<Self> {
        Some([i32::read(input)?, i32::read(input)?, i32::read(input)?])
    }
}

impl<A: Value, B: Value> Value for (A, B) {
    fn write(&self, out: &mut Vec<u8>) {
        Value::write(&self.0, out);
        Value::write(&self.1, out);
    }
    fn read(input: &mut Input<'_>) -> Option<Self> {
        Some((A::read(input)?, B::read(input)?))
    }
}

impl<T: Value> Value for Option<T> {
    fn write(&self, out: &mut Vec<u8>) {
        Value::write(&self.is_some(), out);
        if let Some(value) = self {
            Value::write(value, out);
        }
    }
    fn read(input: &mut Input<'_>) -> Option<Self> {
        if bool::read(input)? {
            T::read(input).map(Some)
        } else {
            Some(None)
        }
    }
}

impl<T: Value> Value for Vec<T> {
    fn write(&self, out: &mut Vec<u8>) {
        Value::write(&(self.len() as u32), out);
        for value in self {
            Value::write(value, out);
        }
    }
    fn read(input: &mut Input<'_>) -> Option<Self> {
        let length = u32::read(input)?;
        (0..length).map(|_| T::read(input)).collect()
    }
}

/// The NBT that an item is saved as. Nothing is an empty stack.
impl Value for ItemStack {
    fn write(&self, out: &mut Vec<u8>) {
        let nbt = self
            .to_nbt()
            .map(|nbt| pumpkin_nbt::Nbt::from(nbt).write_unnamed());
        write_part(nbt.as_deref().unwrap_or_default(), out);
    }
    fn read(input: &mut Input<'_>) -> Option<Self> {
        let nbt = input.part()?;
        if nbt.is_empty() {
            return Some(Self::EMPTY.clone());
        }
        let mut reader =
            pumpkin_nbt::deserializer::NbtReadHelperJava::new(std::io::Cursor::new(nbt));
        let nbt = pumpkin_nbt::Nbt::read_unnamed(&mut reader).ok()?;
        Self::read_item_stack(&nbt.root_tag)
    }
    /// The parts of the NBT are in another order each time.
    fn same(&self, input: &mut Input<'_>) -> Option<()> {
        <Self as Value>::read(input)?.are_equal(self).then_some(())
    }
}

/// The JSON of the text.
impl Value for TextComponent {
    fn write(&self, out: &mut Vec<u8>) {
        write_part(&serde_json::to_vec(&self.0).unwrap_or_default(), out);
    }
    fn read(input: &mut Input<'_>) -> Option<Self> {
        serde_json::from_slice(input.part()?).ok().map(Self)
    }
}

impl Value for BlockStateId {
    fn write(&self, out: &mut Vec<u8>) {
        Value::write(&self.as_u16(), out);
    }
    fn read(input: &mut Input<'_>) -> Option<Self> {
        Self::from_number(u16::read(input)?)
    }
}

impl Value for GameMode {
    fn write(&self, out: &mut Vec<u8>) {
        out.push(*self as u8);
    }
    fn read(input: &mut Input<'_>) -> Option<Self> {
        Self::try_from(u8::read(input)?).ok()
    }
}

macro_rules! by_name {
    ($($thing:ty: $name:ident),*) => {$(
        impl Value for &'static $thing {
            fn write(&self, out: &mut Vec<u8>) {
                write_part(self.$name.as_bytes(), out);
            }
            fn read(input: &mut Input<'_>) -> Option<Self> {
                <$thing>::from_name(std::str::from_utf8(input.part()?).ok()?)
            }
        }
    )*};
}

impl Value for &'static Item {
    fn write(&self, out: &mut Vec<u8>) {
        write_part(self.registry_key.as_bytes(), out);
    }
    fn read(input: &mut Input<'_>) -> Option<Self> {
        let name = std::str::from_utf8(input.part()?).ok()?;
        Item::from_registry_key(name.strip_prefix("minecraft:").unwrap_or(name))
    }
}

by_name!(Block: name, EntityType: resource_name, Enchantment: name);

macro_rules! fixed {
    ($($field:ty: |$value:ident, $out:ident| $write:expr;)*) => {$(
        impl EventField for $field {
            fn write(&self, $out: &mut Vec<u8>) {
                let $value = self;
                $write;
            }
        }
    )*};
}

impl EventField for dyn EntityBase + '_ {
    fn write(&self, out: &mut Vec<u8>) {
        write_entity(self, out);
    }
}

impl EventField for World {
    fn write(&self, out: &mut Vec<u8>) {
        write_part(self.dimension.minecraft_name.as_bytes(), out);
    }
}

impl EventField for Player {
    fn write(&self, out: &mut Vec<u8>) {
        out.extend(self.gameprofile.id.as_bytes());
    }
}

fn write_entity(entity: &dyn EntityBase, out: &mut Vec<u8>) {
    out.extend(entity.get_entity().entity_uuid.as_bytes());
}

pub(super) fn write_optional<T>(
    value: Option<T>,
    out: &mut Vec<u8>,
    write: impl FnOnce(T, &mut Vec<u8>),
) {
    out.push(u8::from(value.is_some()));
    if let Some(value) = value {
        write(value, out);
    }
}

/// The name of the variant.
pub(super) fn write_choice(choice: &impl Debug, out: &mut Vec<u8>) {
    write_part(format!("{choice:?}").as_bytes(), out);
}

fixed! {
    Arc<Player>: |player, out| EventField::write(player.as_ref(), out);
    Option<Arc<Player>>: |player, out| write_optional(player.as_ref(), out, EventField::write);
    Vec<Arc<Player>>: |players, out| {
        Value::write(&(players.len() as u32), out);
        for player in players {
            EventField::write(player, out);
        }
    };
    Arc<dyn EntityBase>: |entity, out| write_entity(entity.as_ref(), out);
    Option<Arc<dyn EntityBase>>: |entity, out| write_optional(entity.as_deref(), out, write_entity);
    Arc<World>: |world, out| EventField::write(world.as_ref(), out);
    Arc<ChunkData>: |chunk, out| Value::write(&(chunk.x, chunk.z), out);
    Arc<tokio::sync::RwLock<ChunkData>>: |chunk, out| {
        write_optional(chunk.try_read().ok(), out, |chunk, out| {
            Value::write(&(chunk.x, chunk.z), out);
        });
    };
    // Only plugins know what this is.
    Arc<dyn Any + Send + Sync>: |_value, _out| {};
    std::net::SocketAddr: |address, out| write_part(address.to_string().as_bytes(), out);
    pumpkin_data::damage::DamageType: |kind, out| write_part(
        pumpkin_data::data_component_impl::IDSetContent::to_string(kind).as_bytes(),
        out,
    );
    pumpkin_protocol::java::client::dialog::Dialog: |dialog, out| write_choice(dialog, out);
    BlockDirection: |choice, out| write_choice(choice, out);
    Option<BlockDirection>: |choice, out| write_optional(choice.as_ref(), out, write_choice);
    Option<pumpkin_data::screen::WindowType>: |choice, out| write_optional(choice.as_ref(), out, write_choice);
    pumpkin_util::Hand: |choice, out| write_choice(choice, out);
    pumpkin_util::version::JavaMinecraftVersion: |choice, out| write_choice(choice, out);
    pumpkin_util::version::BedrockMinecraftVersion: |choice, out| write_choice(choice, out);
    pumpkin_protocol::ConnectionState: |choice, out| write_choice(choice, out);
    pumpkin_protocol::java::server::play::ActionType: |choice, out| write_choice(choice, out);
    pumpkin_inventory::screen_handler::ClickType: |choice, out| write_choice(choice, out);
    events::entity::entity_dye::DyeColor: |choice, out| write_choice(choice, out);
    events::entity::entity_target::TargetReason: |choice, out| write_choice(choice, out);
    events::player::fish::PlayerFishState: |choice, out| write_choice(choice, out);
    events::player::player_interact_event::InteractAction: |choice, out| write_choice(choice, out);
    events::player::player_teleport::TeleportCause: |choice, out| write_choice(choice, out);
    events::player::player_animation::PlayerAnimationType: |choice, out| write_choice(choice, out);
    events::server::server_load::LoadType: |choice, out| write_choice(choice, out);
    events::player::async_player_pre_login::LoginResult: |choice, out| write_choice(choice, out);
    events::player::player_respawn::RespawnPlace: |choice, out| write_choice(choice, out);
    events::server::list_ping::ServerListPingAddress: |choice, out| write_choice(choice, out);
    events::block::cauldron_level_change::CauldronChangeReason: |choice, out| write_choice(choice, out);
    events::world::portal_create::PortalType: |choice, out| write_choice(choice, out);
    events::world::structure_grow::TreeType: |choice, out| write_choice(choice, out);
}

#[cfg(test)]
mod tests {
    use super::{EventField, Input};
    use pumpkin_data::Block;
    use pumpkin_data::item::Item;
    use pumpkin_data::item_stack::ItemStack;
    use pumpkin_util::math::position::BlockPos;
    use pumpkin_util::text::TextComponent;
    use std::fmt::Debug;

    fn comes_back<T: EventField + PartialEq + Debug>(value: &T, mut other: T) {
        let mut data = Vec::new();
        value.write(&mut data);
        let mut input = Input(&data);
        assert_eq!(other.change(&mut input), Some(()));
        assert!(input.0.is_empty());
        assert_eq!(*value, other);
        // Data that ends too early is refused.
        assert_eq!(other.accepts(&mut Input(&data[..data.len() - 1])), None);
    }

    #[test]
    fn values_come_back_as_they_were() {
        comes_back(&BlockPos::new(-1, 2, 3), BlockPos::new(0, 0, 0));
        comes_back(&vec![Some("a".to_owned()), None], Vec::new());
        comes_back(&&Block::STONE, &Block::AIR);
        comes_back(&TextComponent::text("hi"), TextComponent::text(""));
        assert_eq!(1.0f32.accepts(&mut Input(&f32::NAN.to_be_bytes())), None);

        let mut data = Vec::new();
        ItemStack::new(3, &Item::STICK).write(&mut data);
        let mut stack = ItemStack::EMPTY.clone();
        assert_eq!(stack.change(&mut Input(&data)), Some(()));
        assert_eq!((stack.item_count, stack.item.id), (3, Item::STICK.id));
        for _ in 0..32 {
            data.clear();
            EventField::write(&stack, &mut data);
            assert_eq!(EventField::same(&stack, &mut Input(&data)), Some(()));
        }
        assert_eq!(EventField::same(ItemStack::EMPTY, &mut Input(&data)), None);
    }
}
