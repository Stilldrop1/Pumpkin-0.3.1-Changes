//! Advancements of data packs and mods, next to those of vanilla.
use crate::advancement_data::{AdvancementNode, AdvancementTree};
use crate::{ADVANCEMENT_TREE, Advancement};
use std::sync::OnceLock;

static PUBLISHED: OnceLock<Vec<&'static Advancement>> = OnceLock::new();

/// Adds advancements to the tree. Parents have to come before their children. This works once, and
/// only before anything used the tree.
pub fn publish(advancements: Vec<Advancement>) -> bool {
    let advancements = advancements
        .into_iter()
        .map(|own| &*Box::leak(Box::new(own)));
    PUBLISHED.set(advancements.collect()).is_ok()
}

#[must_use]
pub fn is_published() -> bool {
    PUBLISHED.get().is_some()
}

/// Finds one of a pack by its full name.
#[must_use]
pub fn find(name: &str) -> Option<&'static Advancement> {
    let mut own = PUBLISHED.get()?.iter().copied();
    own.find(|own| own.id.to_string() == name)
}

/// All advancements, also those of vanilla.
pub fn all() -> impl Iterator<Item = &'static Advancement> {
    ADVANCEMENT_TREE.nodes_vector.iter().map(|node| node.value)
}

impl AdvancementTree {
    pub(crate) fn with_packs(self) -> Self {
        self.with(PUBLISHED.get().map_or(&[], Vec::as_slice))
    }

    fn with(mut self, own: &[&'static Advancement]) -> Self {
        for value in own {
            let parent = value.parent.as_ref().map(|parent| self.get_idx(parent));
            // Without its parent it has no place in the tree.
            if parent == Some(None) || self.nodes.contains_key(&value.id) {
                continue;
            }
            let parent = parent.flatten();
            let index = self.nodes_vector.len();
            self.nodes.insert(value.id.clone(), index);
            self.nodes_vector.push(AdvancementNode::new(value, parent));
            if let Some(parent) = parent {
                self.nodes_vector[parent].add_child(index);
                self.tasks.push(index);
            } else {
                self.roots.push(index);
            }
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::advancement_data::AdvancementReward;
    use pumpkin_util::identifier::Identifier;

    fn own(name: &'static str, parent: Option<Identifier>) -> &'static Advancement {
        Box::leak(Box::new(Advancement {
            id: Identifier::from_static("kit", name),
            parent,
            send_telemetry: false,
            display: None,
            reward: &AdvancementReward {
                experience: 0,
                recipes: &[],
            },
            requirements: &[],
            criteria: &[],
            criteria_definitions: &[],
        }))
    }

    #[test]
    fn packs_add_to_the_tree() {
        let kit = |name| Some(Identifier::from_static("kit", name));
        let tree = AdvancementTree::default().with(&[
            own("root", None),
            own("child", kit("root")),
            own("child", kit("root")),
            own("lost", kit("nothing")),
        ]);
        assert_eq!(tree.nodes_vector.len(), 2);
        assert_eq!((&tree.roots[..], &tree.tasks[..]), (&[0][..], &[1][..]));
        assert_eq!(tree.nodes_vector[0].children, [1]);
        assert_eq!(tree.nodes_vector[1].parent, Some(0));
    }
}
