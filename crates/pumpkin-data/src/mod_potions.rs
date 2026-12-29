//! Potions declared by mods, next to the generated vanilla list.
//!
//! Item data has no world, so everything uses the set published last. Items are saved with
//! the potion's key. Clients never see a mod potion's id: they are sent its colour, effects
//! and name as custom contents, which every client can show.
use crate::{
    data_component_impl::{PotionContentsImpl, StatusEffectInstance},
    potion::{Effect, Potion},
};
use std::sync::{Arc, LazyLock, PoisonError, RwLock};

/// The first numeric id a mod potion can have, far above vanilla's `u8` ids.
pub const FIRST_ID: i32 = 1024;

pub struct ModPotion {
    pub id: i32,
    /// `namespace:path`.
    pub name: String,
    pub effects: Vec<Effect>,
    pub colour: i32,
    /// Its mod is gone: items keep their key, but it does nothing.
    pub retired: bool,
}

type Set = Arc<Vec<Arc<ModPotion>>>;
static PUBLISHED: LazyLock<RwLock<Set>> = LazyLock::new(RwLock::default);

/// Replaces the published mod potions.
pub fn publish(potions: Vec<ModPotion>) {
    *PUBLISHED.write().unwrap_or_else(PoisonError::into_inner) =
        Arc::new(potions.into_iter().map(Arc::new).collect());
}

fn find(wanted: impl Fn(&ModPotion) -> bool) -> Option<Arc<ModPotion>> {
    let set = PUBLISHED
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    set.iter().find(|potion| wanted(potion)).cloned()
}

#[must_use]
pub fn by_id(id: i32) -> Option<Arc<ModPotion>> {
    (id >= FIRST_ID)
        .then(|| find(|potion| potion.id == id))
        .flatten()
}

fn vanilla(id: i32) -> Option<&'static Potion> {
    u8::try_from(id).ok().and_then(Potion::from_id)
}

/// The id of a vanilla or mod potion. Names without a namespace are vanilla's.
#[must_use]
pub fn id_of(name: &str) -> Option<i32> {
    Potion::from_name(name.strip_prefix("minecraft:").unwrap_or(name))
        .map(|potion| i32::from(potion.id))
        .or_else(|| find(|potion| potion.name == name).map(|potion| potion.id))
}

/// Like [`id_of`], but not for a potion whose mod is gone.
#[must_use]
pub fn usable_id_of(name: &str) -> Option<i32> {
    id_of(name).filter(|id| by_id(*id).is_none_or(|potion| !potion.retired))
}

/// The full key of a vanilla or mod potion.
#[must_use]
pub fn name_of(id: i32) -> Option<String> {
    vanilla(id)
        .map(|potion| format!("minecraft:{}", potion.name))
        .or_else(|| by_id(id).map(|potion| potion.name.clone()))
}

/// The effects of a vanilla or mod potion.
#[must_use]
pub fn effects_of(id: i32) -> Vec<Effect> {
    vanilla(id).map_or_else(
        || by_id(id).map_or_else(Vec::new, |potion| potion.effects.clone()),
        |potion| potion.effects.to_vec(),
    )
}

/// `item.minecraft.potion.effect.<this>` is what clients show without a custom name.
fn client_name(potion: &ModPotion) -> String {
    potion.name.replace([':', '/'], ".")
}

/// What clients are sent for contents with a mod potion, `None` for all others.
#[must_use]
pub fn client_form(contents: &PotionContentsImpl) -> Option<PotionContentsImpl> {
    let id = contents.potion_id.filter(|id| *id >= FIRST_ID)?;
    let mut sent = PotionContentsImpl {
        potion_id: None,
        ..contents.clone()
    };
    // An id of an earlier world means nothing here.
    let Some(potion) = by_id(id) else {
        return Some(sent);
    };
    sent.custom_color = sent.custom_color.or(Some(potion.colour));
    let own = potion.effects.iter().map(|effect| StatusEffectInstance {
        effect_id: effect.effect_type.minecraft_name.into(),
        amplifier: i32::from(effect.amplifier),
        duration: effect.duration,
        ambient: effect.ambient,
        show_particles: effect.show_particles,
        show_icon: effect.show_icon,
    });
    sent.custom_effects = own.chain(sent.custom_effects).collect();
    sent.custom_name = sent.custom_name.or_else(|| Some(client_name(&potion)));
    Some(sent)
}

