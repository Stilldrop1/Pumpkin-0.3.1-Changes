//! The sounds of the blocks of mods.
use pumpkin_data::Block;
use pumpkin_data::block_state::SoundType;
use pumpkin_data::sound::Sound;
use serde::Deserialize;

/// What is not said is as in `like`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SoundForm {
    /// A block that has these sounds.
    like: String,
    volume: Option<f32>,
    pitch: Option<f32>,
    /// Names of sounds such as `block.wood.break`.
    #[serde(rename = "break")]
    breaks: Option<String>,
    step: Option<String>,
    place: Option<String>,
    hit: Option<String>,
    fall: Option<String>,
}

pub(super) fn sounds(form: &SoundForm) -> Result<SoundType, String> {
    let like = Block::from_name(&form.like);
    let like = like.ok_or_else(|| format!("there is no block {}", form.like))?;
    let like = like.default_state.get_sound_type();
    let find = |name: &Option<String>, usual| {
        let Some(name) = name else {
            return Ok(usual);
        };
        let sound = Sound::from_name(name.strip_prefix("minecraft:").unwrap_or(name));
        let sound = sound.ok_or_else(|| format!("there is no sound {name}"));
        sound.map(Some)
    };
    let number = |given: Option<f32>, usual| {
        let number = given.unwrap_or(usual);
        let good = (0.0..=16.0).contains(&number);
        good.then_some(number)
            .ok_or_else(|| "the volume or pitch of its sounds is too high or low".to_owned())
    };
    Ok(SoundType {
        name: like.name,
        volume: number(form.volume, like.volume)?,
        pitch: number(form.pitch, like.pitch)?,
        break_sound: find(&form.breaks, like.break_sound)?,
        step_sound: find(&form.step, like.step_sound)?,
        place_sound: find(&form.place, like.place_sound)?,
        hit_sound: find(&form.hit, like.hit_sound)?,
        fall_sound: find(&form.fall, like.fall_sound)?,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn sounds_start_from_those_of_a_block() {
        let read = |text: &str| super::sounds(&serde_json::from_str(text).unwrap());
        let own = read(r#"{"like": "stone", "volume": 0.5, "step": "block.wool.step"}"#).unwrap();
        assert_eq!(own.step_sound, Some(super::Sound::BlockWoolStep));
        assert_eq!(own.break_sound, Some(super::Sound::BlockStoneBreak));
        assert!((own.volume - 0.5).abs() < 1e-6);
        for bad in [
            r#"{"like": "no"}"#,
            r#"{"like": "stone", "hit": "no"}"#,
            r#"{"like": "stone", "pitch": -1}"#,
        ] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }
}
