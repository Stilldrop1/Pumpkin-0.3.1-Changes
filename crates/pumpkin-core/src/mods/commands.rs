//! The commands of mods.
use super::fields::{Input, Value};
use crate::command::argument_builder::{ArgumentBuilder, argument, command, literal};
use crate::command::argument_types::coordinates::block_pos::BlockPosArgumentType;
use crate::command::argument_types::core::{
    bool::BoolArgumentType, double::DoubleArgumentType, long::LongArgumentType,
    string::StringArgumentType,
};
use crate::command::argument_types::entity::EntityArgumentType;
use crate::command::errors::command_syntax_error::CommandSyntaxError;
use crate::command::errors::error_types::LiteralCommandErrorType;
use crate::command::node::detached::DetachedNode;
use crate::command::{CommandContext, CommandDispatcher, CommandExecutor, CommandExecutorResult};
use pumpkin_util::PermissionLvl;
use pumpkin_util::permission::{Permission, PermissionDefault, PermissionRegistry};
use pumpkin_util::text::TextComponent;
use uuid::Uuid;

const FAILED: LiteralCommandErrorType =
    LiteralCommandErrorType::new("The mod of this command is not running");

/// A command of a mod. It is there as `mod:path`, and as `path` if that is not taken.
pub struct ModCommand {
    pub name: String,
    pub description: String,
    pub level: PermissionLvl,
    /// The ways to write what comes after the name.
    pub forms: Vec<Vec<Part>>,
}

#[derive(Clone, PartialEq)]
pub enum Part {
    Fixed(String),
    Argument { name: String, kind: Kind },
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Word,
    Text,
    Flag,
    Integer { min: i64, max: i64 },
    Number { min: f64, max: f64 },
    Block,
    Entities,
    Players,
}

/// Adds a command, with a permission of the same name such as `kit:command.give`.
pub fn register(
    dispatcher: &mut CommandDispatcher,
    registry: &PermissionRegistry,
    declared: &ModCommand,
) {
    let (owner, path) = declared
        .name
        .split_once(':')
        .unwrap_or(("", &declared.name));
    let permission = format!("{owner}:command.{path}");
    let default = match declared.level {
        PermissionLvl::Zero => PermissionDefault::Allow,
        level => PermissionDefault::Op(level),
    };
    // It is only there already if two servers share the list.
    let _ =
        registry.register_permission(Permission::new(&permission, &declared.description, default));

    let forms: Vec<_> = declared
        .forms
        .iter()
        .enumerate()
        .map(|(index, form)| (index as u32, form.as_slice()))
        .collect();
    let run = |form: u32, before: &[Part]| Run {
        name: declared.name.clone(),
        form,
        arguments: arguments(before),
    };
    let taken = dispatcher.has_command(path);
    let short = (!taken).then_some(path);
    for word in [Some(declared.name.as_str()), short].into_iter().flatten() {
        let mut node =
            command(word.to_owned(), declared.description.clone()).requires(permission.clone());
        if let Some((index, _)) = forms.iter().find(|(_, form)| form.is_empty()) {
            node = node.executes(run(*index, &[]));
        }
        for child in children(&forms, &mut Vec::new(), &run) {
            node = node.then(child);
        }
        dispatcher.register(node);
    }
}

fn arguments(parts: &[Part]) -> Vec<(String, Kind)> {
    parts
        .iter()
        .filter_map(|part| match part {
            Part::Fixed(_) => None,
            Part::Argument { name, kind } => Some((name.clone(), *kind)),
        })
        .collect()
}

/// The nodes for what can come next. `before` is what came so far.
fn children(
    forms: &[(u32, &[Part])],
    before: &mut Vec<Part>,
    run: &impl Fn(u32, &[Part]) -> Run,
) -> Vec<DetachedNode> {
    let mut nodes = Vec::new();
    let mut seen: Vec<&Part> = Vec::new();
    for (_, form) in forms {
        let Some(part) = form.first().filter(|part| !seen.contains(part)) else {
            continue;
        };
        seen.push(part);
        let rest: Vec<_> = forms
            .iter()
            .filter(|(_, form)| form.first() == Some(part))
            .map(|(index, form)| (*index, &form[1..]))
            .collect();
        before.push(part.clone());
        let end = rest.iter().find(|(_, rest)| rest.is_empty());
        let end = end.map(|(index, _)| run(*index, before));
        let next = children(&rest, before, run);
        before.pop();
        nodes.push(match part {
            Part::Fixed(word) => finish(literal(word.clone()), end, next).into(),
            Part::Argument { name, kind } => finish(fill_in(name, *kind), end, next).into(),
        });
    }
    nodes
}

fn finish<B: ArgumentBuilder>(mut node: B, end: Option<Run>, next: Vec<DetachedNode>) -> B {
    if let Some(end) = end {
        node = node.executes(end);
    }
    next.into_iter().fold(node, B::then)
}

fn fill_in(name: &str, kind: Kind) -> crate::command::argument_builder::RequiredArgumentBuilder {
    let name = name.to_owned();
    match kind {
        Kind::Word => argument(name, StringArgumentType::SingleWord),
        Kind::Text => argument(name, StringArgumentType::GreedyPhrase),
        Kind::Flag => argument(name, BoolArgumentType),
        Kind::Integer { min, max } => argument(name, LongArgumentType::new(min, max)),
        Kind::Number { min, max } => argument(name, DoubleArgumentType::new(min, max)),
        Kind::Block => argument(name, BlockPosArgumentType),
        Kind::Entities => argument(name, EntityArgumentType::Entities),
        Kind::Players => argument(name, EntityArgumentType::Players),
    }
}

