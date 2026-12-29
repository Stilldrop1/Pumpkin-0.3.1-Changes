//! Plugin commands under a name that something else already registered.
//!
//! A Brigadier merge keeps the requirement of the node that was there first, so a plugin's own
//! permission would be lost. The plugin's command is laid over the old one instead, and taken
//! off again when the plugin unloads.

use super::attached::{AttachedNode, NodeId};
use super::detached::{CommandDetachedNode, GlobalNodeId};
use super::dispatcher::CommandDispatcher;
use super::tree::{ROOT_NODE_ID, Tree};
use super::{
    Command, CommandExecutor, CommandExecutorResult, RedirectModifier, Redirection, Requirement,
    Requirements,
};
use crate::argument_builder::{ArgumentBuilder, CommandArgumentBuilder};
use crate::context::command_context::CommandContext;
use crate::errors::error_types::DISPATCHER_UNKNOWN_COMMAND;
use crate::source::CommandSource;
use pumpkin_util::text::TextComponent;
use std::sync::Arc;

/// The prefix under which a built-in command stays reachable.
const BUILT_IN_PREFIX: &str = "minecraft:";

/// What happens when a plugin registers a name that is already in use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandConflict {
    /// Both stay usable, each with its own requirement. Where both define the same input, the
    /// plugin's version runs for everyone who may use it.
    Merge,
    /// The plugin's command takes the name.
    Replace,
    /// Nothing is registered if the name or an alias is in use.
    Refuse,
    /// The command that is there keeps the name. The plugin's command is called
    /// `<plugin>:<name>` instead, and loses the aliases that are in use.
    Keep,
}

#[derive(Clone)]
struct Layer {
    source: String,
    node: NodeId,
    conflict: CommandConflict,
}

#[derive(Clone)]
pub(super) struct Overlay {
    base: NodeId,
    layers: Vec<Layer>,
}

/// Runs the plugin's version for those who may use it, the original for the others.
struct LayeredExecutor<S: CommandSource> {
    top: Option<(Requirements<S>, Command<S>)>,
    base: Option<(Requirements<S>, Command<S>)>,
}

impl<S: CommandSource> CommandExecutor<S> for LayeredExecutor<S> {
    fn execute(&self, context: &CommandContext<S>) -> CommandExecutorResult {
        for (requirements, command) in [&self.top, &self.base].into_iter().flatten() {
            if requirements.evaluate(&context.source) {
                return command.execute(context);
            }
        }
        Err(DISPATCHER_UNKNOWN_COMMAND
            .create_without_context(TextComponent::text(context.input.clone())))
    }
}

impl<S: CommandSource> Tree<S> {
    /// Copies a node and everything below it. Redirects still point to the original nodes.
    fn copy_subtree(&mut self, id: NodeId) -> NodeId {
        let mut node = self[id].clone();
        node.owned_node_data_mut_ref().global_id = GlobalNodeId::new();
        for child in node.children_mut_ref().values_mut() {
            *child = self.copy_subtree(*child);
        }
        self.add(node)
    }

    /// Gives an alias its own copy of the nodes it redirects to, so that they can be merged.
    fn expand_redirect(&mut self, id: NodeId) {
        let node = &self[id];
        if node.forks() || !matches!(node.modifier(), RedirectModifier::KeepSource) {
            return;
        }
        let Some(target) = node.redirect().and_then(|redirect| self.resolve(redirect)) else {
            return;
        };
        if target == ROOT_NODE_ID {
            return;
        }
        let mut children = self[target].children_ref().clone();
        for child in children.values_mut() {
            *child = self.copy_subtree(*child);
        }
        let node = &mut self[id];
        *node.children_mut_ref() = children;
        node.set_redirect(None);
    }

