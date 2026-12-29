//! Reads enchantments of data packs and mods, which use vanilla's file format.
use std::collections::HashMap;

use pumpkin_data::attributes::Attributes;
use pumpkin_data::damage::DamageType;
use pumpkin_data::data_component_impl::Operation;
use pumpkin_data::effect::StatusEffect;
use pumpkin_data::enchantment::{
    AttributeModifierSlot, ChargingSounds, ConditionalEffect, Cost, Enchantment,
    EnchantmentAttributeEffect, EnchantmentEffects, EnchantmentEntityEffect, EnchantmentTarget,
    EnchantmentValueEffect, LevelBasedValue, PositionSource, PositionSourceType,
    ReplaceDiskPredicate, TargetedConditionalEffect, VelocitySource,
};
use pumpkin_data::entity::EntityType;
use pumpkin_data::game_event::GameEvent;
use pumpkin_data::particle::Particle;
use pumpkin_data::sound::Sound;
use pumpkin_data::tag::{RegistryKey, Tag, get_latest_map};
use pumpkin_data::{Block, BlockState};
use pumpkin_util::loot_table::{LootCondition, parser::parse_condition};
use pumpkin_util::math::float_provider::FloatProvider;
use pumpkin_util::math::vector3::Vector3;
use serde::Deserialize;
use serde_json::Value;

use super::tag_loader::{self, DynamicTagEntry};

type Read<T> = Result<T, String>;

/// Enchantments live as long as the server, like the built-in ones.
fn keep<T>(value: T) -> &'static T {
    Box::leak(Box::new(value))
}

fn keep_all<T>(values: impl IntoIterator<Item = Read<T>>) -> Read<&'static [T]> {
    let values: Vec<T> = values.into_iter().collect::<Result<_, _>>()?;
    Ok(Box::leak(values.into_boxed_slice()))
}

