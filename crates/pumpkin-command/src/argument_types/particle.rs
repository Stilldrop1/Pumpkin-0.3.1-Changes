use crate::argument_types::FromStringReader;
use crate::argument_types::argument_type::{ArgumentType, JavaClientArgumentType};
use crate::context::command_context::CommandContext;
use crate::errors::command_syntax_error::CommandSyntaxError;
use crate::errors::error_types::CommandErrorType;
use crate::snbt::SnbtParser;
use crate::string_reader::StringReader;
use crate::suggestion::suggestions::{Suggestions, SuggestionsBuilder};
use pumpkin_data::game_event::PositionSourceType;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::packet::CURRENT_MC_VERSION;
use pumpkin_data::particle::Particle;
use pumpkin_data::{Block, BlockStateId, Property, translation};
use pumpkin_nbt::{compound::NbtCompound, tag::NbtTag};
use pumpkin_protocol::codec::item_stack_seralizer::ItemStackSerializer;
use pumpkin_protocol::codec::var_int::VarInt;
use pumpkin_protocol::ser::NetworkWriteExt;
use pumpkin_util::identifier::Identifier;
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::text::TextComponent;

pub const ERROR_UNKNOWN_PARTICLE: CommandErrorType<1> = CommandErrorType::new(
    translation::java::PARTICLE_NOTFOUND,
    translation::bedrock::COMMANDS_PARTICLE_NOTFOUND,
);
pub const ERROR_INVALID_OPTIONS: CommandErrorType<1> = CommandErrorType::new(
    translation::java::PARTICLE_INVALIDOPTIONS,
    translation::java::PARTICLE_INVALIDOPTIONS,
);

/// A particle with its options, such as `dust{color:[1.0,0.0,0.0],scale:1.0}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParticleOptions {
    pub particle: Particle,
    /// As the client gets them.
    pub options: Vec<u8>,
}

pub struct ParticleArgumentType;

impl<S: crate::source::CommandSource> ArgumentType<S> for ParticleArgumentType {
    type Item = ParticleOptions;

    fn parse(&self, reader: &mut StringReader) -> Result<Self::Item, CommandSyntaxError> {
        let identifier = Identifier::from_reader(reader)?;
        let particle = Particle::from_name(identifier.path())
            .or_else(|| Particle::from_name(&identifier.to_string()))
            .ok_or_else(|| {
                ERROR_UNKNOWN_PARTICLE.create(reader, TextComponent::text(identifier.to_string()))
            })?;
        let given = if reader.peek() == Some('{') {
            SnbtParser::parse_for_commands(reader)?
        } else {
            NbtTag::Compound(NbtCompound::new())
        };
        let options = given
            .extract_compound()
            .ok_or("an option")
            .and_then(|given| read_options(particle, given))
            .map_err(|wrong| ERROR_INVALID_OPTIONS.create(reader, TextComponent::text(wrong)))?;
        Ok(ParticleOptions { particle, options })
    }

    fn client_side_parser(&self) -> JavaClientArgumentType {
        JavaClientArgumentType::Particle
    }

    fn examples(&self) -> Vec<String> {
        vec![
            "foo".to_string(),
            "foo:bar".to_string(),
            "particle{foo:bar}".to_string(),
        ]
    }

    fn list_suggestions(
        &self,
        _context: &CommandContext<S>,
        builder: SuggestionsBuilder,
    ) -> Suggestions {
        let particles = (0..=u16::MAX)
            .map_while(Particle::from_id)
            .map(|particle| particle.to_name().to_owned())
            .collect();
        builder.filter_and_suggest_lowercase(particles).build()
    }
}

