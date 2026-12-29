//! What mods hear of an entity after its tick, when no lock is held.
use super::World;
use crate::entity::r#type::entity_type_from_nbt;
use crate::entity::{EntityBase, RemovalReason};
use crate::mods::hooks::Call;
use crate::mods::questions::{
    self, ENTITY_ADDED, ENTITY_LOADING, ENTITY_REMOVED, EQUIPMENT_CHANGED, SECTION_CHANGED,
};
use pumpkin_data::entity::EntityType;
use pumpkin_data::tag::Taggable;
use pumpkin_nbt::tag::NbtTag;
use pumpkin_util::math::get_section_cord;
use pumpkin_util::math::vector3::Vector3;
use pumpkin_world::chunk::ChunkEntityData;
use std::sync::PoisonError;
use std::sync::atomic::Ordering;
use uuid::Uuid;

/// An entity that came into a world or left it.
pub(super) struct Move {
    entity: Uuid,
    kind: &'static EntityType,
    place: Vector3<f64>,
    how: How,
}

enum How {
    Added { saved: bool },
    Removed(RemovalReason),
}

impl World {
    /// The saved entities that mods do not let back. They are asked without a lock.
    pub(super) fn refused_entities(&self, chunk: &ChunkEntityData) -> Vec<Uuid> {
        if !questions::has_listeners(self, ENTITY_LOADING) || chunk.live.load(Ordering::Acquire) {
            return Vec::new();
        }
        let saved = chunk.data.lock().unwrap_or_else(PoisonError::into_inner);
        let saved = saved.clone();
        let refused = saved.iter().filter_map(|nbt| {
            let (entity, kind) = (nbt.get_uuid("UUID")?, entity_type_from_nbt(nbt)?);
            let place = nbt.get_list("Pos")?;
            let place = |index: usize| place.get(index).and_then(NbtTag::extract_double);
            let place = Vector3::new(place(0)?, place(1)?, place(2)?);
            let data = |data: Call| data.with(&entity).with(&kind).with(&place);
            (!questions::decide(self, ENTITY_LOADING, data, true)).then_some(entity)
        });
        refused.collect()
    }

    pub(super) fn note_added(&self, entity: &dyn EntityBase, saved: bool) {
        self.note_move(ENTITY_ADDED, entity, How::Added { saved });
    }

    pub(super) fn note_removed(&self, entity: &dyn EntityBase, reason: RemovalReason) {
        self.note_move(ENTITY_REMOVED, entity, How::Removed(reason));
    }

    /// Entities come and go while locks are held, so mods hear of it later.
    fn note_move(&self, news: &str, entity: &dyn EntityBase, how: How) {
        if entity.get_player().is_some() || !questions::has_listeners(self, news) {
            return;
        }
        let base = entity.get_entity();
        let news = Move {
            entity: base.entity_uuid,
            kind: base.entity_type,
            place: base.pos.load(),
            how,
        };
        let mut moves = self
            .entity_moves
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        moves.push(news);
    }

    pub(super) fn tell_entity_moves(&self) {
        let moves = std::mem::take(
            &mut *self
                .entity_moves
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        for news in moves {
            let name = match news.how {
                How::Added { .. } => ENTITY_ADDED,
                How::Removed(_) => ENTITY_REMOVED,
            };
            questions::tell(self, name, |data| {
                let data = data.with(&news.entity).with(&news.kind).with(&news.place);
                match news.how {
                    How::Added { saved } => data.with(&saved),
                    How::Removed(reason) => data.with(&reason_name(reason).to_owned()),
                }
            });
        }
    }
}

const fn reason_name(reason: RemovalReason) -> &'static str {
    match reason {
        RemovalReason::Killed => "killed",
        RemovalReason::Discarded => "discarded",
        RemovalReason::UnloadedToChunk | RemovalReason::UnloadedWithPlayer => "unloaded",
        RemovalReason::ChangedDimension => "changed_dimension",
    }
}

pub(super) fn tell(entity: &dyn EntityBase) {
    let world = entity.get_entity().world.load();
    tell_section(&world, entity);
    tell_equipment(&world, entity);
}

fn tell_equipment(world: &World, entity: &dyn EntityBase) {
    let Some(living) = entity.get_living_entity() else {
        return;
    };
    if !questions::has_listeners(world, EQUIPMENT_CHANGED) {
        return;
    }
    for (slot, old, new) in living.take_equipment_news() {
        questions::tell(world, EQUIPMENT_CHANGED, |data| {
            let data = data.with(entity).with(&slot.to_name().to_string());
            data.with(&old).with(&new)
        });
    }
}

