//! Datapack `dimension_type` attributes, read once when a level is created.

use pumpkin_data::dimension::{BedRule, BedRuleOption, Dimension};
use pumpkin_data::pack_dimensions;
use pumpkin_nbt::{Nbt, compound::NbtCompound, tag::NbtTag};
use pumpkin_util::math::int_provider::{IntProvider, NormalIntProvider, UniformIntProvider};
use tracing::error;

use super::DatapackManager;

type BoolField = fn(&mut Dimension) -> &mut bool;

/// Boolean `EnvironmentAttributes` of a dimension type: key, vanilla default, field.
const BOOL_ATTRIBUTES: [(&str, bool, BoolField); 7] = [
    ("gameplay/fast_lava", false, |d| &mut d.fast_lava),
    ("gameplay/water_evaporates", false, |d| {
        &mut d.water_evaporates
    }),
    ("gameplay/respawn_anchor_works", false, |d| {
        &mut d.respawn_anchor_works
    }),
    ("gameplay/piglins_zombify", true, |d| &mut d.piglins_zombify),
    ("gameplay/snow_golem_melts", false, |d| {
        &mut d.snow_golem_melts
    }),
    ("gameplay/can_start_raid", true, |d| &mut d.can_start_raid),
    ("gameplay/nether_portal_spawns_piglin", false, |d| {
        &mut d.nether_portal_spawns_piglin
    }),
];

// TODO: gameplay/straw_bed_rule (destroy_on_leave), straw beds use bed_rule
const BED_RULE: &str = "gameplay/bed_rule";

impl DatapackManager {
    /// `dimension` with the attributes of its datapack `dimension_type` entry.
    ///
    /// A datapack entry replaces the whole dimension type, so attributes it leaves out
    /// take their default. Invalid entries keep `dimension` and are logged.
    #[must_use]
    pub fn with_dimension_type_attributes(&self, dimension: Dimension) -> Dimension {
        // Those of packs already have what their type says, which can have another name.
        if pack_dimensions::all().contains(&dimension) {
            return dimension;
        }
        let root = match self.dimension_type(dimension.minecraft_name) {
            Some(Ok(root)) => root,
            Some(Err(error)) => {
                error!("{error}");
                return dimension;
            }
            None => return dimension,
        };
        let empty = NbtCompound::new();
        let attributes = root.get_compound("attributes").unwrap_or(&empty);
        // TODO: vanilla refuses to start when a datapack fails to load instead of keeping the built-in type.
        match with_attributes(dimension.clone(), attributes) {
            Ok(resolved) => resolved,
            Err(key) => {
                error!(
                    "Invalid attribute {key} in dimension_type {}",
                    dimension.minecraft_name
                );
                dimension
            }
        }
    }

    /// The type as data packs have it.
    fn dimension_type(&self, name: &str) -> Option<Result<NbtCompound, String>> {
        let entry = self.get_custom_registry_entry("minecraft:dimension_type", name)?;
        let bytes = entry.data?;
        let mut cursor = std::io::Cursor::new(&bytes[..]);
        let mut reader = pumpkin_nbt::deserializer::NbtReadHelperJava::new(
            pumpkin_nbt::deserializer::NbtStreamReader(&mut cursor),
        );
        let root = Nbt::read_unnamed(&mut reader).map(|nbt| nbt.root_tag);
        Some(root.map_err(|_| format!("Unreadable dimension_type {name}")))
    }

    /// A dimension with this type, which can be one of vanilla or of a data pack.
    pub(super) fn dimension_of_type(&self, name: &str) -> Result<Dimension, String> {
        let number = self.get_dynamic_registry_raw_id("minecraft:dimension_type", name);
        let number = number.and_then(|number| u8::try_from(number).ok());
        let id = number.ok_or_else(|| format!("there is no dimension type {name}"))?;
        let vanilla = [
            Dimension::OVERWORLD,
            Dimension::OVERWORLD_CAVES,
            Dimension::THE_NETHER,
            Dimension::THE_END,
        ];
        let mut vanilla = vanilla.into_iter();
        if let Some(own) = vanilla.find(|own| own.minecraft_name == name) {
            return Ok(self.with_dimension_type_attributes(own));
        }
        let root = self.dimension_type(name);
        let root = root.ok_or_else(|| format!("there is no dimension type {name}"))??;
        let empty = NbtCompound::new();
        let attributes = root.get_compound("attributes").unwrap_or(&empty);
        let light = attribute(attributes, "gameplay/sky_light_level").and_then(number_of);
        let own = Dimension {
            id,
            sky_light_level: light.map(|level| level as f32),
            ..Dimension::OVERWORLD
        };
        let own = with_shape(own, &root).and_then(|own| with_attributes(own, attributes));
        own.map_err(|key| format!("the dimension type {name} has a wrong {key}"))
    }
}