/// Reads the options like the codecs of vanilla. The error is the name of a wrong or missing one.
fn read_options(particle: Particle, given: &NbtCompound) -> Result<Vec<u8>, &'static str> {
    let float = |name: &'static str, usual: Option<f32>| {
        given
            .get(name)
            .map_or(usual, NbtTag::as_numeric_float)
            .ok_or(name)
    };
    let int = |name: &'static str, least: i32| {
        let number = given.get(name).and_then(NbtTag::as_numeric_int);
        number.filter(|number| *number >= least).ok_or(name)
    };
    let color = |name: &'static str| given.get(name).and_then(read_rgb).ok_or(name);
    let scale = || float("scale", None).and_then(|scale| check_scale(scale).ok_or("scale"));

    let mut out = Vec::new();
    match particle {
        Particle::Block
        | Particle::BlockMarker
        | Particle::FallingDust
        | Particle::DustPillar
        | Particle::BlockCrumble => {
            let state = given.get("block_state").and_then(read_block_state);
            let state = VarInt(state.ok_or("block_state")?.as_u16().into());
            out.write_var_int(&state).map_err(|_| "block_state")?;
        }
        Particle::Item => {
            let item = given
                .get("item")
                .and_then(ItemStack::read_item_stack_template);
            ItemStackSerializer::from(item.ok_or("item")?)
                .write_template_with_version(&mut out, &CURRENT_MC_VERSION)
                .map_err(|_| "item")?;
        }
        Particle::Dust => {
            out.extend(color("color")?.to_be_bytes());
            out.extend(scale()?.to_be_bytes());
        }
        Particle::DustColorTransition => {
            out.extend(color("from_color")?.to_be_bytes());
            out.extend(color("to_color")?.to_be_bytes());
            out.extend(scale()?.to_be_bytes());
        }
        Particle::EntityEffect | Particle::TintedLeaves | Particle::Flash => {
            let color = given.get("color").and_then(read_argb).ok_or("color")?;
            out.extend(color.to_be_bytes());
        }
        Particle::Effect | Particle::InstantEffect => {
            let color = given.get("color").map_or(Some(-1), read_rgb);
            out.extend(color.ok_or("color")?.to_be_bytes());
            out.extend(float("power", Some(1.0))?.to_be_bytes());
        }
        Particle::DragonBreath => out.extend(float("power", Some(1.0))?.to_be_bytes()),
        Particle::SculkCharge => out.extend(float("roll", None)?.to_be_bytes()),
        Particle::Geyser | Particle::GeyserPlume => {
            out.extend(int("water_blocks", 1)?.to_be_bytes());
        }
        Particle::GeyserBase | Particle::GeyserPoof => {
            out.extend(int("water_blocks", 1)?.to_be_bytes());
            out.extend(float("burst_impulse_base", None)?.to_be_bytes());
        }
        Particle::Shriek => {
            let delay = VarInt(int("delay", i32::MIN)?);
            out.write_var_int(&delay).map_err(|_| "delay")?;
        }
        Particle::Vibration => {
            let place = given.get("destination").and_then(read_destination);
            let ticks = VarInt(int("arrival_in_ticks", i32::MIN)?);
            let kind = VarInt(PositionSourceType::Block.to_id());
            out.write_var_int(&kind).map_err(|_| "destination")?;
            out.extend(place.ok_or("destination")?.as_long().to_be_bytes());
            out.write_var_int(&ticks).map_err(|_| "arrival_in_ticks")?;
        }
        Particle::Trail => {
            let target = given.get("target").and_then(NbtTag::extract_list);
            let target = target.filter(|target| target.len() == 3).ok_or("target")?;
            for number in target {
                let number = number.as_numeric_double().ok_or("target")?;
                out.extend(number.to_be_bytes());
            }
            out.extend(color("color")?.to_be_bytes());
            let duration = VarInt(int("duration", 1)?);
            out.write_var_int(&duration).map_err(|_| "duration")?;
        }
        Particle::CurrentDown => out.extend(float("radius", None)?.to_be_bytes()),
        Particle::BubbleColumnUp => out.extend(float("pop_chance", Some(0.0))?.to_be_bytes()),
        _ => out.extend(particle.default_options().ok_or("an option")?),
    }
    Ok(out)
}

fn check_scale(scale: f32) -> Option<f32> {
    (0.01..=4.0).contains(&scale).then_some(scale)
}

/// Channels from 0 to 1.
fn read_channels<const COUNT: usize>(tag: &NbtTag) -> Option<[u8; COUNT]> {
    let list = tag.extract_list().filter(|list| list.len() == COUNT)?;
    let mut channels = [0; COUNT];
    for (channel, given) in channels.iter_mut().zip(list) {
        *channel = (given.as_numeric_float()? * 255.0).floor() as u8;
    }
    Some(channels)
}