fn keep_text(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

fn plain(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

fn known<T>(kind: &str, name: &str, found: Option<T>) -> Read<T> {
    found.ok_or_else(|| format!("there is no {kind} {name}"))
}

/// A name, a tag with `#`, or a list of names.
#[derive(Deserialize)]
#[serde(untagged)]
enum Names {
    One(String),
    Many(Vec<String>),
}

impl Names {
    fn list(&self) -> &[String] {
        match self {
            Self::One(name) => std::slice::from_ref(name),
            Self::Many(names) => names,
        }
    }
}

#[derive(Deserialize)]
struct CostForm {
    base: i32,
    per_level_above_first: i32,
}

#[derive(Deserialize)]
struct EnchantmentForm {
    description: Value,
    supported_items: Names,
    primary_items: Option<Names>,
    exclusive_set: Option<Names>,
    weight: i32,
    max_level: i32,
    min_cost: CostForm,
    max_cost: CostForm,
    anvil_cost: u32,
    slots: Vec<String>,
    #[serde(default)]
    effects: serde_json::Map<String, Value>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum LevelForm {
    Constant(f32),
    Kind(LevelKind),
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum LevelKind {
    Linear {
        base: f32,
        per_level_above_first: f32,
    },
    Clamped {
        value: Box<LevelForm>,
        min: f32,
        max: f32,
    },
    Fraction {
        numerator: Box<LevelForm>,
        denominator: Box<LevelForm>,
    },
    LevelsSquared {
        added: f32,
    },
    Lookup {
        values: Vec<f32>,
        fallback: Box<LevelForm>,
    },
}

impl LevelForm {
    fn read(self) -> LevelBasedValue {
        let kind = match self {
            Self::Constant(value) => return LevelBasedValue::Constant(value),
            Self::Kind(kind) => kind,
        };
        match kind {
            LevelKind::Linear {
                base,
                per_level_above_first,
            } => LevelBasedValue::Linear {
                base,
                per_level_above_first,
            },
            LevelKind::Clamped { value, min, max } => LevelBasedValue::Clamped {
                value: keep(value.read()),
                min,
                max,
            },
            LevelKind::Fraction {
                numerator,
                denominator,
            } => LevelBasedValue::Fraction {
                numerator: keep(numerator.read()),
                denominator: keep(denominator.read()),
            },
            LevelKind::LevelsSquared { added } => LevelBasedValue::LevelsSquared { added },
            LevelKind::Lookup { values, fallback } => LevelBasedValue::Lookup {
                values: Box::leak(values.into_boxed_slice()),
                fallback: keep(fallback.read()),
            },
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ValueForm {
    Add { value: LevelForm },
    Multiply { factor: LevelForm },
    Set { value: LevelForm },
    RemoveBinomial { chance: LevelForm },
    AllOf { effects: Vec<Self> },
}

impl ValueForm {
    fn read(self) -> Read<EnchantmentValueEffect> {
        Ok(match self {
            Self::Add { value } => EnchantmentValueEffect::Add(value.read()),
            Self::Multiply { factor } => EnchantmentValueEffect::Multiply(factor.read()),
            Self::Set { value } => EnchantmentValueEffect::Set(value.read()),
            Self::RemoveBinomial { chance } => {
                EnchantmentValueEffect::RemoveBinomial(chance.read())
            }
            Self::AllOf { effects } => {
                EnchantmentValueEffect::AllOf(keep_all(effects.into_iter().map(Self::read))?)
            }
        })
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ParticleForm {
    Name(String),
    Object {
        #[serde(rename = "type")]
        name: String,
    },
}

impl ParticleForm {
    fn read(&self) -> Read<Particle> {
        let (Self::Name(name) | Self::Object { name }) = self;
        known("particle", name, Particle::from_name(plain(name)))
    }
}

const fn one() -> f32 {
    1.0
}

#[derive(Deserialize)]
struct PositionForm {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    offset: f32,
    #[serde(default = "one")]
    scale: f32,
}

impl PositionForm {
    fn read(&self) -> Read<PositionSource> {
        let kind = match self.kind.as_str() {
            "entity_position" => PositionSourceType::EntityPosition,
            "in_bounding_box" => PositionSourceType::InBoundingBox,
            other => return Err(format!("there is no particle position {other}")),
        };
        Ok(PositionSource::new(kind, self.offset, self.scale))
    }
}

#[derive(Deserialize)]
struct VelocityForm {
    #[serde(default)]
    movement_scale: f32,
    base: Option<Value>,
}

impl VelocityForm {
    fn read(self) -> Read<VelocitySource> {
        Ok(VelocitySource::new(
            self.movement_scale,
            float_or(self.base, 0.0)?,
        ))
    }
}

fn float_or(value: Option<Value>, default: f32) -> Read<FloatProvider> {
    let Some(mut value) = value else {
        return Ok(FloatProvider::Constant(default));
    };
    if let Some(Value::String(kind)) = value.get_mut("type") {
        *kind = format!("minecraft:{}", plain(kind));
    }
    serde_json::from_value(value).map_err(|error| error.to_string())
}

fn event(name: Option<&String>) -> Read<Option<GameEvent>> {
    name.map(|name| known("game event", name, GameEvent::from_name(plain(name))))
        .transpose()
}

fn damage(name: &str) -> Read<&'static DamageType> {
    known("damage type", name, DamageType::from_name(plain(name))).map(keep)
}

fn attribute(name: &str) -> Read<&'static Attributes> {
    known(
        "attribute",
        name,
        pumpkin_data::mod_attributes::by_name(name),
    )
}

#[derive(Deserialize)]
#[serde(untagged)]
enum StateForm {
    Name(String),
    State {
        #[serde(alias = "Name")]
        id: String,
        #[serde(default, alias = "Properties")]
        properties: HashMap<String, String>,
    },
    Provider {
        state: Box<Self>,
    },
}

impl StateForm {
    fn read(self) -> Read<&'static BlockState> {
        let (id, properties) = match self {
            Self::Name(id) => (id, HashMap::new()),
            Self::State { id, properties } => (id, properties),
            Self::Provider { state } => return state.read(),
        };
        let block = known("block", &id, Block::from_name(&id))?;
        let mut state: Vec<_> = block.property_values(block.default_state.id).collect();
        for (key, value) in &properties {
            let property = block.parse_property(key, value);
            let property =
                property.map_err(|_| format!("the block {id} has no property {key}={value}"))?;
            for slot in &mut state {
                if slot.key_str() == property.key_str() {
                    *slot = property;
                }
            }
        }
        known(
            "state of the block",
            &id,
            block.state_from_properties(&state),
        )
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum PredicateForm {
    MatchingBlockTag {
        #[serde(default)]
        offset: [i32; 3],
        tag: String,
    },
    MatchingBlocks {
        #[serde(default)]
        offset: [i32; 3],
        blocks: Names,
    },
    MatchingFluids {
        #[serde(default)]
        offset: [i32; 3],
        fluids: Names,
        #[serde(default)]
        state: HashMap<String, String>,
    },
    Unobstructed,
    AllOf {
        predicates: Vec<Self>,
    },
}

const fn vector([x, y, z]: [i32; 3]) -> Vector3<i32> {
    Vector3::new(x, y, z)
}

fn strings(names: Vec<String>) -> &'static [&'static str] {
    let names: Vec<_> = names.into_iter().map(keep_text).collect();
    Box::leak(names.into_boxed_slice())
}

#[derive(Deserialize)]
struct BlockForm {
    #[serde(default)]
    offset: [i32; 3],
    predicate: Option<PredicateForm>,
    block_state: StateForm,
    trigger_game_event: Option<String>,
}

#[derive(Deserialize)]
struct PropertiesForm {
    properties: HashMap<String, String>,
    #[serde(default)]
    offset: [i32; 3],
    trigger_game_event: Option<String>,
}

impl PropertiesForm {
    fn read(self) -> Read<EnchantmentEntityEffect> {
        let [offset_x, offset_y, offset_z] = self.offset;
        let properties = self.properties.into_iter();
        let properties = properties.map(|(key, value)| (keep_text(key), keep_text(value)));
        let properties: Vec<(&str, &str)> = properties.collect();
        Ok(EnchantmentEntityEffect::SetBlockProperties {
            properties: Box::leak(properties.into_boxed_slice()),
            offset_x,
            offset_y,
            offset_z,
            trigger_game_event: event(self.trigger_game_event.as_ref())?,
        })
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum EffectForm {
    AllOf {
        effects: Vec<Self>,
    },
    ApplyExhaustion {
        amount: LevelForm,
    },
    ApplyImpulse {
        direction: [f64; 3],
        coordinate_scale: [f64; 3],
        magnitude: LevelForm,
    },
    ApplyMobEffect {
        to_apply: Names,
        min_duration: LevelForm,
        max_duration: LevelForm,
        min_amplifier: LevelForm,
        max_amplifier: LevelForm,
    },
    Attribute {
        id: String,
        attribute: String,
        amount: LevelForm,
        operation: String,
    },
    ChangeItemDamage {
        amount: LevelForm,
    },
    DamageEntity {
        min_damage: LevelForm,
        max_damage: LevelForm,
        damage_type: String,
    },
    Explode(Box<ExplodeForm>),
    Ignite {
        duration: LevelForm,
    },
    PlaySound {
        sound: Names,
        volume: Option<Value>,
        pitch: Option<Value>,
    },
    ReplaceDisk {
        radius: LevelForm,
        height: LevelForm,
        #[serde(default)]
        offset: [i32; 3],
        predicate: Option<PredicateForm>,
        block_state: StateForm,
        trigger_game_event: Option<String>,
    },
    ReplaceBlock(BlockForm),
    RunFunction {
        function: String,
    },
    SetBlockProperties(PropertiesForm),
    SpawnParticles(Box<ParticlesForm>),
    SummonEntity {
        entity: Names,
        #[serde(default)]
        join_team: bool,
    },
}

#[derive(Deserialize)]
struct ExplodeForm {
    #[serde(default)]
    attribute_to_user: bool,
    damage_type: Option<String>,
    knockback_multiplier: Option<LevelForm>,
    immune_blocks: Option<String>,
    #[serde(default)]
    offset: [f64; 3],
    radius: LevelForm,
    #[serde(default)]
    create_fire: bool,
    block_interaction: String,
    small_particle: ParticleForm,
    large_particle: ParticleForm,
    sound: String,
}

#[derive(Deserialize)]
struct ParticlesForm {
    particle: ParticleForm,
    horizontal_position: PositionForm,
    vertical_position: PositionForm,
    horizontal_velocity: VelocityForm,
    vertical_velocity: VelocityForm,
    speed: Option<Value>,
}

impl ExplodeForm {
    fn read(self) -> Read<EnchantmentEntityEffect> {
        let interaction = match self.block_interaction.as_str() {
            "none" => "none",
            "block" => "block",
            "mob" => "mob",
            "tnt" => "tnt",
            "trigger" => "trigger",
            other => return Err(format!("there is no block interaction {other}")),
        };
        let [offset_x, offset_y, offset_z] = self.offset;
        let sound = Sound::from_name(plain(&self.sound));
        Ok(EnchantmentEntityEffect::Explode {
            attribute_to_user: self.attribute_to_user,
            damage_type: self.damage_type.as_deref().map(damage).transpose()?,
            knockback_multiplier: self.knockback_multiplier.map(LevelForm::read),
            immune_blocks: self.immune_blocks.map(keep_text),
            offset_x,
            offset_y,
            offset_z,
            radius: self.radius.read(),
            create_fire: self.create_fire,
            block_interaction: interaction,
            small_particle: Some(self.small_particle.read()?),
            large_particle: Some(self.large_particle.read()?),
            sound: Some(known("sound", &self.sound, sound)?),
        })
    }
}

impl ParticlesForm {
    fn read(self) -> Read<EnchantmentEntityEffect> {
        Ok(EnchantmentEntityEffect::SpawnParticles {
            particle: self.particle.read()?,
            horizontal_position: self.horizontal_position.read()?,
            vertical_position: self.vertical_position.read()?,
            horizontal_velocity: self.horizontal_velocity.read()?,
            vertical_velocity: self.vertical_velocity.read()?,
            speed: float_or(self.speed, 0.0)?,
        })
    }
}

fn target(name: &str) -> Read<EnchantmentTarget> {
    Ok(match name {
        "attacker" => EnchantmentTarget::Attacker,
        "damaging_entity" => EnchantmentTarget::DamagingEntity,
        "victim" => EnchantmentTarget::Victim,
        other => return Err(format!("there is no target {other}")),
    })
}

fn requirements(value: Option<&Value>) -> Read<Option<LootCondition>> {
    value
        .map(|value| {
            let condition = parse_condition(value);
            let condition = condition.ok_or_else(|| format!("unknown requirements {value}"))?;
            Ok(LootCondition::Loaded(keep(condition)))
        })
        .transpose()
}

#[derive(Deserialize)]
struct ConditionalForm<T> {
    effect: T,
    requirements: Option<Value>,
}

#[derive(Deserialize)]
struct TargetedForm<T> {
    enchanted: String,
    /// Not there for effects on numbers.
    affected: Option<String>,
    effect: T,
    requirements: Option<Value>,
}

#[derive(Deserialize)]
struct AttributeForm {
    id: String,
    attribute: String,
    amount: LevelForm,
    operation: String,
}

fn form<T: serde::de::DeserializeOwned>(value: Value) -> Read<T> {
    serde_json::from_value(value).map_err(|error| error.to_string())
}

/// Every `type` may have the namespace of vanilla or none. Requirements have their own reader.
fn without_namespaces(value: &mut Value) {
    match value {
        Value::Array(values) => values.iter_mut().for_each(without_namespaces),
        Value::Object(fields) => {
            for (key, value) in fields {
                match value {
                    Value::String(name) if key == "type" => *name = plain(name).to_owned(),
                    _ if key == "requirements" => {}
                    _ => without_namespaces(value),
                }
            }
        }
        _ => {}
    }
}

/// Reads the enchantments of one load of the data packs.
pub(super) struct Reader<'a> {
    pub tags: &'a HashMap<String, HashMap<String, DynamicTagEntry>>,
    /// The number of every enchantment, also of those that are not read yet.
    pub numbers: &'a HashMap<String, u16>,
}

impl Reader<'_> {
    pub fn read(&self, name: &str, mut json: Value) -> Read<Enchantment> {
        without_namespaces(&mut json);
        let own: EnchantmentForm = form(json)?;
        let number = self.numbers.get(name).copied();
        let id = number.and_then(|number| u8::try_from(number).ok());
        let id = id.ok_or("there are too many enchantments")?;
        if !(1..=255).contains(&own.max_level) || !(1..=1024).contains(&own.weight) {
            return Err("max_level goes from 1 to 255 and weight from 1 to 1024".into());
        }
        let description = match &own.description {
            Value::String(text) => text,
            text => match text.get("translate").or_else(|| text.get("text")) {
                Some(Value::String(text)) => text,
                _ => return Err("the description has no text".into()),
            },
        };
        let slots = own.slots.iter().map(|name| slot(name));
        let items = |names: &Names| self.tag(RegistryKey::Item, names);
        let name = keep_text(name.to_owned());
        let cost = |cost: &CostForm| Cost {
            base: cost.base,
            per_level_above_first: cost.per_level_above_first,
        };
        Ok(Enchantment {
            id,
            name,
            registry_key: name,
            description: keep_text(description.clone()),
            anvil_cost: own.anvil_cost,
            supported_items: items(&own.supported_items),
            primary_items: own.primary_items.as_ref().map(items),
            exclusive_set: own
                .exclusive_set
                .map(|names| self.tag(RegistryKey::Enchantment, &names)),
            max_level: own.max_level,
            slots: keep_all(slots)?,
            weight: own.weight,
            min_cost: cost(&own.min_cost),
            max_cost: cost(&own.max_cost),
            effects: self.effects(own.effects)?,
        })
    }

    /// All names, with those of tags instead of the tags.
    fn names(&self, registry: RegistryKey, names: &Names) -> Vec<String> {
        let mut found = Vec::new();
        for name in names.list() {
            if let Some(tag) = name.strip_prefix('#') {
                let pack = self.tags.get(registry.identifier_string());
                found.extend(tag_loader::values(pack, registry, tag));
            } else {
                found.push(plain(name).to_owned());
            }
        }
        found
    }

    fn tag(&self, registry: RegistryKey, names: &Names) -> &'static Tag {
        let number = match names {
            Names::One(name) => name
                .strip_prefix('#')
                .and_then(|name| get_latest_map(registry).get(name))
                .map_or(u16::MAX, |tag| tag.2),
            Names::Many(_) => u16::MAX,
        };
        let mut values = self.names(registry, names);
        let mut ids = Vec::new();
        values.retain(|name| {
            let id = tag_loader::entry_id(registry, name).or_else(|| {
                (registry == RegistryKey::Enchantment)
                    .then(|| self.numbers.get(name).copied())
                    .flatten()
            });
            ids.extend(id);
            id.is_some()
        });
        keep((strings(values), Box::leak(ids.into_boxed_slice()), number))
    }

    fn found<T: ?Sized>(
        &self,
        registry: RegistryKey,
        names: &Names,
        find: impl Fn(&str) -> Option<&'static T>,
    ) -> Read<&'static [&'static T]> {
        let kind = registry.identifier_string();
        let names = self.names(registry, names);
        keep_all(names.iter().map(|name| known(kind, name, find(name))))
    }

    fn predicate(&self, form: PredicateForm) -> Read<ReplaceDiskPredicate> {
        Ok(match form {
            PredicateForm::MatchingBlockTag { offset, tag } => {
                let tag = Names::One(format!("#{}", tag.trim_start_matches('#')));
                ReplaceDiskPredicate::MatchingBlockTag {
                    offset: vector(offset),
                    tag: self.tag(RegistryKey::Block, &tag),
                }
            }
            PredicateForm::MatchingBlocks { offset, blocks } => {
                let blocks = self.names(RegistryKey::Block, &blocks);
                ReplaceDiskPredicate::MatchingBlocks {
                    offset: vector(offset),
                    blocks: strings(blocks.into_iter().map(full).collect()),
                }
            }
            PredicateForm::MatchingFluids {
                offset,
                fluids,
                state,
            } => {
                let fluids = self.names(RegistryKey::Fluid, &fluids);
                ReplaceDiskPredicate::MatchingFluids {
                    offset: vector(offset),
                    fluids: strings(fluids.into_iter().map(full).collect()),
                    source_only: state.get("source").is_some_and(|source| source == "true"),
                }
            }
            PredicateForm::Unobstructed => ReplaceDiskPredicate::Unobstructed,
            PredicateForm::AllOf { predicates } => {
                let predicates = predicates.into_iter().map(|form| self.predicate(form));
                ReplaceDiskPredicate::AllOf(keep_all(predicates)?)
            }
        })
    }

    fn mob_effects(names: &Names) -> Read<&'static [&'static StatusEffect]> {
        keep_all(names.list().iter().map(|name| {
            let effect = StatusEffect::from_minecraft_name(&full(name.clone()));
            known("effect", name, effect)
        }))
    }

    fn replace_block(&self, form: BlockForm) -> Read<EnchantmentEntityEffect> {
        let [offset_x, offset_y, offset_z] = form.offset;
        let predicate = form.predicate.map(|form| self.predicate(form));
        Ok(EnchantmentEntityEffect::ReplaceBlock {
            offset_x,
            offset_y,
            offset_z,
            predicate: predicate.transpose()?,
            block_state: form.block_state.read()?,
            trigger_game_event: event(form.trigger_game_event.as_ref())?,
        })
    }

    fn effect(&self, form: EffectForm) -> Read<EnchantmentEntityEffect> {
        Ok(match form {
            EffectForm::AllOf { effects } => {
                let effects = effects.into_iter().map(|form| self.effect(form));
                EnchantmentEntityEffect::AllOf(keep_all(effects)?)
            }
            EffectForm::ApplyExhaustion { amount } => EnchantmentEntityEffect::ApplyExhaustion {
                amount: amount.read(),
            },
            EffectForm::ApplyImpulse {
                direction: [x, y, z],
                coordinate_scale: [scale_x, scale_y, scale_z],
                magnitude,
            } => EnchantmentEntityEffect::ApplyImpulse {
                direction: Vector3::new(x, y, z),
                coordinate_scale: Vector3::new(scale_x, scale_y, scale_z),
                magnitude: magnitude.read(),
            },
            EffectForm::ApplyMobEffect {
                to_apply,
                min_duration,
                max_duration,
                min_amplifier,
                max_amplifier,
            } => EnchantmentEntityEffect::ApplyMobEffect {
                to_apply: Self::mob_effects(&to_apply)?,
                min_duration: min_duration.read(),
                max_duration: max_duration.read(),
                min_amplifier: min_amplifier.read(),
                max_amplifier: max_amplifier.read(),
            },
            EffectForm::Attribute {
                id,
                attribute: name,
                amount,
                operation,
            } => EnchantmentEntityEffect::Attribute {
                id: keep_text(id),
                attribute: attribute(&name)?,
                amount: amount.read(),
                operation: known("operation", &operation, Operation::from_name(&operation))?,
            },
            EffectForm::ChangeItemDamage { amount } => EnchantmentEntityEffect::ChangeItemDamage {
                amount: amount.read(),
            },
            EffectForm::DamageEntity {
                min_damage,
                max_damage,
                damage_type,
            } => EnchantmentEntityEffect::DamageEntity {
                min_damage: min_damage.read(),
                max_damage: max_damage.read(),
                damage_type: Some(damage(&damage_type)?),
            },
            EffectForm::Explode(form) => form.read()?,
            EffectForm::Ignite { duration } => EnchantmentEntityEffect::Ignite {
                duration: duration.read(),
            },
            EffectForm::PlaySound {
                sound,
                volume,
                pitch,
            } => EnchantmentEntityEffect::PlaySound {
                sounds: strings(sound.list().to_vec()),
                volume: float_or(volume, 1.0)?,
                pitch: float_or(pitch, 1.0)?,
            },
            EffectForm::ReplaceDisk {
                radius,
                height,
                offset: [offset_x, offset_y, offset_z],
                predicate,
                block_state,
                trigger_game_event,
            } => EnchantmentEntityEffect::ReplaceDisk {
                radius: radius.read(),
                height: height.read(),
                offset_x,
                offset_y,
                offset_z,
                predicate: predicate.map(|form| self.predicate(form)).transpose()?,
                block_state: block_state.read()?,
                trigger_game_event: event(trigger_game_event.as_ref())?,
            },
            EffectForm::ReplaceBlock(form) => self.replace_block(form)?,
            EffectForm::SetBlockProperties(form) => form.read()?,
            EffectForm::RunFunction { function } => EnchantmentEntityEffect::RunFunction {
                function: keep_text(function),
            },
            EffectForm::SpawnParticles(form) => form.read()?,
            EffectForm::SummonEntity { entity, join_team } => {
                EnchantmentEntityEffect::SummonEntity {
                    entity_types: self.found(
                        RegistryKey::EntityType,
                        &entity,
                        EntityType::from_name,
                    )?,
                    join_team,
                }
            }
        })
    }

    fn acts(&self, value: Value) -> Read<&'static [ConditionalEffect<EnchantmentEntityEffect>]> {
        let forms: Vec<ConditionalForm<EffectForm>> = form(value)?;
        keep_all(forms.into_iter().map(|form| {
            Ok(ConditionalEffect {
                effect: self.effect(form.effect)?,
                requirements: requirements(form.requirements.as_ref())?,
            })
        }))
    }

    fn effects(&self, forms: serde_json::Map<String, Value>) -> Read<EnchantmentEffects> {
        let mut own = NO_EFFECTS.clone();
        for (name, value) in forms {
            let read = match plain(&name) {
                "projectile_spawned" => self.acts(value).map(|acts| own.projectile_spawned = acts),
                "post_attack" => self.after_hits(value).map(|acts| own.post_attack = acts),
                "post_piercing_attack" => {
                    self.acts(value).map(|acts| own.post_piercing_attack = acts)
                }
                "hit_block" => self.acts(value).map(|acts| own.hit_block = acts),
                "location_changed" => self.acts(value).map(|acts| own.location_changed = acts),
                "tick" => self.acts(value).map(|acts| own.tick = acts),
                "equipment_drops" => drops(value).map(|drops| own.equipment_drops = drops),
                "attributes" => attributes(value).map(|all| own.attributes = all),
                "prevent_armor_change" => {
                    own.prevent_armor_change = true;
                    Ok(())
                }
                "prevent_equipment_drop" => {
                    own.prevent_equipment_drop = true;
                    Ok(())
                }
                "trident_spin_attack_strength" => {
                    number(value).map(|value| own.trident_spin_attack_strength = Some(value))
                }
                "crossbow_charge_time" => {
                    number(value).map(|value| own.crossbow_charge_time = Some(value))
                }
                "damage_immunity" => {
                    immunities(value).map(|immunities| own.damage_immunity = immunities)
                }
                "trident_sound" => trident_sounds(value).map(|sounds| own.trident_sound = sounds),
                "crossbow_charging_sounds" => {
                    charging_sounds(value).map(|sounds| own.crossbow_charging_sounds = sounds)
                }
                other => number_list(&mut own, other)
                    .ok_or_else(|| "there is no such effect".to_owned())
                    .and_then(|list| numbers(value).map(|values| *list = values)),
            };
            read.map_err(|error| format!("{name}: {error}"))?;
        }
        Ok(own)
    }

    fn after_hits(
        &self,
        value: Value,
    ) -> Read<&'static [TargetedConditionalEffect<EnchantmentEntityEffect>]> {
        let forms: Vec<TargetedForm<EffectForm>> = form(value)?;
        keep_all(forms.into_iter().map(|form| {
            let affected = form.affected.as_deref().ok_or("affected is missing")?;
            Ok(TargetedConditionalEffect {
                enchanted: Some(target(&form.enchanted)?),
                affected: Some(target(affected)?),
                effect: self.effect(form.effect)?,
                requirements: requirements(form.requirements.as_ref())?,
            })
        }))
    }
}

fn full(name: String) -> String {
    if name.contains(':') {
        name
    } else {
        format!("minecraft:{name}")
    }
}

type Numbers = &'static [ConditionalEffect<EnchantmentValueEffect>];

fn number(value: Value) -> Read<EnchantmentValueEffect> {
    form::<ValueForm>(value)?.read()
}

fn numbers(value: Value) -> Read<Numbers> {
    let forms: Vec<ConditionalForm<ValueForm>> = form(value)?;
    keep_all(forms.into_iter().map(|form| {
        Ok(ConditionalEffect {
            effect: form.effect.read()?,
            requirements: requirements(form.requirements.as_ref())?,
        })
    }))
}

fn immunities(value: Value) -> Read<&'static [ConditionalEffect<()>]> {
    let forms: Vec<ConditionalForm<serde::de::IgnoredAny>> = form(value)?;
    keep_all(forms.into_iter().map(|form| {
        Ok(ConditionalEffect {
            effect: (),
            requirements: requirements(form.requirements.as_ref())?,
        })
    }))
}

fn sound(name: &str) -> Read<Sound> {
    known("sound", name, Sound::from_name(plain(name)))
}

fn trident_sounds(value: Value) -> Read<&'static [Sound]> {
    let names: Vec<String> = form(value)?;
    keep_all(names.iter().map(|name| sound(name)))
}