/// The part of a dimension type that is not in its attributes.
fn with_shape(mut dimension: Dimension, root: &NbtCompound) -> Result<Dimension, &'static str> {
    let number = |key| root.get(key).and_then(number_of).ok_or(key);
    let switch = |key| root.get_bool(key).ok_or(key);
    dimension.has_fixed_time = root.get_bool("has_fixed_time").unwrap_or(false);
    dimension.has_skylight = switch("has_skylight")?;
    dimension.has_ceiling = switch("has_ceiling")?;
    dimension.coordinate_scale = number("coordinate_scale")?;
    dimension.min_y = number("min_y")? as i32;
    dimension.height = number("height")? as i32;
    dimension.logical_height = number("logical_height")? as i32;
    dimension.ambient_light = number("ambient_light")? as f32;
    dimension.monster_spawn_block_light_limit = number("monster_spawn_block_light_limit")? as u8;
    dimension.monster_spawn_light_level = light_level(root).ok_or("monster_spawn_light_level")?;
    dimension.infiniburn = keep(root.get_string("infiniburn").ok_or("infiniburn")?);
    dimension.timelines = root.get_string("timelines").map(keep);
    let sections = dimension.min_y % 16 == 0 && dimension.height % 16 == 0;
    let (bottom, top) = (dimension.min_y, dimension.min_y + dimension.height);
    if !sections || dimension.height < 16 {
        return Err("height");
    }
    // Generation keeps the lowest block in 8 bits.
    if bottom < -128 || top > 2032 {
        return Err("min_y");
    }
    Ok(dimension)
}

fn keep(text: &str) -> &'static str {
    Box::leak(text.to_owned().into_boxed_str())
}

fn number_of(tag: &NbtTag) -> Option<f64> {
    let whole = tag.extract_byte().map(f64::from);
    let whole = whole.or_else(|| tag.extract_short().map(f64::from));
    let whole = whole.or_else(|| tag.extract_int().map(f64::from));
    let whole = whole.or_else(|| tag.extract_long().map(|value| value as f64));
    let part = whole.or_else(|| tag.extract_float().map(f64::from));
    part.or_else(|| tag.extract_double())
}

/// A number, or a range with the same chance for all.
fn light_level(root: &NbtCompound) -> Option<IntProvider> {
    let tag = root.get("monster_spawn_light_level")?;
    if let Some(level) = number_of(tag) {
        return Some(IntProvider::Constant(level as i32));
    }
    let range = tag.extract_compound()?;
    let range = range.get_compound("value").unwrap_or(range);
    let limit = |key| range.get(key).and_then(number_of).map(|value| value as i32);
    Some(IntProvider::Object(NormalIntProvider::Uniform(
        UniformIntProvider {
            min_inclusive: limit("min_inclusive")?,
            max_inclusive: limit("max_inclusive")?,
        },
    )))
}

fn with_attributes(
    mut dimension: Dimension,
    attributes: &NbtCompound,
) -> Result<Dimension, &'static str> {
    for (key, default, field) in BOOL_ATTRIBUTES {
        *field(&mut dimension) = bool_attribute(attributes, key, default)?;
    }
    dimension.bed_rule = bed_rule(attributes)?;
    Ok(dimension)
}

/// Attribute `key`, with or without the `minecraft:` namespace.
fn attribute<'a>(attributes: &'a NbtCompound, key: &str) -> Option<&'a NbtTag> {
    attributes
        .get(&format!("minecraft:{key}"))
        .or_else(|| attributes.get(key))
}

/// `EnvironmentAttributeMap.Entry` of a boolean attribute applied to `default`.
fn bool_attribute(
    attributes: &NbtCompound,
    key: &'static str,
    default: bool,
) -> Result<bool, &'static str> {
    let Some(tag) = attribute(attributes, key) else {
        return Ok(default);
    };
    match tag {
        // bare value: override
        NbtTag::Byte(value) => Ok(*value != 0),
        NbtTag::Compound(entry) => {
            let argument = entry.get_bool("argument").ok_or(key)?;
            match entry.get_string("modifier").ok_or(key)? {
                "override" => Ok(argument),
                "and" => Ok(argument && default),
                "nand" => Ok(!argument || !default),
                "or" => Ok(argument || default),
                "nor" => Ok(!argument && !default),
                "xor" => Ok(argument ^ default),
                "xnor" => Ok(argument == default),
                _ => Err(key),
            }
        }
        _ => Err(key),
    }
}

/// `BedRule.CODEC`, override only; default `CAN_SLEEP_WHEN_DARK`.
fn bed_rule(attributes: &NbtCompound) -> Result<BedRule, &'static str> {
    let Some(tag) = attribute(attributes, BED_RULE) else {
        return Ok(BedRule {
            can_sleep: BedRuleOption::WhenDark,
            can_set_spawn: BedRuleOption::Always,
            destroy_on_use: false,
        });
    };
    let NbtTag::Compound(rule) = tag else {
        return Err(BED_RULE);
    };
    let mut rule: &NbtCompound = rule;
    if let Some(modifier) = rule.get_string("modifier") {
        rule = match (modifier, rule.get_compound("argument")) {
            ("override", Some(argument)) => argument,
            _ => return Err(BED_RULE),
        };
    }
    let option = |name| match rule.get_string(name) {
        Some("always") => Ok(BedRuleOption::Always),
        Some("when_dark") => Ok(BedRuleOption::WhenDark),
        Some("never") => Ok(BedRuleOption::Never),
        _ => Err(BED_RULE),
    };
    Ok(BedRule {
        can_sleep: option("can_sleep")?,
        can_set_spawn: option("can_set_spawn")?,
        destroy_on_use: rule.get_bool("destroy_on_use").unwrap_or(false),
    })
}
