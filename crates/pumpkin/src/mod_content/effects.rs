//! The status effects of mods.
use pumpkin_core::mods::hooks::EffectHook;
use pumpkin_data::data_component_impl::Operation;
use pumpkin_data::effect::MobEffectCategory;
use pumpkin_data::mod_effects::{self, Declaration, Rules};
use pumpkin_data::sound::Sound;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EffectForm {
    category: Category,
    /// Red, green and blue in one number.
    color: u32,
    #[serde(default)]
    modifiers: Vec<ModifierForm>,
    /// Played when something gets the effect.
    sound: Option<String>,
    /// `effect_start`, `effect_tick` and `effect_end`.
    #[serde(default)]
    hooks: Vec<String>,
    #[serde(default = "every_tick")]
    every: u16,
    /// Mobs that never get it. Tags start with a `#`.
    #[serde(default)]
    immune: Vec<String>,
}

const fn every_tick() -> u16 {
    1
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Category {
    Beneficial,
    Harmful,
    Neutral,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ModifierForm {
    attribute: String,
    amount: f64,
    operation: String,
}

pub fn publish(effects: &[(&str, &[u8])]) -> Result<(), String> {
    if effects.is_empty() {
        return Ok(());
    }
    let all = effects.iter().map(|(name, json)| {
        let form = serde_json::from_slice(json).map_err(|error| error.to_string());
        let effect = form.and_then(|form| declaration(name, form));
        effect.map_err(|error| format!("the effect {name}: {error}"))
    });
    mod_effects::publish(all.collect::<Result<_, _>>()?)
        .map_err(|refusal| format!("the effects of mods were refused: {refusal:?}"))
}

fn declaration(name: &str, form: EffectForm) -> Result<Declaration, String> {
    let modifiers = form.modifiers.iter().map(|modifier| {
        let name = &modifier.attribute;
        let attribute = pumpkin_data::mod_attributes::by_name(name)
            .ok_or_else(|| format!("there is no attribute {name}"))?;
        let operation = Operation::from_name(&modifier.operation)
            .ok_or_else(|| format!("there is no operation {}", modifier.operation))?;
        Ok::<_, String>((attribute, modifier.amount, operation))
    });
    let sound = form.sound.map(|name| {
        let sound = Sound::from_name(name.strip_prefix("minecraft:").unwrap_or(&name));
        sound.ok_or_else(|| format!("there is no sound {name}"))
    });
    let bit = |name: &str| EffectHook::from_name(name).map(EffectHook::bit);
    Ok(Declaration {
        name: name.to_owned(),
        category: match form.category {
            Category::Beneficial => MobEffectCategory::Beneficial,
            Category::Harmful => MobEffectCategory::Harmful,
            Category::Neutral => MobEffectCategory::Neutral,
        },
        color: (form.color & 0xFF_FF_FF).cast_signed(),
        modifiers: modifiers.collect::<Result<_, _>>()?,
        sound: sound.transpose()?,
        rules: Rules {
            hooks: super::blocks::hooks(&form.hooks, bit)?,
            every: form.every.into(),
            immune: form.immune,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::publish;
    use pumpkin_data::effect::StatusEffect;
    use pumpkin_data::mod_effects;

    #[test]
    fn an_effect_is_read_from_its_description() {
        let refused = |json: &str| publish(&[("kit:rot", json.as_bytes())]).unwrap_err();
        let hook = r#"{"category": "harmful", "color": 1, "hooks": ["use"]}"#;
        assert!(refused(hook).contains("use"));
        let attribute = r#"{"category": "harmful", "color": 1, "modifiers": [
            {"attribute": "kit:none", "amount": 1, "operation": "add_value"}]}"#;
        assert!(refused(attribute).contains("kit:none"));

        let rot = r##"{
            "category": "harmful", "color": 4227072, "sound": "minecraft:entity.pig.hurt",
            "modifiers": [{"attribute": "minecraft:armor", "amount": -2, "operation": "add_value"}],
            "hooks": ["effect_tick"], "every": 20, "immune": ["#minecraft:undead"]
        }"##;
        publish(&[("kit:rot", rot.as_bytes())]).unwrap();
        let rot = StatusEffect::from_minecraft_name("kit:rot").unwrap();
        assert_eq!((rot.color, rot.attribute_modifiers.len()), (4_227_072, 1));
        assert!(rot.apply_sound.is_some());
        assert_eq!(mod_effects::rules(rot).unwrap().every, 20);
    }
}
