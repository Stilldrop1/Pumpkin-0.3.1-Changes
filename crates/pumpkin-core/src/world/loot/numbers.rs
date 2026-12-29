//! Rolls number providers, also the ones that read scores, storage or the world.
use pumpkin_command::argument_types::argument_type::ArgumentType;
use pumpkin_command::argument_types::nbt_path::{NbtPath, NbtPathArgumentType};
use pumpkin_command::source::DummySource;
use pumpkin_command::string_reader::StringReader;
use pumpkin_data::environment_attribute::{EnvironmentAttribute, EnvironmentAttributeType};
use pumpkin_nbt::tag::NbtTag;
use pumpkin_util::loot_table::{LootNumberProvider, parser::parse_condition};
use pumpkin_util::math::{cos, position::BlockPos, sin};
use pumpkin_util::random::RandomImpl;
use serde_json::Value;

use super::functions::{bare, entity, kind};
use super::{LootContextParameters, World, check_dynamic_condition};

/// Named providers that point at each other stop here.
const MAX_DEPTH: usize = 128;
/// Stands for a missing `on_false`, `default` or `fallback`, which counts as 0.
static NOTHING: Value = Value::Null;

/// Reads providers with the context and random numbers of one loot roll.
pub(super) struct Roll<'a, 'b, 'r, R> {
    pub params: &'a LootContextParameters<'b>,
    pub rng: &'r mut R,
    depth: usize,
}

pub(super) fn parse_path(path: &str) -> Option<NbtPath> {
    let mut reader = StringReader::new(path);
    let path = ArgumentType::<DummySource>::parse(&NbtPathArgumentType, &mut reader).ok()?;
    (!reader.can_read_char()).then_some(path)
}

fn test(value: &Value, params: &LootContextParameters<'_>, rng: &mut impl RandomImpl) -> bool {
    let Some(condition) = parse_condition(value) else {
        tracing::error!("A condition in a loot number provider can't be read: {value}");
        return false;
    };
    let (silk_touch, shears) = super::generation::tool_flags(params);
    check_dynamic_condition(&condition, silk_touch, shears, params, rng)
}

/// A provider from a data pack, or the built-in one.
fn named_provider(world: Option<&World>, name: &str, float: bool) -> Option<Value> {
    let name = if name.contains(':') {
        name.to_owned()
    } else {
        format!("minecraft:{name}")
    };
    if let Some(server) = world.and_then(|world| world.server.upgrade()) {
        let packs = &server.datapack_manager;
        let found = if float {
            packs.get_context_float_provider(&name)
        } else {
            packs.get_context_int_provider(&name)
        };
        if let Some(tag) = found {
            return Some(pumpkin_protocol::ser::nbt_tag_to_json(&tag));
        }
    }
    let json = if float {
        pumpkin_data::context_provider::get_context_float_provider_json(&name)
    } else {
        pumpkin_data::context_provider::get_context_int_provider_json(&name)
    };
    serde_json::from_str(json?).ok()
}

fn level_based(value: &Value, level: i32) -> f32 {
    let number = |key: &str| value.get(key).and_then(Value::as_f64).unwrap_or(0.0) as f32;
    let nested = |key: &str| {
        value
            .get(key)
            .map_or(0.0, |value| level_based(value, level))
    };
    if let Some(value) = value.as_f64() {
        return value as f32;
    }
    match kind(value) {
        "linear" => number("base") + number("per_level_above_first") * (level - 1) as f32,
        "clamped" => nested("value").max(number("min")).min(number("max")),
        "fraction" => {
            let denominator = nested("denominator");
            if denominator == 0.0 {
                0.0
            } else {
                nested("numerator") / denominator
            }
        }
        "levels_squared" => (level as f32) * (level as f32) + number("added"),
        "exponent" => f64::from(nested("base")).powf(f64::from(nested("power"))) as f32,
        "lookup" => usize::try_from(level - 1)
            .ok()
            .and_then(|index| value.get("values")?.get(index)?.as_f64())
            .map_or_else(|| nested("fallback"), |value| value as f32),
        _ => 0.0,
    }
}

fn whole(value: f32) -> Option<i32> {
    value
        .is_finite()
        .then_some(value as i64)
        .and_then(|value| i32::try_from(value).ok())
}

impl<'a, 'b, 'r, R: RandomImpl> Roll<'a, 'b, 'r, R> {
    pub const fn new(params: &'a LootContextParameters<'b>, rng: &'r mut R) -> Self {
        Self {
            params,
            rng,
            depth: 0,
        }
    }