    /// Lays `top` over `base`. Both have to be copies, as they are changed.
    fn lay_over(&mut self, base: NodeId, top: NodeId) {
        self.expand_redirect(base);
        self.expand_redirect(top);
        let base_requirements = self[base].requirements().clone();
        let top_requirements = self[top].requirements().clone();

        // What a parent demanded now has to be asked by each side's own children.
        for (parent, requirements) in [(base, &base_requirements), (top, &top_requirements)] {
            for child in self.get_children(parent) {
                self[child]
                    .owned_node_data_mut_ref()
                    .requirements
                    .0
                    .extend(requirements.0.iter().cloned());
            }
        }

        let guard = |command: &Option<Command<S>>, requirements: &Requirements<S>| {
            command
                .clone()
                .map(|command| (requirements.clone(), command))
        };
        let executor = LayeredExecutor {
            top: guard(self[top].command(), &top_requirements),
            base: guard(self[base].command(), &base_requirements),
        };
        if executor.top.is_some() || executor.base.is_some() {
            self[base].set_command(Some(Arc::new(executor)));
        }
        self[base].set_requirement(Requirements(vec![Requirement(Arc::new(move |source| {
            base_requirements.evaluate(source) || top_requirements.evaluate(source)
        }))]));

        for (name, child) in self[top].children_ref().clone() {
            match self[base].children_ref().get(&name).copied() {
                Some(existing) => self.lay_over(existing, child),
                None => {
                    self[base].children_mut_ref().insert(name, child);
                }
            }
        }
    }

    fn source_of(&self, id: NodeId) -> Option<&str> {
        match &self[id] {
            AttachedNode::Command(node) => node.meta.source.as_deref(),
            _ => None,
        }
    }

    fn redirects_to(&self, id: NodeId, target: NodeId) -> bool {
        self[id]
            .redirect()
            .and_then(|redirect| self.resolve(redirect))
            == Some(target)
    }
}

impl<S: CommandSource> CommandDispatcher<S> {
    /// Registers the command of a plugin, whose name has to be in the node's `source`.
    ///
    /// `conflict` decides about names that the server or another plugin already uses.
    ///
    /// # Errors
    ///
    /// Returns the name that is in use if `conflict` is [`CommandConflict::Refuse`].
    pub fn register_from_plugin<Str: AsRef<str>>(
        &mut self,
        node: impl Into<CommandDetachedNode<S>>,
        aliases: &[Str],
        conflict: CommandConflict,
    ) -> Result<(), String> {
        let mut node = node.into();
        let source = node.meta.source.clone();
        let is_taken = |name: &str| self.is_used_by_another(name, source.as_deref());
        let mut aliases: Vec<&str> = aliases.iter().map(AsRef::as_ref).collect();
        match conflict {
            CommandConflict::Refuse => {
                let main = std::iter::once(node.meta.literal.as_ref());
                if let Some(name) = main
                    .chain(aliases.iter().copied())
                    .find(|name| is_taken(name))
                {
                    return Err(name.to_string());
                }
            }
            CommandConflict::Keep => {
                aliases.retain(|alias| !is_taken(alias));
                if is_taken(&node.meta.literal)
                    && let Some(source) = &source
                {
                    node.meta.literal = format!("{source}:{}", node.meta.literal).into();
                }
            }
            CommandConflict::Merge | CommandConflict::Replace => {}
        }
        let description = node.meta.description.clone();
        let requirements = node.owned.requirements.clone();
        let command = node.owned.command.clone();

        let main = self.register_or_lay_over(node, conflict);
        for alias in aliases {
            let mut alias = CommandArgumentBuilder::new(alias.to_string(), description.clone())
                .overwrite_requirements(requirements.clone());
            if let Some(command) = &command {
                alias = alias.executes_arc(command.clone());
            }
            let mut alias = alias.redirect(Redirection::Local(main)).build();
            alias.meta.source.clone_from(&source);
            self.register_or_lay_over(alias, conflict);
        }
        Ok(())
    }

    /// Whether the server or a plugin other than `source` has a command with this name.
    fn is_used_by_another(&self, name: &str, source: Option<&str>) -> bool {
        let name = Self::normalize_command_name(name);
        let Some(node) = self.tree.get(&name) else {
            return false;
        };
        if let Some(overlay) = self.overlays.get(&name) {
            return !overlay
                .layers
                .iter()
                .any(|layer| Some(layer.source.as_str()) == source);
        }
        !self.inactive_plugin_commands.contains(&name) && self.tree.source_of(node.into()) != source
    }