fn read_rgb(tag: &NbtTag) -> Option<i32> {
    tag.as_numeric_int().or_else(|| {
        let [red, green, blue] = read_channels(tag)?;
        Some(i32::from_be_bytes([255, red, green, blue]))
    })
}

fn read_argb(tag: &NbtTag) -> Option<i32> {
    tag.as_numeric_int().or_else(|| {
        let [red, green, blue, alpha] = read_channels(tag)?;
        Some(i32::from_be_bytes([alpha, red, green, blue]))
    })
}

/// The name of a block, or `{Name:…,Properties:{…}}`.
fn read_block_state(tag: &NbtTag) -> Option<BlockStateId> {
    if let Some(name) = tag.extract_string() {
        return Some(Block::from_name(name)?.default_state.id);
    }
    let state = tag.extract_compound()?;
    let block = Block::from_name(state.get_string("Name")?)?;
    let Some(properties) = state.get_compound("Properties") else {
        return Some(block.default_state.id);
    };
    let properties = properties
        .child_tags
        .iter()
        .filter_map(|(key, value)| Property::from_str_pair(key, value.extract_string()?))
        .collect::<Vec<_>>();
    Some(block.from_properties(&properties).to_state_id(block))
}

/// Like vanilla, only a block works here and not an entity.
fn read_destination(tag: &NbtTag) -> Option<BlockPos> {
    let source = tag.extract_compound()?;
    let kind = source.get_string("type")?;
    if kind.strip_prefix("minecraft:").unwrap_or(kind) != "block" {
        return None;
    }
    let place = source.get("pos")?;
    let numbers: Vec<i32> = match place.extract_int_array() {
        Some(numbers) => numbers.to_vec(),
        None => place
            .extract_list()?
            .iter()
            .map(NbtTag::as_numeric_int)
            .collect::<Option<_>>()?,
    };
    let [x, y, z] = numbers.try_into().ok()?;
    Some(BlockPos::new(x, y, z))
}

impl ParticleArgumentType {
    pub fn get<'a, S: crate::source::CommandSource>(
        context: &'a CommandContext<S>,
        name: &str,
    ) -> Result<&'a ParticleOptions, CommandSyntaxError> {
        context.get_argument::<ParticleOptions>(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::DummySource;

    fn parse(input: &str) -> Result<ParticleOptions, CommandSyntaxError> {
        let mut reader = StringReader::new(input);
        let read = ArgumentType::<DummySource>::parse(&ParticleArgumentType, &mut reader)?;
        assert_eq!(reader.remaining_part(), "", "{input}");
        Ok(read)
    }

    #[test]
    fn options_are_read_like_in_vanilla() {
        let one = 1f32.to_be_bytes();
        let red = [255, 255, 0, 0];
        for (input, options) in [
            ("flame", vec![]),
            ("dust{color:[1.0,0.0,0.0],scale:1.0}", [red, one].concat()),
            ("minecraft:dust{color:-65536,scale:1}", [red, one].concat()),
            (
                "dust_color_transition{from_color:-65536,to_color:[1,0,0],scale:1f}",
                [red, red, one].concat(),
            ),
            ("entity_effect{color:[1.0,0.0,0.0,1.0]}", red.to_vec()),
            ("effect", [[255; 4], one].concat()),
            ("sculk_charge{roll:1.0}", one.to_vec()),
            ("shriek{delay:3}", vec![3]),
            ("block{block_state:stone}", vec![1]),
            ("block{block_state:{Name:'minecraft:stone'}}", vec![1]),
        ] {
            assert_eq!(parse(input).unwrap().options, options, "{input}");
        }
        for input in [
            "dust",
            "dust{color:[1.0,0.0],scale:1.0}",
            "dust{color:1,scale:9.0}",
            "block{block_state:'no:thing'}",
            "item{item:'air'}",
            "trail{target:[1,2,3],color:1,duration:0}",
        ] {
            let error = parse(input).unwrap_err();
            assert!(error.is(&ERROR_INVALID_OPTIONS), "{input}: {error:?}");
        }
        for (input, length) in [
            (
                "vibration{destination:{type:block,pos:[I;1,2,3]},arrival_in_ticks:5}",
                10,
            ),
            ("trail{target:[1,2,3],color:1,duration:9}", 29),
        ] {
            assert_eq!(parse(input).unwrap().options.len(), length, "{input}");
        }
    }
}