    pub fn provider_int(&mut self, provider: &LootNumberProvider) -> i32 {
        match provider {
            LootNumberProvider::Constant(value) => *value as i32,
            LootNumberProvider::Uniform { min, max } => self.between(*min as i32, *max as i32),
            LootNumberProvider::Binomial { n, probability } => (0..*n)
                .filter(|_| self.rng.next_f32() < *probability)
                .count() as i32,
            LootNumberProvider::Data(value) => self.int(value),
        }
    }

    pub fn provider_float(&mut self, provider: &LootNumberProvider) -> f32 {
        match provider {
            LootNumberProvider::Constant(value) => *value as f32,
            LootNumberProvider::Uniform { min, max } => {
                let (min, max) = (*min as f32, *max as f32);
                if min >= max {
                    min
                } else {
                    min + self.rng.next_f32() * (max - min)
                }
            }
            LootNumberProvider::Binomial { .. } => self.provider_int(provider) as f32,
            LootNumberProvider::Data(value) => self.float(value),
        }
    }

    /// An int provider. A result that isn't an int counts as 0, like vanilla.
    pub fn int(&mut self, value: &Value) -> i32 {
        self.try_int(value).unwrap_or(0)
    }

    /// A float provider. A result that isn't finite counts as 0, like vanilla.
    pub fn float(&mut self, value: &Value) -> f32 {
        self.try_float(value)
            .filter(|value| value.is_finite())
            .unwrap_or(0.0)
    }

    fn named(&self, name: &str, float: bool) -> Option<Value> {
        let found = named_provider(self.params.world, name, float);
        if found.is_none() {
            tracing::error!("Unknown number provider \"{name}\" in a loot table");
        }
        found
    }