#[derive(Deserialize)]
struct ChargingForm {
    start: Option<String>,
    mid: Option<String>,
    end: Option<String>,
}

fn charging_sounds(value: Value) -> Read<&'static [ChargingSounds]> {
    let forms: Vec<ChargingForm> = form(value)?;
    keep_all(forms.into_iter().map(|form| {
        Ok(ChargingSounds {
            start: form.start.as_deref().map(sound).transpose()?,
            mid: form.mid.as_deref().map(sound).transpose()?,
            end: form.end.as_deref().map(sound).transpose()?,
        })
    }))
}

fn drops(value: Value) -> Read<&'static [TargetedConditionalEffect<EnchantmentValueEffect>]> {
    let forms: Vec<TargetedForm<ValueForm>> = form(value)?;
    keep_all(forms.into_iter().map(|form| {
        Ok(TargetedConditionalEffect {
            enchanted: Some(target(&form.enchanted)?),
            affected: form.affected.as_deref().map(target).transpose()?,
            effect: form.effect.read()?,
            requirements: requirements(form.requirements.as_ref())?,
        })
    }))
}

fn attributes(value: Value) -> Read<&'static [EnchantmentAttributeEffect]> {
    let forms: Vec<AttributeForm> = form(value)?;
    keep_all(forms.into_iter().map(|form| {
        let operation = Operation::from_name(&form.operation);
        Ok(EnchantmentAttributeEffect {
            attribute: attribute(&form.attribute)?,
            id: keep_text(form.id),
            amount: form.amount.read(),
            operation: known("operation", &form.operation, operation)?,
        })
    }))
}