    fn register_or_lay_over(
        &mut self,
        mut node: CommandDetachedNode<S>,
        conflict: CommandConflict,
    ) -> NodeId {
        let name = Self::normalize_command_name(&node.meta.literal);
        let Some(source) = node.meta.source.clone() else {
            return self.register(node).into();
        };
        let Some(existing) = self.tree.get(&name).map(NodeId::from) else {
            return self.register(node).into();
        };
        if !self.overlays.contains_key(&name) {
            if self.tree.source_of(existing) == Some(&source) {
                return self.register(node).into();
            }
            if self.inactive_plugin_commands.contains(&name) {
                // Left behind by a plugin that is gone.
                self.tree.unlink_command(&name);
                return self.register(node).into();
            }
        }

        node.meta.literal = name.clone().into();
        node.meta.literal_lowercase.clone_from(&name);
        let node = self.tree.attach(node.into());
        let overlay = self
            .overlays
            .entry(name.clone())
            .or_insert_with(|| Overlay {
                base: existing,
                layers: Vec::new(),
            });
        let node = if let Some(layer) = overlay
            .layers
            .iter_mut()
            .find(|layer| layer.source == source)
        {
            layer.conflict = conflict;
            self.tree.merge_attached(layer.node, node);
            layer.node
        } else {
            overlay.layers.push(Layer {
                source,
                node,
                conflict,
            });
            node
        };
        self.rebuild_overlay(&name);
        node
    }

    /// Puts the command that results from all layers under `name`.
    fn rebuild_overlay(&mut self, name: &str) {
        let Some(overlay) = self.overlays.get(name).cloned() else {
            return;
        };
        let mut current = overlay.base;
        for layer in &overlay.layers {
            current = match layer.conflict {
                CommandConflict::Replace => layer.node,
                CommandConflict::Merge | CommandConflict::Refuse | CommandConflict::Keep => {
                    let base = self.tree.copy_subtree(current);
                    let top = self.tree.copy_subtree(layer.node);
                    self.tree.lay_over(base, top);
                    base
                }
            };
        }
        self.tree.link_command(name, current);

        let built_in_name = format!("{BUILT_IN_PREFIX}{name}");
        if overlay.layers.is_empty() {
            self.overlays.remove(name);
            self.tree.unlink_command(&built_in_name);
        } else if self.tree.source_of(overlay.base).is_none()
            && self.tree.get(&built_in_name).is_none()
        {
            let mut built_in = self.tree[overlay.base].clone();
            built_in.owned_node_data_mut_ref().global_id = GlobalNodeId::new();
            if let AttachedNode::Command(node) = &mut built_in {
                node.meta.literal = built_in_name.clone().into();
                node.meta.literal_lowercase.clone_from(&built_in_name);
            }
            let built_in = self.tree.add(built_in);
            self.tree.link_command(&built_in_name, built_in);
        }
    }

    /// Takes the layers of a plugin off, all of them or those under the given names.
    pub(super) fn remove_layers(&mut self, source: &str, names: Option<&[String]>) {
        let affected: Vec<String> = self
            .overlays
            .keys()
            .filter(|name| names.is_none_or(|names| names.contains(name)))
            .cloned()
            .collect();
        for name in affected {
            let Some(overlay) = self.overlays.get_mut(&name) else {
                continue;
            };
            overlay.layers.retain(|layer| layer.source != source);
            // With the command below gone, the first one above it takes its place.
            if self.tree.source_of(overlay.base) == Some(source) && !overlay.layers.is_empty() {
                overlay.base = overlay.layers.remove(0).node;
            }
            self.rebuild_overlay(&name);
        }
    }