    /// Picks the value a `conditional`, `number_dispatcher` or `weighted_list` stands for.
    fn choose<'v>(&mut self, value: &'v Value) -> Option<&'v Value> {
        match kind(value) {
            "conditional" => {
                let passed = test(value.get("condition")?, self.params, self.rng);
                Some(
                    value
                        .get(if passed { "on_true" } else { "on_false" })
                        .unwrap_or(&NOTHING),
                )
            }
            "number_dispatcher" => {
                for case in value.get("cases")?.as_array()? {
                    if test(case.get("condition")?, self.params, self.rng) {
                        return case.get("value");
                    }
                }
                Some(value.get("default").unwrap_or(&NOTHING))
            }
            "weighted_list" => {
                let entries = value.get("distribution")?.as_array()?;
                let weight = |entry: &Value| {
                    entry
                        .get("weight")
                        .and_then(Value::as_i64)
                        .and_then(|weight| i32::try_from(weight).ok())
                        .unwrap_or(0)
                };
                let total = entries
                    .iter()
                    .try_fold(0i32, |sum, entry| sum.checked_add(weight(entry)))?;
                if total <= 0 {
                    return None;
                }
                let mut pick = self.rng.next_bounded_i32(total);
                entries.iter().find_map(|entry| {
                    pick -= weight(entry);
                    (pick < 0).then(|| entry.get("data"))?
                })
            }
            _ => None,
        }
    }

    fn try_int(&mut self, value: &Value) -> Option<i32> {
        if self.depth >= MAX_DEPTH {
            tracing::error!("Loot number providers point at each other in a loop");
            return None;
        }
        self.depth += 1;
        let result = self.int_of(value);
        self.depth -= 1;
        result
    }

    fn try_float(&mut self, value: &Value) -> Option<f32> {
        if self.depth >= MAX_DEPTH {
            tracing::error!("Loot number providers point at each other in a loop");
            return None;
        }
        self.depth += 1;
        let result = self.float_of(value);
        self.depth -= 1;
        result
    }

    fn int_of(&mut self, value: &Value) -> Option<i32> {
        if value.is_null() {
            return Some(0);
        }
        if let Some(number) = value.as_f64() {
            return Some(number as i32);
        }
        if let Some(name) = value.as_str() {
            let named = self.named(name, false)?;
            return self.try_int(&named);
        }
        match kind(value) {
            "constant" => value.get("value")?.as_f64().map(|number| number as i32),
            "uniform" | "" => {
                let min = self.try_int(value.get("min")?)?;
                let max = self.try_int(value.get("max")?)?;
                Some(self.between(min, max))
            }
            "abs" => self.try_int(value.get("input")?)?.checked_abs(),
            "negate" => self.try_int(value.get("input")?)?.checked_neg(),
            "from_float" => {
                let number = self.try_float(value.get("input")?)?;
                whole(number)
            }
            "sub" | "mod" | "div" | "floor_mod" | "floor_div" => {
                let left = self.try_int(value.get("left")?)?;
                let right = self.try_int(value.get("right")?)?;
                match kind(value) {
                    "sub" => left.checked_sub(right),
                    "div" => left.checked_div(right),
                    // Java gives 0 for the one case Rust calls an overflow.
                    "mod" => (right != 0).then(|| left.wrapping_rem(right)),
                    "floor_mod" => (right != 0).then(|| {
                        let rest = left.wrapping_rem(right);
                        if rest != 0 && (rest < 0) != (right < 0) {
                            rest + right
                        } else {
                            rest
                        }
                    }),
                    _ => {
                        let quotient = left.checked_div(right)?;
                        let below = left.wrapping_rem(right) != 0 && (left < 0) != (right < 0);
                        Some(quotient - i32::from(below))
                    }
                }
            }
            "pow" => {
                let base = self.try_int(value.get("base")?)?;
                let exponent = self.try_int(value.get("exponent")?)?;
                if base == 0 && exponent == 0 {
                    return None;
                }
                base.checked_pow(u32::try_from(exponent).ok()?)
            }
            "add" | "sum" | "mul" | "min" | "max" | "avg" => self.int_inputs(value),
            "binomial" => {
                let count = self.try_int(value.get("n")?)?;
                let chance = self
                    .try_float(value.get("p")?)
                    .filter(|chance| chance.is_finite())?;
                Some((0..count).filter(|_| self.rng.next_f32() < chance).count() as i32)
            }
            "conditional" | "number_dispatcher" | "weighted_list" => {
                self.choose(value).and_then(|chosen| self.try_int(chosen))
            }
            "score" => self.score(value).or_else(|| self.try_int(fallback(value))),
            "storage" => self
                .stored(value)
                .map(|number| number.floor() as i32)
                .or_else(|| self.try_int(fallback(value))),
            "environment_attribute" => whole(self.attribute(value)?),
            _ => None,
        }
    }

    fn int_inputs(&mut self, value: &Value) -> Option<i32> {
        let mut numbers = Vec::new();
        for input in value.get("inputs")?.as_array()? {
            numbers.push(i64::from(self.try_int(input)?));
        }
        let result = match kind(value) {
            "mul" => numbers
                .iter()
                .fold(1i64, |product, number| product.wrapping_mul(*number)),
            "min" => numbers.iter().copied().min().unwrap_or(i64::from(i32::MAX)),
            "max" => numbers.iter().copied().max().unwrap_or(i64::from(i32::MIN)),
            "avg" => numbers
                .iter()
                .sum::<i64>()
                .checked_div(numbers.len() as i64)?,
            _ => numbers.iter().sum(),
        };
        i32::try_from(result).ok()
    }

    fn float_of(&mut self, value: &Value) -> Option<f32> {
        if value.is_null() {
            return Some(0.0);
        }
        if let Some(number) = value.as_f64() {
            return Some(number as f32);
        }
        if let Some(name) = value.as_str() {
            let named = self.named(name, true)?;
            return self.try_float(&named);
        }
        match kind(value) {
            "constant" => value.get("value")?.as_f64().map(|number| number as f32),
            "uniform" | "" => {
                let min = self.try_float(value.get("min")?)?;
                let max = self.try_float(value.get("max")?)?;
                Some(if min >= max {
                    min
                } else {
                    min + self.rng.next_f32() * (max - min)
                })
            }
            "from_int" => self
                .try_int(value.get("input")?)
                .map(|number| number as f32),
            "abs" | "negate" | "ceil" | "cos" | "floor" | "round" | "sin" | "sqrt" | "truncate" => {
                let input = self.try_float(value.get("input")?)?;
                Some(match kind(value) {
                    "abs" => input.abs(),
                    "negate" => -input,
                    "ceil" => input.ceil(),
                    "cos" => cos(input),
                    "floor" => input.floor(),
                    "round" => (f64::from(input) + 0.5).floor() as i32 as f32,
                    "sin" => sin(input),
                    "sqrt" => input.sqrt(),
                    _ => input.trunc(),
                })
            }
            "mod" => {
                let right = self.try_float(value.get("right")?)?;
                if right == 0.0 {
                    return Some(f32::NAN);
                }
                Some(self.try_float(value.get("left")?)? % right)
            }
            "sub" | "div" => {
                let left = self.try_float(value.get("left")?)?;
                let right = self.try_float(value.get("right")?)?;
                Some(if kind(value) == "sub" {
                    left - right
                } else {
                    left / right
                })
            }
            "pow" => {
                let base = self.try_float(value.get("base")?)?;
                let exponent = self.try_float(value.get("exponent")?)?;
                Some(if base == 0.0 && exponent == 0.0 {
                    f32::NAN
                } else {
                    f64::from(base).powf(f64::from(exponent)) as f32
                })
            }
            "add" | "sum" | "mul" | "min" | "max" | "avg" | "length" => self.float_inputs(value),
            // Before 26.x a float field also took the int-only provider.
            "binomial" => self.int_of(value).map(|number| number as f32),
            "conditional" | "number_dispatcher" | "weighted_list" => {
                self.choose(value).and_then(|chosen| self.try_float(chosen))
            }
            "enchantment_level" => Some(level_based(
                value.get("amount")?,
                self.params.enchantment_level.unwrap_or(0),
            )),
            "storage" => self
                .stored(value)
                .map(|number| number as f32)
                .or_else(|| self.try_float(fallback(value))),
            "environment_attribute" => self.attribute(value),
            _ => None,
        }
    }

    fn float_inputs(&mut self, value: &Value) -> Option<f32> {
        let mut numbers = Vec::new();
        for input in value.get("inputs")?.as_array()? {
            numbers.push(self.try_float(input)?);
        }
        // Java's min and max give NaN when either side is NaN.
        let pick = |start: f32, better: fn(f32, f32) -> f32| {
            numbers.iter().fold(start, |best, number| {
                if best.is_nan() || number.is_nan() {
                    f32::NAN
                } else {
                    better(best, *number)
                }
            })
        };
        Some(match kind(value) {
            "mul" => numbers.iter().fold(1.0, |product, number| product * number),
            "min" => pick(f32::MAX, f32::min),
            "max" => pick(-f32::MAX, f32::max),
            "avg" => numbers.iter().fold(0.0, |sum, n| sum + n) / numbers.len() as f32,
            "length" => numbers.iter().fold(0.0, |sum, n| sum + n * n).sqrt(),
            _ => numbers.iter().fold(0.0, |sum, n| sum + n),
        })
    }

    pub fn between(&mut self, min: i32, max: i32) -> i32 {
        if max <= min {
            return min;
        }
        min.wrapping_add(
            self.rng
                .next_bounded_i32(max.wrapping_sub(min).wrapping_add(1)),
        )
    }

    fn score(&self, value: &Value) -> Option<i32> {
        let target = value.get("target")?;
        let holder = if kind(target) == "fixed" {
            target.get("name")?.as_str()?.to_owned()
        } else {
            let name = target
                .as_str()
                .or_else(|| target.get("target").and_then(Value::as_str))?;
            entity(self.params, name)?.get_scoreboard_name()
        };
        score_of(self.params, &holder, value.get("score")?.as_str()?)
    }

    /// The one number at a path in command storage.
    fn stored(&self, value: &Value) -> Option<f64> {
        let server = self.params.world?.server.upgrade()?;
        let path = parse_path(value.get("path")?.as_str()?)?;
        let data = storage(&server, value.get("storage")?.as_str()?);
        let found = path.get(&data).ok()?;
        match found.as_slice() {
            [NbtTag::Double(number)] => Some(*number),
            [NbtTag::Long(number)] => Some(*number as f64),
            [tag] => tag.as_numeric_float().map(f64::from),
            _ => None,
        }
    }

    fn attribute(&self, value: &Value) -> Option<f32> {
        let attribute = EnvironmentAttribute::from_name(value.get("attribute")?.as_str()?)?;
        let world = self.params.world?;
        let attributes = world.environment_attributes();
        let position = self.position();
        match attribute.attribute_type() {
            EnvironmentAttributeType::Float | EnvironmentAttributeType::AngleDegrees => {
                Some(attributes.get_value_f32(attribute, &position))
            }
            EnvironmentAttributeType::Boolean => Some(f32::from(u8::from(
                attributes.get_value_bool(attribute, &position),
            ))),
            _ => None,
        }
    }

    fn position(&self) -> BlockPos {
        self.params
            .position
            .map_or(BlockPos::ZERO, BlockPos::floored_v)
    }
}

/// A copy of one command storage; an empty compound when it was never written.
pub(super) fn storage(server: &crate::server::Server, name: &str) -> NbtTag {
    let storages = server
        .command_storage
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let full = format!("minecraft:{}", bare(name));
    NbtTag::Compound(
        storages
            .get(name)
            .or_else(|| storages.get(bare(name)))
            .or_else(|| storages.get(&full))
            .cloned()
            .unwrap_or_default(),
    )
}

fn score_of(params: &LootContextParameters<'_>, holder: &str, objective: &str) -> Option<i32> {
    let scoreboard = params
        .world?
        .scoreboard
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    scoreboard.get_objective(objective)?;
    scoreboard.get_score_value(holder, objective)
}

fn fallback(value: &Value) -> &Value {
    value.get("fallback").unwrap_or(&NOTHING)
}
