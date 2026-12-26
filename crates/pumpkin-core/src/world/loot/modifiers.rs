//! The loot functions that run other functions.
use pumpkin_util::loot_table::parser::parse_functions_with_predicates;
use pumpkin_util::random::RandomImpl;
use serde_json::Value;

use super::functions::kind;
use super::generation::{Functions, Generator, Stack};
use super::predicates::item_matches;

/// Whether this function runs or replaces other functions instead of setting data.
pub(super) fn steers_functions(function: &Value) -> bool {
    function.is_string()
        || matches!(
            kind(function),
            "sequence" | "filtered" | "discard" | "reference"
        )
}

impl<R: RandomImpl> Generator<'_, '_, R> {
    /// Runs a function from [`steers_functions`]. Its condition has already passed.
    pub(super) fn steer(&mut self, function: &Value, stack: &mut Stack) {
        if let Some(name) = function.as_str() {
            self.named_modifier(name, stack);
            return;
        }
        let next = match kind(function) {
            "discard" => {
                stack.discard();
                None
            }
            "reference" => {
                if let Some(name) = function.get("name").and_then(Value::as_str) {
                    self.named_modifier(name, stack);
                }
                None
            }
            "filtered" => {
                let passed = function
                    .get("item_filter")
                    .is_some_and(|filter| item_matches(&stack.to_item(), filter));
                if passed {
                    function.get("on_pass").or_else(|| function.get("modifier"))
                } else {
                    function.get("on_fail")
                }
            }
            _ => function.get("functions"),
        };
        if let Some(next) = next {
            self.modifier(next, stack);
        }
    }

    /// Runs an item modifier: a name, one function or a list.
    fn modifier(&mut self, modifier: &Value, stack: &mut Stack) {
        let server = self.params.world.and_then(|world| world.server.upgrade());
        let functions = parse_functions_with_predicates(modifier, &|name| match &server {
            Some(server) => server.datapack_manager.get_predicate(name),
            None => pumpkin_data::loot_table::get_loot_predicate(name).cloned(),
        });
        self.run(stack, &[Functions::Dynamic(&functions)]);
    }

    fn named_modifier(&mut self, name: &str, stack: &mut Stack) {
        let name = if name.contains(':') {
            name.to_owned()
        } else {
            format!("minecraft:{name}")
        };
        if self.modifiers.contains(&name) {
            tracing::error!(
                "Item modifiers refer to each other in a loop: {} -> {name}",
                self.modifiers.join(" -> ")
            );
            return;
        }
        let modifier = self
            .params
            .world
            .and_then(|world| world.server.upgrade())
            .and_then(|server| server.datapack_manager.get_item_modifier(&name));
        let Some(modifier) = modifier else {
            tracing::error!("Unknown item modifier \"{name}\" in a loot table");
            return;
        };
        self.modifiers.push(name);
        self.modifier(&modifier, stack);
        self.modifiers.pop();
    }
}