fn number_list<'a>(own: &'a mut EnchantmentEffects, name: &str) -> Option<&'a mut Numbers> {
    Some(match name {
        "projectile_count" => &mut own.projectile_count,
        "projectile_spread" => &mut own.projectile_spread,
        "projectile_piercing" => &mut own.projectile_piercing,
        "ammo_use" => &mut own.ammo_use,
        "damage" => &mut own.damage,
        "knockback" => &mut own.knockback,
        "armor_effectiveness" => &mut own.armor_effectiveness,
        "damage_protection" => &mut own.damage_protection,
        "item_damage" => &mut own.item_damage,
        "fishing_time_reduction" => &mut own.fishing_time_reduction,
        "fishing_luck_bonus" => &mut own.fishing_luck_bonus,
        "block_experience" => &mut own.block_experience,
        "mob_experience" => &mut own.mob_experience,
        "repair_with_xp" => &mut own.repair_with_xp,
        "smash_damage_per_fallen_block" => &mut own.smash_damage_per_fallen_block,
        "trident_return_acceleration" => &mut own.trident_return_acceleration,
        _ => return None,
    })
}

const NO_EFFECTS: EnchantmentEffects = EnchantmentEffects {
    projectile_spawned: &[],
    post_attack: &[],
    post_piercing_attack: &[],
    projectile_count: &[],
    projectile_spread: &[],
    projectile_piercing: &[],
    ammo_use: &[],
    damage: &[],
    knockback: &[],
    armor_effectiveness: &[],
    damage_protection: &[],
    hit_block: &[],
    item_damage: &[],
    equipment_drops: &[],
    fishing_time_reduction: &[],
    fishing_luck_bonus: &[],
    block_experience: &[],
    mob_experience: &[],
    repair_with_xp: &[],
    smash_damage_per_fallen_block: &[],
    trident_return_acceleration: &[],
    trident_spin_attack_strength: None,
    crossbow_charge_time: None,
    location_changed: &[],
    tick: &[],
    attributes: &[],
    prevent_armor_change: false,
    prevent_equipment_drop: false,
    damage_immunity: &[],
    trident_sound: &[],
    crossbow_charging_sounds: &[],
};