    /// Unregisters a command of a plugin with its aliases. What it was laid over comes back.
    ///
    /// For a name the plugin did not lay over another command, this makes the command itself
    /// unavailable.
    pub fn unregister_from_plugin(&mut self, source: &str, name: &str) {
        let name = Self::normalize_command_name(name);
        let Some(layer) = self.overlays.get(&name).and_then(|overlay| {
            overlay
                .layers
                .iter()
                .find(|layer| layer.source == source)
                .map(|layer| layer.node)
        }) else {
            self.deactivate_plugin_command_and_aliases(&name);
            return;
        };

        let mut laid_over: Vec<String> = self
            .overlays
            .iter()
            .filter(|(_, overlay)| {
                overlay.layers.iter().any(|other| {
                    other.source == source && self.tree.redirects_to(other.node, layer)
                })
            })
            .map(|(name, _)| name.clone())
            .collect();
        laid_over.push(name);
        let free_aliases: Vec<String> = self
            .tree
            .get_children(ROOT_NODE_ID)
            .into_iter()
            .filter(|child| self.tree.redirects_to(*child, layer))
            .map(|child| self.tree[child].name())
            .filter(|name| !laid_over.contains(name))
            .collect();

        self.remove_layers(source, Some(&laid_over));
        for alias in free_aliases {
            self.deactivate_plugin_command(alias);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::argument_builder::{command, literal};
    use crate::source::DummySource;

    fn dispatcher_with_time() -> CommandDispatcher<DummySource> {
        let mut dispatcher = CommandDispatcher::new();
        dispatcher.register(
            command("time", "Built in")
                .requires(|_: &DummySource| false)
                .then(literal("set").executes(|_: &CommandContext<DummySource>| Ok(1))),
        );
        dispatcher
    }

    fn plugin_time(source: &str, result: i32) -> CommandDetachedNode<DummySource> {
        let mut node = command("time", "Plugin")
            .requires(|_: &DummySource| true)
            .executes(move |_: &CommandContext<DummySource>| Ok(result))
            .then(literal("mine").executes(move |_: &CommandContext<DummySource>| Ok(result)))
            .build();
        node.meta.source = Some(source.to_string());
        node
    }

    #[test]
    fn merge_keeps_each_sides_requirement() -> Result<(), String> {
        let mut dispatcher = dispatcher_with_time();
        dispatcher.register_from_plugin(plugin_time("a", 7), &["etime"], CommandConflict::Merge)?;

        for input in ["time", "time mine", "etime", "etime mine"] {
            assert_eq!(
                dispatcher.execute_input(input, &DummySource::dummy()).ok(),
                Some(7),
                "{input}"
            );
        }
        // The plugin's permission does not open the built-in part.
        assert!(
            dispatcher
                .execute_input("time set", &DummySource::dummy())
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn replaced_command_keeps_its_prefix_and_comes_back() -> Result<(), String> {
        let mut dispatcher = CommandDispatcher::new();
        dispatcher.register(
            command("time", "Built in")
                .executes(|_: &CommandContext<DummySource>| Ok(1))
                .then(literal("set").executes(|_: &CommandContext<DummySource>| Ok(2))),
        );
        let run = |dispatcher: &CommandDispatcher<DummySource>, input: &str| {
            dispatcher.execute_input(input, &DummySource::dummy()).ok()
        };

        dispatcher.register_from_plugin(plugin_time("a", 7), &["t"], CommandConflict::Replace)?;
        dispatcher.register_from_plugin(plugin_time("b", 8), &[""; 0], CommandConflict::Merge)?;
        assert_eq!(run(&dispatcher, "time"), Some(8));
        assert_eq!(run(&dispatcher, "t"), Some(7));
        assert_eq!(run(&dispatcher, "time set"), None);
        assert_eq!(run(&dispatcher, "minecraft:time set"), Some(2));

        dispatcher.deactivate_commands_from_source("a");
        assert!(dispatcher.is_disabled("t"));
        assert_eq!(run(&dispatcher, "time"), Some(8));
        assert_eq!(run(&dispatcher, "time set"), Some(2));

        dispatcher.unregister_from_plugin("b", "time");
        assert_eq!(run(&dispatcher, "time"), Some(1));
        assert_eq!(run(&dispatcher, "minecraft:time"), None);
        Ok(())
    }

    #[test]
    fn a_taken_name_can_be_refused_or_kept() -> Result<(), String> {
        let mut dispatcher = CommandDispatcher::new();
        dispatcher.register(
            command("time", "Built in").executes(|_: &CommandContext<DummySource>| Ok(1)),
        );
        let run = |dispatcher: &CommandDispatcher<DummySource>, input: &str| {
            dispatcher.execute_input(input, &DummySource::dummy()).ok()
        };

        assert_eq!(
            dispatcher.register_from_plugin(plugin_time("a", 7), &["t"], CommandConflict::Refuse),
            Err("time".to_string())
        );
        assert_eq!(run(&dispatcher, "t"), None);

        dispatcher.register_from_plugin(plugin_time("a", 7), &["t"], CommandConflict::Keep)?;
        assert_eq!(run(&dispatcher, "time"), Some(1));
        assert_eq!(run(&dispatcher, "a:time"), Some(7));
        assert_eq!(run(&dispatcher, "t"), Some(7));
        Ok(())
    }
}