/// Undoes [`client_form`] for a stack a creative client sends back.
#[must_use]
pub fn from_client(mut contents: PotionContentsImpl) -> PotionContentsImpl {
    let named = contents.custom_name.as_deref();
    let Some(potion) = named
        .filter(|_| contents.potion_id.is_none())
        .and_then(|name| find(|potion| client_name(potion) == name))
        .filter(|potion| contents.custom_effects.len() >= potion.effects.len())
    else {
        return contents;
    };
    contents.potion_id = Some(potion.id);
    contents.custom_name = None;
    contents.custom_effects.drain(..potion.effects.len());
    contents.custom_color = contents.custom_color.filter(|own| *own != potion.colour);
    contents
}

impl PotionContentsImpl {
    /// The colour these contents or their mod potion set, before one is mixed from effects.
    #[must_use]
    pub fn own_colour(&self) -> Option<i32> {
        self.custom_color
            .or_else(|| self.potion_id.and_then(by_id).map(|potion| potion.colour))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::{data_component_impl::DataComponentImpl, effect::StatusEffect};

    fn contents(potion_id: Option<i32>) -> PotionContentsImpl {
        PotionContentsImpl {
            potion_id,
            custom_color: None,
            custom_effects: Vec::new(),
            custom_name: None,
        }
    }

    #[test]
    fn mod_potions_are_saved_by_key_and_sent_as_custom_contents() {
        let speed = Effect {
            effect_type: &StatusEffect::SPEED,
            duration: 600,
            amplifier: 1,
            ambient: false,
            show_particles: true,
            show_icon: true,
            blend: false,
        };
        let potion = |id, name: &str, effects, retired| ModPotion {
            id,
            name: name.into(),
            effects,
            colour: 0x12_34_56,
            retired,
        };
        publish(vec![
            potion(FIRST_ID, "kit:rush/long", vec![speed], false),
            potion(FIRST_ID + 1, "old:gone", Vec::new(), true),
        ]);
        let rush = contents(id_of("kit:rush/long"));
        assert_eq!(rush.potion_id, Some(FIRST_ID));
        assert_eq!(
            PotionContentsImpl::read_data(&rush.write_data()),
            Some(rush.clone())
        );
        let sent = client_form(&rush).unwrap();
        assert_eq!(
            (sent.potion_id, sent.custom_color),
            (None, Some(0x12_34_56))
        );
        assert_eq!(sent.custom_name.as_deref(), Some("kit.rush.long"));
        assert_eq!(sent.custom_effects[0].effect_id, "minecraft:speed");
        // The client compares hashes of what it was sent.
        assert_eq!(rush.get_hash(), sent.get_hash());
        assert_eq!(from_client(sent), rush);

        let gone = contents(id_of("old:gone"));
        assert_eq!(
            PotionContentsImpl::read_data(&gone.write_data()),
            Some(gone.clone())
        );
        assert!(effects_of(FIRST_ID + 1).is_empty() && usable_id_of("old:gone").is_none());
        assert_eq!(client_form(&gone).unwrap().potion_id, None);
        assert_eq!(
            client_form(&contents(Some(FIRST_ID + 9))).unwrap(),
            contents(None)
        );
        // Vanilla contents are left alone.
        let healing = contents(id_of("healing"));
        assert!(client_form(&healing).is_none() && from_client(healing.clone()) == healing);
        assert_eq!(
            name_of(healing.potion_id.unwrap()).unwrap(),
            "minecraft:healing"
        );
    }
}