struct Run {
    name: String,
    /// Which of the forms was written.
    form: u32,
    arguments: Vec<(String, Kind)>,
}

impl Run {
    /// The form, the name of who asks, the entity, the world and the place, then the arguments.
    fn request(&self, context: &CommandContext) -> Result<Vec<u8>, CommandSyntaxError> {
        let source = &context.source;
        let mut out = Vec::new();
        Value::write(&self.form, &mut out);
        Value::write(&source.name, &mut out);
        let entity = source.entity.as_ref();
        let entity = entity.map(|entity| entity.get_entity().entity_uuid);
        Value::write(&entity, &mut out);
        let world = source.world.as_ref();
        let world = world.map(|world| world.dimension.minecraft_name.to_owned());
        Value::write(&world, &mut out);
        Value::write(&source.position, &mut out);
        for (name, kind) in &self.arguments {
            match kind {
                Kind::Word | Kind::Text => {
                    let text = StringArgumentType::get(context, name)?;
                    Value::write(&text.to_owned(), &mut out);
                }
                Kind::Flag => Value::write(context.get_argument::<bool>(name)?, &mut out),
                Kind::Integer { .. } => {
                    Value::write(context.get_argument::<i64>(name)?, &mut out);
                }
                Kind::Number { .. } => {
                    Value::write(context.get_argument::<f64>(name)?, &mut out);
                }
                Kind::Block => {
                    let place = BlockPosArgumentType::get_block_pos(context, name)?;
                    Value::write(&place, &mut out);
                }
                Kind::Entities => {
                    let found = EntityArgumentType::get_entities(context, name)?;
                    let ids = found.iter().map(|entity| entity.get_entity().entity_uuid);
                    Value::write(&ids.collect::<Vec<Uuid>>(), &mut out);
                }
                Kind::Players => {
                    let found = EntityArgumentType::get_players(context, name)?;
                    let ids = found.iter().map(|player| player.gameprofile.id);
                    Value::write(&ids.collect::<Vec<Uuid>>(), &mut out);
                }
            }
        }
        Ok(out)
    }
}

impl CommandExecutor for Run {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let request = self.request(context)?;
        let mods = context.source.server.as_ref();
        let mods = mods.and_then(|server| server.mods.as_ref());
        let reply = mods.and_then(|mods| mods.run_command(&self.name, &request));
        let Some(reply) = reply else {
            return Err(FAILED.create_without_context());
        };
        let (worked, result, text) =
            read_reply(&reply).ok_or_else(|| FAILED.create_without_context())?;
        match text {
            Some(text) if worked => context.source.send_feedback(text, false),
            Some(text) => return Err(CommandSyntaxError::create_without_context(&FAILED, text)),
            None if worked => {}
            None => return Err(FAILED.create_without_context()),
        }
        Ok(result)
    }
}

/// Whether it worked, the result, and a text for who asked. Without a reply it worked.
fn read_reply(reply: &[u8]) -> Option<(bool, i32, Option<TextComponent>)> {
    if reply.is_empty() {
        return Some((true, 1, None));
    }
    let mut input = Input(reply);
    let read = (
        Value::read(&mut input)?,
        Value::read(&mut input)?,
        Value::read(&mut input)?,
    );
    input.0.is_empty().then_some(read)
}

#[cfg(test)]
mod tests {
    use super::{Kind, ModCommand, Part, read_reply, register};
    use crate::command::CommandDispatcher;
    use crate::command::context::command_source::CommandSource;
    use pumpkin_util::PermissionLvl;
    use pumpkin_util::permission::PermissionRegistry;

    #[test]
    fn the_forms_of_a_command_are_understood() {
        let count = Part::Argument {
            name: "count".into(),
            kind: Kind::Integer { min: 1, max: 9 },
        };
        let fixed = |word: &str| Part::Fixed(word.into());
        let forms = vec![
            vec![],
            vec![fixed("give"), count.clone()],
            vec![fixed("give"), count, fixed("now")],
            vec![fixed("list")],
        ];
        let mut dispatcher = CommandDispatcher::new();
        let registry = PermissionRegistry::new();
        for name in ["kit:tool", "bells:tool"] {
            let declared = ModCommand {
                name: name.into(),
                description: String::new(),
                level: PermissionLvl::Zero,
                forms: forms.clone(),
            };
            register(&mut dispatcher, &registry, &declared);
        }
        let source = CommandSource::dummy();
        // Without a server the mod does not run, which only shows after the words were understood.
        let run = |input: &str| {
            let error = dispatcher.execute_input(input, &source).unwrap_err();
            error.message.get_text() == super::FAILED.literal
        };
        for input in [
            "tool",
            "kit:tool give 3",
            "bells:tool give 3 now",
            "tool list",
        ] {
            assert!(run(input), "{input}");
        }
        for input in [
            "tool give",
            "tool give 10",
            "tool give 3 later",
            "kit:other",
        ] {
            assert!(!run(input), "{input}");
        }
    }

    #[test]
    fn a_reply_is_whole_or_not_used() {
        assert!(matches!(read_reply(&[]), Some((true, 1, None))));
        assert!(matches!(
            read_reply(&[0, 0, 0, 0, 7, 0]),
            Some((false, 7, None))
        ));
        assert!(read_reply(&[1, 0, 0, 0, 7]).is_none());
        assert!(read_reply(&[1, 0, 0, 0, 7, 0, 0]).is_none());
    }
}