fn tell_section(world: &World, entity: &dyn EntityBase) {
    if !questions::has_listeners(world, SECTION_CHANGED) {
        return;
    }
    let base = entity.get_entity();
    let is_named = || base.entity_type.is_tagged_with("#pumpkin:tells_sections") == Some(true);
    if entity.get_player().is_none() && !is_named() {
        return;
    }
    let place = base.block_pos.load().0;
    let new = Vector3::new(
        get_section_cord(place.x),
        get_section_cord(place.y),
        get_section_cord(place.z),
    );
    let old = base.told_section.swap(Some(new));
    if let Some(old) = old.filter(|old| *old != new) {
        questions::tell(world, SECTION_CHANGED, |data| {
            data.with(entity).with(&old).with(&new)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::ai::test_support::{java_sound_recipient, server_with_mods};
    use crate::mods::questions::tests::Answers;
    use pumpkin_data::dimension::Dimension;
    use std::sync::{Arc, Mutex};

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mods_hear_of_new_sections() -> Result<(), Box<dyn std::error::Error>> {
        let mods = Arc::new(Answers {
            answers: Vec::new(),
            news: Mutex::default(),
        });
        let folder = tempfile::tempdir()?;
        let server = server_with_mods(&folder, mods.clone()).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "walker")?;
        let told = |x| {
            player.get_entity().set_pos(Vector3::new(x, 64.0, 1.0));
            tell(player.as_ref());
            let news = mods.news.lock().map_err(|_| "lock")?;
            let news = news.iter().filter(|news| *news == SECTION_CHANGED);
            Ok::<_, &str>(news.count())
        };
        assert_eq!((told(1.0)?, told(9.0)?, told(17.0)?), (0, 0, 1));
        server.shutdown().await;
        Ok(())
    }
}

#[cfg(test)]
mod equipment_tests {
    use super::*;
    use crate::entity::ai::test_support::server_with_mods;
    use crate::entity::r#type::from_type;
    use crate::mods::questions::tests::Answers;
    use pumpkin_data::data_component_impl::EquipmentSlot;
    use pumpkin_data::dimension::Dimension;
    use pumpkin_data::entity::EntityType;
    use pumpkin_data::item::Item;
    use pumpkin_data::item_stack::ItemStack;
    use std::sync::{Arc, Mutex};

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mods_hear_of_new_equipment() -> Result<(), Box<dyn std::error::Error>> {
        let mods = Arc::new(Answers {
            answers: Vec::new(),
            news: Mutex::default(),
        });
        let folder = tempfile::tempdir()?;
        let server = server_with_mods(&folder, mods.clone()).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let position = Vector3::new(1.0, 64.0, 1.0);
        let zombie = from_type(&EntityType::ZOMBIE, position, &world, uuid::Uuid::new_v4());
        let living = zombie.get_living_entity().ok_or("not living")?;
        let wear = |item| {
            living.send_equipment_changes(&[(EquipmentSlot::HEAD, ItemStack::new(1, item))]);
            tell(zombie.as_ref());
            let news = mods.news.lock().map_err(|_| "lock")?;
            let news = news.iter().filter(|news| *news == EQUIPMENT_CHANGED);
            Ok::<_, &str>(news.count())
        };
        let helmets = [&Item::IRON_HELMET, &Item::IRON_HELMET, &Item::GOLDEN_HELMET];
        assert_eq!(helmets.map(wear), [Ok(1), Ok(1), Ok(2)]);
        server.shutdown().await;
        Ok(())
    }
}

#[cfg(test)]
mod move_tests {
    use super::*;
    use crate::entity::ai::test_support::server_with_mods;
    use crate::entity::r#type::from_type;
    use crate::mods::Answer;
    use crate::mods::questions::tests::Answers;
    use pumpkin_data::dimension::Dimension;
    use pumpkin_nbt::compound::NbtCompound;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mods_keep_saved_entities_out() -> Result<(), Box<dyn std::error::Error>> {
        for (answer, expected) in [(Answer::Usual, 1), (Answer::No, 0)] {
            let mods = Arc::new(Answers {
                answers: vec![(ENTITY_LOADING, answer, vec![1])],
                news: Mutex::default(),
            });
            let folder = tempfile::tempdir()?;
            let server = server_with_mods(&folder, mods).await?;
            let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
            let place = Vector3::new(1.0, 80.0, 1.0);
            let cow = from_type(&EntityType::COW, place, &world, Uuid::new_v4());
            let mut nbt = NbtCompound::new();
            nbt.put_string("id", "minecraft:cow".to_owned());
            cow.write_nbt(&mut nbt);
            let chunk = Arc::new(ChunkEntityData {
                x: 0,
                z: 0,
                data: Mutex::new(vec![nbt]),
                live: AtomicBool::new(false),
                dirty: AtomicBool::new(false),
                last_move: 0.into(),
            });
            let entities = world.activate_entity_chunk(&chunk).ok_or("not live")?;
            assert_eq!(entities.len(), expected);
            server.shutdown().await;
        }
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mods_hear_who_comes_and_goes() -> Result<(), Box<dyn std::error::Error>> {
        let mods = Arc::new(Answers {
            answers: Vec::new(),
            news: Mutex::default(),
        });
        let folder = tempfile::tempdir()?;
        let server = server_with_mods(&folder, mods.clone()).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        world.tell_entity_moves();
        mods.news.lock().map_err(|_| "lock")?.clear();
        let place = Vector3::new(0.0, 80.0, 0.0);
        let cow = from_type(&EntityType::COW, place, &world, Uuid::new_v4());
        assert!(world.add_entity_silent(cow.clone()));
        world.remove_entity(cow.as_ref());
        assert!(mods.news.lock().map_err(|_| "lock")?.is_empty());
        world.tell_entity_moves();
        world.tell_entity_moves();
        let news = mods.news.lock().map_err(|_| "lock")?.clone();
        assert_eq!(news, [ENTITY_ADDED, ENTITY_REMOVED]);
        server.shutdown().await;
        Ok(())
    }
}
