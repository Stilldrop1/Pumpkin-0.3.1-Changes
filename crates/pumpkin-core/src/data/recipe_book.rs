use std::collections::BTreeSet;

use bytes::Bytes;
use pumpkin_nbt::{compound::NbtCompound, tag::NbtTag};
use pumpkin_protocol::codec::recipe::DynamicRecipe;
use pumpkin_protocol::java::client::play::{CRecipeBookSettings, ChosenRecipes, recipe_displays};

use crate::net::java::JavaClient;

/// The saved names of each book type, in the order of vanilla `RecipeBookType`.
const KEYS: [(&str, &str); 4] = [
    ("isGuiOpen", "isFilteringCraftable"),
    ("isFurnaceGuiOpen", "isFurnaceFilteringCraftable"),
    (
        "isBlastingFurnaceGuiOpen",
        "isBlastingFurnaceFilteringCraftable",
    ),
    ("isSmokerGuiOpen", "isSmokerFilteringCraftable"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct TypeSettings {
    open: bool,
    filtering: bool,
}

/// Vanilla `RecipeBookSettings`: whether each recipe book is open and shows only
/// what the player can craft.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RecipeBookSettings([TypeSettings; 4]);

impl RecipeBookSettings {
    /// Returns the settings with one book changed. An unknown book changes nothing.
    #[must_use]
    pub fn with(mut self, book_type: i32, open: bool, filtering: bool) -> Self {
        if let Some(settings) = usize::try_from(book_type)
            .ok()
            .and_then(|book_type| self.0.get_mut(book_type))
        {
            *settings = TypeSettings { open, filtering };
        }
        self
    }

    pub fn write_nbt(&self, book: &mut NbtCompound) {
        for (settings, (open, filtering)) in self.0.iter().zip(KEYS) {
            book.put_bool(open, settings.open);
            book.put_bool(filtering, settings.filtering);
        }
    }

    #[must_use]
    pub fn read_nbt(book: &NbtCompound) -> Self {
        Self(KEYS.map(|(open, filtering)| TypeSettings {
            open: book.get_bool(open).unwrap_or(false),
            filtering: book.get_bool(filtering).unwrap_or(false),
        }))
    }

    #[must_use]
    pub const fn to_packet(self) -> CRecipeBookSettings {
        let [crafting, furnace, blast_furnace, smoker] = self.0;
        CRecipeBookSettings {
            crafting_open: crafting.open,
            crafting_filtering: crafting.filtering,
            furnace_open: furnace.open,
            furnace_filtering: furnace.filtering,
            blast_furnace_open: blast_furnace.open,
            blast_furnace_filtering: blast_furnace.filtering,
            smoker_open: smoker.open,
            smoker_filtering: smoker.filtering,
        }
    }
}

const TAKEN: &str = "pumpkin:taken";
const UNSEEN: &str = "toBeDisplayed";

/// The recipes of a player's book. Recipes aren't unlocked by advancements yet, so a
/// player knows every recipe that wasn't taken away.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecipeBook {
    taken: BTreeSet<String>,
    unseen: BTreeSet<String>,
}

impl RecipeBook {
    /// Adds the recipes and returns the ones the player didn't know.
    pub fn give<'a>(&mut self, names: &BTreeSet<&'a str>) -> BTreeSet<&'a str> {
        let new: BTreeSet<&str> = names
            .iter()
            .copied()
            .filter(|name| self.taken.remove(*name))
            .collect();
        self.unseen.extend(new.iter().map(ToString::to_string));
        new
    }

    /// Takes the recipes away and returns the ones the player knew.
    pub fn take<'a>(&mut self, names: &BTreeSet<&'a str>) -> BTreeSet<&'a str> {
        let known: BTreeSet<&str> = names
            .iter()
            .copied()
            .filter(|name| self.taken.insert(name.to_string()))
            .collect();
        for name in &known {
            self.unseen.remove(*name);
        }
        known
    }

    /// The player looked at the recipe with this display id.
    pub fn seen(&mut self, display_id: i32, dynamic_recipes: &[DynamicRecipe]) {
        if self.unseen.is_empty() {
            return;
        }
        if let Some((_, name)) =
            recipe_displays(dynamic_recipes).find(|(other, _)| *other == display_id)
        {
            self.unseen.remove(name);
        }
    }

    /// The packet that replaces the client's book with this one, without recipes that were
    /// removed or replaced.
    #[must_use]
    pub fn encode(
        &self,
        dynamic_recipes: &[DynamicRecipe],
        hidden: &std::collections::HashSet<String>,
        client: &JavaClient,
    ) -> Option<Bytes> {
        client
            .serialize_packet(&ChosenRecipes {
                replace: true,
                dynamic_recipes,
                shown: &|name| !self.taken.contains(name) && !hidden.contains(name),
                highlighted: &|name| self.unseen.contains(name),
            })
            .ok()
    }

    pub fn write_nbt(&self, book: &mut NbtCompound) {
        for (key, names) in [(TAKEN, &self.taken), (UNSEEN, &self.unseen)] {
            let names = names
                .iter()
                .map(|name| NbtTag::String(name.as_str().into()));
            book.put_list(key, names.collect());
        }
    }

    #[must_use]
    pub fn read_nbt(book: &NbtCompound) -> Self {
        let names = |key| {
            book.get_list(key)
                .into_iter()
                .flatten()
                .filter_map(|name| name.extract_string().map(ToString::to_string))
                .collect()
        };
        Self {
            taken: names(TAKEN),
            unseen: names(UNSEEN),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::entity::{NBTStorage, ai::test_support::java_sound_recipient};
    use crate::{net::ClientPlatform, test_support::TestServer};
    use pumpkin_data::dimension::Dimension;
    use pumpkin_nbt::compound::NbtCompound;
    use pumpkin_protocol::{
        codec::var_int::VarInt,
        java::client::play::recipe_displays,
        java::server::play::{SRecipeBookChangeSettings, SRecipeBookSeenRecipe},
    };
    use std::collections::BTreeSet;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn open_recipe_books_are_back_after_saving_and_loading()
    -> Result<(), Box<dyn std::error::Error>> {
        let server = TestServer::new();
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "Reader").unwrap();
        let ClientPlatform::Java(client) = player.client.as_ref() else {
            return Err("not a Java player".into());
        };
        for (book_type, is_open, is_filtering) in
            [(0, true, false), (2, true, true), (9, true, true)]
        {
            client.handle_recipe_book_change_settings(
                &server,
                &player,
                &SRecipeBookChangeSettings {
                    book_type: VarInt(book_type),
                    is_open,
                    is_filtering,
                },
            );
        }
        let mut saved = NbtCompound::new();
        player.write_nbt(&mut saved);
        let book = saved.get_compound("recipeBook").unwrap();
        assert_eq!(book.get_bool("isGuiOpen"), Some(true));

        let (rejoined, _peer) = java_sound_recipient(&server, &world, "Reader").unwrap();
        rejoined.read_nbt_non_mut(&saved);
        let packet = rejoined.recipe_book_settings.load().to_packet();
        assert!(packet.crafting_open && !packet.crafting_filtering);
        assert!(packet.blast_furnace_open && packet.blast_furnace_filtering);
        assert!(!packet.furnace_open && !packet.smoker_open);
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn taken_and_unseen_recipes_are_back_after_saving_and_loading()
    -> Result<(), Box<dyn std::error::Error>> {
        const CAKE: &str = "minecraft:cake";
        const BREAD: &str = "minecraft:bread";
        const CHEST: &str = "minecraft:chest";
        let server = TestServer::new();
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "Reader").unwrap();
        let ClientPlatform::Java(client) = player.client.as_ref() else {
            return Err("not a Java player".into());
        };
        let id = |name| recipe_displays(&[]).find(|(_, other)| *other == name);

        let mut book = player.recipe_book.lock().unwrap();
        assert!(book.give(&BTreeSet::from([CAKE])).is_empty());
        assert_eq!(book.take(&BTreeSet::from([CAKE, BREAD, CHEST])).len(), 3);
        assert_eq!(book.give(&BTreeSet::from([CAKE, BREAD])).len(), 2);
        drop(book);
        let (display_id, _) = id(CAKE).ok_or("no cake")?;
        client.handle_recipe_book_seen_recipe(
            &server,
            &player,
            &SRecipeBookSeenRecipe {
                recipe_display_id: VarInt(display_id),
            },
        );

        let mut saved = NbtCompound::new();
        player.write_nbt(&mut saved);
        let (rejoined, _peer) = java_sound_recipient(&server, &world, "Reader").unwrap();
        rejoined.read_nbt_non_mut(&saved);
        let book = rejoined.recipe_book.lock().unwrap().clone();
        assert_eq!(book.taken, BTreeSet::from([CHEST.to_string()]));
        assert_eq!(book.unseen, BTreeSet::from([BREAD.to_string()]));
        Ok(())
    }
}
