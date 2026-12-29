//! Tells mods about effects that come and go, and runs the code of their own effects.
use crate::entity::living::{INFINITE_DURATION, LivingEntity};
use crate::mods::hooks::{Call, EffectHook};
use crate::mods::{Answer, EFFECT_ADDING, EFFECT_ENDING};
use pumpkin_data::mod_effects;
use pumpkin_data::potion::Effect;

/// Why an effect ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectEnd {
    /// Something takes it away, such as milk or a command. Mods can refuse this.
    Removed,
    RanOut,
    Died,
}

fn data(living: &LivingEntity, effect: &Effect) -> Call {
    Call::data_only()
        .with(&**living.entity.world.load())
        .with(&living.entity.entity_uuid)
        .with(&effect.effect_type.minecraft_name.to_owned())
        .with(&effect.duration)
        .with(&effect.amplifier)
}

/// Whether the mods let an entity get an effect.
#[must_use]
pub(crate) fn may_start(living: &LivingEntity, effect: &Effect) -> bool {
    ask(living, EFFECT_ADDING, || data(living, effect))
}

/// Whether the mods let an effect end.
#[must_use]
pub(crate) fn may_end(living: &LivingEntity, effect: &Effect, why: EffectEnd) -> bool {
    let answer = ask(living, EFFECT_ENDING, || {
        data(living, effect).with(&(why as u8))
    });
    answer || why != EffectEnd::Removed
}

fn ask(living: &LivingEntity, event: &str, data: impl FnOnce() -> Call) -> bool {
    let server = living.entity.world.load().server.upgrade();
    let Some(mods) = server.as_ref().and_then(|server| server.mods.as_ref()) else {
        return true;
    };
    if !mods.listens(event) {
        return true;
    }
    let data = data().data().to_vec();
    // Nothing in it can be changed.
    let (answer, _) = mods.ask(event, data.clone(), &|changed| changed == data);
    answer != Answer::No
}

/// Runs the code of the mod that the effect belongs to. The reply means nothing.
pub(crate) fn run(living: &LivingEntity, effect: &Effect, hook: EffectHook, more: u8) {
    let name = effect.effect_type.minecraft_name;
    let hooks = mod_effects::rules(effect.effect_type).map_or(0, |rules| rules.hooks);
    if hooks & hook.bit() != 0 {
        let world = living.entity.world.load_full();
        let call = Call::new(hook.name())
            .with(&*world)
            .with(&living.entity.entity_uuid)
            .with(&effect.duration)
            .with(&effect.amplifier)
            .with(&more);
        let _ = call.run(&world, name);
    }
}

/// Runs the code of the mod for a tick, if this is one that the effect waits for.
pub(crate) fn tick(living: &LivingEntity, effect: &Effect, age: i32) {
    let duration = if effect.duration == INFINITE_DURATION {
        age
    } else {
        effect.duration
    };
    if let Some(rules) = mod_effects::rules(effect.effect_type)
        && duration % rules.every.max(1) == 0
    {
        run(living, effect, EffectHook::Tick, 0);
    }
}

#[cfg(test)]
mod tests {
    use crate::entity::ai::test_support::server_with_mods;
    use crate::entity::r#type::from_type;
    use crate::mods::hooks::EffectHook;
    use crate::mods::hooks::tests::HookMods;
    use pumpkin_data::attributes::Attributes;
    use pumpkin_data::data_component_impl::Operation;
    use pumpkin_data::effect::{MobEffectCategory, StatusEffect};
    use pumpkin_data::entity::EntityType;
    use pumpkin_data::mod_effects::{Declaration, Rules, publish};
    use pumpkin_data::potion::Effect;
    use pumpkin_util::math::vector3::Vector3;
    use std::sync::{Arc, Mutex};
    use uuid::Uuid;

    #[tokio::test]
    async fn the_code_of_an_effect_runs_at_the_right_times() {
        publish(vec![Declaration {
            name: "kit:rot".into(),
            category: MobEffectCategory::Harmful,
            color: 1,
            modifiers: vec![(&Attributes::MAX_HEALTH, -2.0, Operation::AddValue)],
            sound: None,
            rules: Rules {
                hooks: EffectHook::Start.bit() | EffectHook::Tick.bit() | EffectHook::End.bit(),
                every: 10,
                immune: vec!["minecraft:cow".into()],
            },
        }])
        .unwrap();
        let folder = tempfile::tempdir().unwrap();
        let heard = Arc::new(Mutex::new(Vec::new()));
        let code = {
            let heard = heard.clone();
            move |name: &str, data: &[u8]| {
                assert_eq!(name, "kit:rot");
                let hook = String::from_utf8_lossy(&data[4..4 + usize::from(data[3])]);
                let last = data.last().copied().unwrap_or_default();
                heard.lock().unwrap().push((hook.into_owned(), last));
                Vec::new()
            }
        };
        let server = server_with_mods(&folder, Arc::new(HookMods(Box::new(code))))
            .await
            .unwrap();
        let world = server.get_world_from_dimension(&pumpkin_data::dimension::Dimension::OVERWORLD);
        let mob = |kind| from_type(kind, Vector3::new(0.5, 64.0, 0.5), &world, Uuid::new_v4());
        let rot = StatusEffect::from_minecraft_name("kit:rot").unwrap();

        let cow = mob(&EntityType::COW);
        let cow = cow.get_living_entity().unwrap();
        assert!(!cow.add_effect(Effect::new(rot, 20, 0)));

        let pig = mob(&EntityType::PIG);
        let pig = pig.get_living_entity().unwrap();
        assert!(pig.add_effect(Effect::new(rot, 20, 0)));
        assert_eq!(pig.get_max_health(), 8.0);
        for _ in 0..21 {
            pig.tick_effects();
        }
        assert_eq!(pig.get_max_health(), 10.0);
        let expected = [
            ("effect_start", 0),
            ("effect_tick", 0),
            ("effect_tick", 0),
            ("effect_end", 1),
        ];
        let expected = expected.map(|(hook, last)| (hook.to_owned(), last));
        assert_eq!(*heard.lock().unwrap(), expected);
        assert!(pig.add_effect(Effect::new(rot, 20, 0)));
        assert!(pig.remove_effect(rot));
        assert_eq!(
            heard.lock().unwrap().last().unwrap(),
            &("effect_end".into(), 0)
        );
        server.shutdown().await;
    }
}
