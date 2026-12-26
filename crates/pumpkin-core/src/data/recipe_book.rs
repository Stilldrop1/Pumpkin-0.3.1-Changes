use pumpkin_nbt::compound::NbtCompound;
use pumpkin_protocol::java::client::play::CRecipeBookSettings;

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

#[cfg(test)]
mod tests {
    use crate::entity::{NBTStorage, ai::test_support::java_sound_recipient};
    use crate::{net::ClientPlatform, test_support::TestServer};
    use pumpkin_data::dimension::Dimension;
    use pumpkin_nbt::compound::NbtCompound;
    use pumpkin_protocol::{codec::var_int::VarInt, java::server::play::SRecipeBookChangeSettings};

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
}
