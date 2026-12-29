//! Writes the data files of the example mod `press` of `pumpkin-mod-sdk`. Run it again after a
//! change with `cargo run -p pumpkin-mod-data --example press`.
use pumpkin_mod_data::{DataError, Entry, Ingredient, ModData, Recipe};
use serde_json::json;
use std::path::Path;

fn main() -> Result<(), DataError> {
    let mut data = ModData::default();
    let key = &[
        ('i', Ingredient::Item("minecraft:iron_block")),
        ('p', Ingredient::Item("minecraft:piston")),
    ];
    let rows = &["i", "p", "i"];
    data.recipe(
        "press:press",
        Recipe::Shaped { rows, key },
        "press:press",
        1,
    )?;
    let pressing = json!({
        "ingredients": ["minecraft:iron_ingot"],
        "result": { "id": "press:iron_plate", "count": 2 },
    });
    data.own_recipe("press:pressing/iron_plate", "press:pressing", pressing)?;
    data.drops_itself("press:press")?;
    let press = [Entry::One("press:press")];
    data.tag("block", "minecraft:mineable/pickaxe", false, &press)?;
    let folder =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../pumpkin-mod-sdk/examples/press/data");
    data.write(&folder).map(drop)
}