fn slot(name: &str) -> Read<AttributeModifierSlot> {
    Ok(match name {
        "any" => AttributeModifierSlot::Any,
        "mainhand" => AttributeModifierSlot::MainHand,
        "offhand" => AttributeModifierSlot::OffHand,
        "hand" => AttributeModifierSlot::Hand,
        "feet" => AttributeModifierSlot::Feet,
        "legs" => AttributeModifierSlot::Legs,
        "chest" => AttributeModifierSlot::Chest,
        "head" => AttributeModifierSlot::Head,
        "armor" => AttributeModifierSlot::Armor,
        "body" => AttributeModifierSlot::Body,
        "saddle" => AttributeModifierSlot::Saddle,
        other => return Err(format!("there is no slot {other}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The effects without their requirements, which are kept in another form.
    macro_rules! effects_of {
        ($enchantment:expr; $($list:ident)*) => {
            [$($enchantment.effects.$list.iter().map(|own| {
                format!("{} {:?}", stringify!($list), own.effect)
            }).collect::<Vec<_>>(),)*]
        };
    }

    /// The order in a tag means nothing.
    fn sorted(tag: &Tag) -> (Vec<&str>, Vec<u16>) {
        let (mut names, mut numbers) = (tag.0.to_vec(), tag.1.to_vec());
        names.sort_unstable();
        numbers.sort_unstable();
        (names, numbers)
    }

    fn summary(own: &Enchantment) -> String {
        let effects = &own.effects;
        format!(
            "{:?}",
            (
                (own.id, own.description, own.anvil_cost, own.max_level),
                (own.weight, own.slots, own.min_cost, own.max_cost),
                (
                    sorted(own.supported_items),
                    own.primary_items.map(sorted),
                    own.exclusive_set.map(sorted),
                ),
                effects_of!(own; projectile_spawned post_attack post_piercing_attack
                    projectile_count projectile_spread projectile_piercing ammo_use damage
                    knockback armor_effectiveness damage_protection hit_block item_damage
                    equipment_drops fishing_time_reduction fishing_luck_bonus block_experience
                    mob_experience repair_with_xp smash_damage_per_fallen_block
                    trident_return_acceleration location_changed tick damage_immunity),
                (effects.trident_sound, effects.crossbow_charging_sounds),
                (&effects.trident_spin_attack_strength, &effects.attributes),
                (&effects.crossbow_charge_time, effects.prevent_armor_change),
            )
        )
    }

    #[test]
    #[cfg_attr(target_os = "android", ignore = "the emulator has no source tree")]
    fn the_files_of_vanilla_give_the_built_in_enchantments() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/datapack/data/minecraft/enchantment");
        let tags = HashMap::new();
        for vanilla in Enchantment::ALL {
            let file = folder.join(format!("{}.json", vanilla.registry_key));
            let json = std::fs::read_to_string(file).unwrap();
            let numbers = HashMap::from([(vanilla.name.to_owned(), u16::from(vanilla.id))]);
            let reader = Reader {
                tags: &tags,
                numbers: &numbers,
            };
            let read = reader.read(vanilla.name, serde_json::from_str(&json).unwrap());
            let read = read.unwrap_or_else(|error| panic!("{}: {error}", vanilla.name));
            assert_eq!(summary(&read), summary(vanilla), "{}", vanilla.name);
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn items_keep_the_enchantment_of_a_pack() -> Result<(), Box<dyn std::error::Error>> {
        use crate::command::CommandSender;
        use crate::entity::ai::test_support::{java_sound_recipient, server};
        use pumpkin_data::data_component_impl::{DataComponentImpl, EnchantmentsImpl};
        use pumpkin_data::dimension::Dimension;
        use pumpkin_data::item::Item;
        use pumpkin_data::item_stack::ItemStack;

        let tags = HashMap::new();
        let numbers = HashMap::from([("kit:slow".to_owned(), 43)]);
        let reader = Reader {
            tags: &tags,
            numbers: &numbers,
        };
        let json = serde_json::json!({
            "description": "Slow", "supported_items": "#minecraft:swords", "weight": 1,
            "max_level": 2, "anvil_cost": 1, "slots": ["mainhand"],
            "min_cost": {"base": 1, "per_level_above_first": 1},
            "max_cost": {"base": 9, "per_level_above_first": 1},
            "effects": {"minecraft:attributes": [{"id": "kit:slow", "operation": "add_value",
                "attribute": "minecraft:movement_speed", "amount": -0.01}]}
        });
        pumpkin_data::pack_enchantments::publish(vec![reader.read("kit:slow", json).unwrap()]);
        let own = Enchantment::from_name("kit:slow").unwrap();
        assert!(Enchantment::from_id(43) == Some(own));
        assert_eq!(own.effects.attributes.len(), 1);
        assert!(own.can_enchant(&Item::IRON_SWORD) && !own.can_enchant(&Item::STICK));

        let mut sword = ItemStack::new(1, &Item::IRON_SWORD);
        sword.enchant(own, 2);
        let saved = sword.get_data_component::<EnchantmentsImpl>().unwrap();
        let loaded = EnchantmentsImpl::read_data(&saved.write_data()).unwrap();
        assert!(loaded.enchantment.as_ref() == [(own, 2)]);

        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "Smith")?;
        let source = CommandSender::Console.into_source(&server);
        let dispatcher = server.command_dispatcher.load();
        for (item, level, works) in [
            (&Item::STICK, 1, false),
            (&Item::IRON_SWORD, 3, false),
            (&Item::IRON_SWORD, 2, true),
        ] {
            player.inventory().set_held_item(ItemStack::new(1, item));
            let command = format!("enchant Smith kit:slow {level}");
            let result = dispatcher.run_command(&source, &command);
            assert_eq!(result == Some(1), works, "{}", item.registry_key);
            let held = player.inventory().held_item();
            let given = held.get_data_component::<EnchantmentsImpl>();
            let given = given.is_some_and(|all| all.enchantment.as_ref() == [(own, 2)]);
            assert_eq!(given, works, "{}", item.registry_key);
        }
        server.shutdown().await;
        Ok(())
    }

    #[test]
    fn a_wrong_file_says_what_is_wrong() {
        let tags = HashMap::new();
        let numbers = HashMap::from([("kit:own".to_owned(), 43), ("kit:other".to_owned(), 44)]);
        let reader = Reader {
            tags: &tags,
            numbers: &numbers,
        };
        let file = |effects: &str| {
            let json = format!(
                r#"{{"description": {{"text": "Own"}}, "supported_items": "minecraft:stick",
                "exclusive_set": ["kit:other"], "weight": 1, "max_level": 3, "anvil_cost": 1,
                "min_cost": {{"base": 1, "per_level_above_first": 1}}, "slots": ["any"],
                "max_cost": {{"base": 9, "per_level_above_first": 1}}, "effects": {effects}}}"#
            );
            reader.read("kit:own", serde_json::from_str(&json).unwrap())
        };
        let own = file("{}").unwrap();
        assert_eq!(own.id, 43);
        assert!(own.can_enchant(&pumpkin_data::item::Item::STICK));
        assert_eq!(own.exclusive_set.unwrap().1, [44]);
        let wrong = |effects| file(effects).err().unwrap();
        assert!(wrong(r#"{"minecraft:none": []}"#).contains("none"));
        let sound =
            r#"{"minecraft:tick": [{"effect": {"type": "summon_entity", "entity": "kit:x"}}]}"#;
        assert!(wrong(sound).contains("kit:x"));
    }
}
