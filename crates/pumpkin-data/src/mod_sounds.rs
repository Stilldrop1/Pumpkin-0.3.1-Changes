//! Sounds declared by mods. They have no numbers: clients are told their names.
use crate::data_component_impl::{IdOr, SoundEvent};
use crate::sound::Sound;
use std::collections::BTreeMap;
use std::sync::{PoisonError, RwLock};

/// From how many blocks away they are heard, if that does not depend on the volume.
static PUBLISHED: RwLock<BTreeMap<String, Option<f32>>> = RwLock::new(BTreeMap::new());

/// Replaces the sounds of mods.
pub fn publish(sounds: BTreeMap<String, Option<f32>>) {
    *PUBLISHED.write().unwrap_or_else(PoisonError::into_inner) = sounds;
}

/// The names of the sounds of mods.
#[must_use]
pub fn names() -> Vec<String> {
    let published = PUBLISHED.read().unwrap_or_else(PoisonError::into_inner);
    published.keys().cloned().collect()
}

/// A sound of vanilla or of a mod.
#[must_use]
pub fn find(name: &str) -> Option<IdOr<SoundEvent>> {
    let vanilla = Sound::from_name(name.strip_prefix("minecraft:").unwrap_or(name));
    vanilla.map(IdOr::Id).or_else(|| {
        let published = PUBLISHED.read().unwrap_or_else(PoisonError::into_inner);
        let range = *published.get(name)?;
        Some(IdOr::Value(SoundEvent {
            sound_name: name.to_owned(),
            range,
        }))
    })
}
