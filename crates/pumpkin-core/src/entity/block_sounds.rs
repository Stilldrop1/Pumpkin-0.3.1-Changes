//! Sounds that packs give to blocks for steps and landings.
//!
//! The data map `pumpkin:walk_sounds` of blocks has the names of sounds in `step`, `fall` and
//! `hard_fall`. Each is one name or a list, of which one is taken. `volume` and `pitch` are 1
//! without a value, and a list of two is a range. A block can have other sounds for some of its states.
use super::EntityBase;
use pumpkin_data::BlockState;
use pumpkin_data::data_maps;
use rand::seq::IndexedRandom;
use serde_json::Value;

/// Plays the sound that packs give to the block. `false` if there is none.
pub(super) fn play<E: EntityBase + ?Sized>(
    entity: &E,
    state: &BlockState,
    kinds: &[&str],
    volume: f32,
    pitch: f32,
) -> bool {
    let Some(sounds) = data_maps::state_value("pumpkin:walk_sounds", state.id) else {
        return false;
    };
    let Some(sound) = kinds.iter().find_map(|kind| pick(sounds.get(kind)?)) else {
        return false;
    };
    let number = |name| sounds.get(name).and_then(number).unwrap_or(1.0);
    let base = entity.get_entity();
    if !base.is_silent() {
        base.world.load().play_named_sound(
            sound,
            entity.sound_source(),
            &base.pos.load(),
            volume * number("volume"),
            pitch * number("pitch"),
        );
    }
    true
}

/// A number, or one by chance from a range.
fn number(value: &Value) -> Option<f32> {
    let Value::Array(range) = value else {
        return Some(value.as_f64()? as f32);
    };
    let [from, to] = range.as_slice() else {
        return None;
    };
    let (from, to) = (from.as_f64()? as f32, to.as_f64()? as f32);
    Some((to - from).mul_add(rand::random::<f32>(), from))
}

fn pick(sounds: &Value) -> Option<&str> {
    match sounds {
        Value::Array(sounds) => sounds.choose(&mut rand::rng())?.as_str(),
        sound => sound.as_str(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::Entity;
    use crate::entity::ai::test_support::server;
    use crate::entity::experience_orb::ExperienceOrbEntity;
    use pumpkin_data::Block;
    use pumpkin_data::data_maps::DataMap;
    use pumpkin_data::dimension::Dimension;
    use pumpkin_data::entity::EntityType;
    use pumpkin_data::tag::RegistryKey;
    use pumpkin_util::math::vector3::Vector3;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn packs_choose_the_sounds_of_steps() -> Result<(), Box<dyn std::error::Error>> {
        let glass = &Block::WARPED_WART_BLOCK;
        let sounds = serde_json::json!({ "step": ["test:tap", "test:tap"], "fall": "test:thud" });
        data_maps::add(vec![DataMap {
            registry: RegistryKey::Block,
            name: "pumpkin:walk_sounds".to_owned(),
            for_clients: true,
            values: [(
                glass.id.as_u16(),
                ("minecraft:warped_wart_block".to_owned(), sounds.clone()),
            )]
            .into(),
        }]);
        assert_eq!(pick(&sounds["step"]), Some("test:tap"));
        let pitch = number(&serde_json::json!([0.5, 0.75])).ok_or("no number")?;
        assert!((0.5..=0.75).contains(&pitch));
        assert_eq!(number(&serde_json::json!([1.0])), None);
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let entity = Entity::new(world, Vector3::default(), &EntityType::EXPERIENCE_ORB);
        let orb = ExperienceOrbEntity::new(entity, 1);
        let has = |block: &Block, kinds: &[&str]| play(&orb, block.default_state, kinds, 1.0, 1.0);
        assert!(has(glass, &["step"]));
        assert!(has(glass, &["hard_fall", "fall"]));
        assert!(!has(glass, &["hard_fall"]));
        assert!(!has(&Block::STONE, &["step"]));
        server.shutdown().await;
        Ok(())
    }
}
