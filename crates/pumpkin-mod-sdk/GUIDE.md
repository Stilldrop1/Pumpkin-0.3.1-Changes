# Writing mods

A mod is WebAssembly code and data files in one ZIP file. It adds blocks, items, mobs, effects and recipes, and it runs code when something happens. This guide shows how to make one, and `HOWTO.md` has short answers and explains the errors. The documentation of the kit has the rest, and `cargo doc -p pumpkin-mod-sdk --open` shows it.

Write a plugin instead if nothing new has to exist in the game, as plugins can be loaded and unloaded while the server runs.

## Start

1. Install the target once with `rustup target add wasm32-wasip2`.
2. Copy the folder `template` and change every `my_mod` in it to the id of your mod. An id has 2 to 64 of the signs `a-z`, `0-9` and `_`, and starts with a letter.
3. Build it in that folder with `cargo build --release --target wasm32-wasip2`.
4. Make the package with `pumpkin-mod-tools pack my_mod my_mod.zip`, and look for mistakes with `pumpkin-mod-tools check my_mod.zip`. The tool is in `tools/pumpkin-mod-tools`.
5. Put the ZIP file into the folder `mods` of the server and start it. `/my_mod:hello` should answer.

`examples/counter` listens to an event and saves numbers. `examples/press` is a machine with a block, a screen and recipes.

## `mod.toml`

```toml
format = 2
id = "lamps"
version = "1.2.0"
host_api = "^0.2"
client_requirement = "declarative-content"

[modules.server]
path = "server.wasm"
world = "pumpkin:mod/server@0.2.0"

[content]
data_roots = ["data"]
asset_roots = ["assets"]

[dependencies.paint]
version = "^2.0"
kind = "optional"

[permissions]
"pumpkin:change_world" = "required"
```

`client_requirement` says who can join:

| Value | Who can join |
|---|---|
| `server-only` | Everyone. The mod adds nothing that a client has to know. |
| `declarative-content` | Clients that can show content of mods, such as new blocks. |
| `required-client-module` | Clients with the client half of this mod. |

The `kind` of a dependency is `required`, `optional`, `incompatible` or `discouraged`. A dependency loads first, unless its `ordering` is `"before"`.

`pack` fills in the checksum of the files, so there is no `digest` in this file.

## Permissions

A mod can always read the game, answer events and use its own blocks and data. It needs a permission for the rest:

| Permission | For |
|---|---|
| `pumpkin:change_world` | Blocks, sounds, loot and features |
| `pumpkin:change_entities` | New entities, damage, effects and movement |
| `pumpkin:change_players` | The same for players, and their screens, experience and texts |
| `pumpkin:hold_areas` | Keeping chunks loaded |
| `pumpkin:explode` | Explosions |
| `pumpkin:run_commands` | Commands, with the rights of a data pack function |

The server asks its owner for each of them in the console, and asks again when the files of the mod changed. The owner can also allow them in the configuration, which is needed for a server without a console. Without a `required` one, the server does not start and says so. Without an `optional` one, only the call fails with `Status::Denied`.

```toml
[mods.permissions]
lamps = ["pumpkin:change_world"]
```

## Mods and plugins together

Both can run on one server. A plugin calls a mod with a command that the mod declared, and a mod calls a plugin with `Changes::command`. Both hear the events of plugins: plugins decide first, then mods.

## The code

The code implements `Mod`. `declare` runs once at the start and says what the mod adds. The other functions run when something happens, and get the name that the mod declared:

| Function | Runs when |
|---|---|
| `on_event` | Something happened that nobody can change |
| `on_question` | Something is about to happen. Read it with `event::answer` |
| `on_hook` | Something happens to a block, item, mob, effect, menu or channel of the mod |
| `on_command` | Someone uses a command |
| `on_task` | A planned task is due |
| `on_call` | Another mod calls a function |

A function that returns an error is ignored, but what it already did stays. A mod that panics, takes too long or answers nonsense is stopped until the server starts again, and the log says why. If one mod says yes to a question and another says no, it is a no. Keep what matters with `save`, as the memory of the mod is empty after a restart.

Looking at a creaking, which makes it stop, asks the question `Staring`, the same as looking at an enderman. Change `stares` to decide yourself whether the look counts.

These modules ask the server for things:

| Module | For |
|---|---|
| `server` | Reading blocks, entities, names, data maps and recipes |
| `changes` | Changing the world, entities and players in the next tick |
| `stores` | Items, fluids and power in blocks, entities and items, and screens for them |
| `save` | Data that is saved with a world, chunk, block entity or entity |
| `tasks` | Doing something later, also after a restart |
| `mods` | Settings, lists and functions of other mods |

The number of a block state can be another one after a restart. Save the name and the properties of a block, and get the number with `server::state`.

## Blocks, items, mobs and effects

They are described with JSON. `like` names a vanilla thing, and what is not said is as there.

```rust
declare::block(
    "lamps:lamp",
    r#"{
        "like": "glass",
        "properties": {"lit": ["false", "true"]},
        "hardness": 0.5,
        "hooks": ["use"],
        "states": [{"when": {"lit": "true"}, "light": 15}]
    }"#,
)?;
declare::item("lamps:bulb", r#"{"like": "stick", "components": "{max_stack_size:16}"}"#)?;
declare::mob("lamps:moth", r#"{"like": "bat", "attributes": {"max_health": 4}}"#)?;
declare::effect("lamps:glow", r#"{"category": "beneficial", "color": 16744448}"#)?;
```

These parts are the ones used most. The files in `crates/pumpkin/src/mod_content` have all of them with an explanation.

| Thing | Parts |
|---|---|
| Block | `like`, `inherit`, `properties`, `hardness`, `blast_resistance`, `slipperiness`, `flammable`, `push`, `sticky`, `needs_support`, `scaffolding`, `random_ticks`, `no_item`, `states`, `hooks`, `stores`, `fluid` |
| Item | `like`, `components`, `abilities`, `mending`, `combine`, `grindstone`, `throwing`, `lifetime`, `enchantments`, `use_animation`, `recipe_tab`, `hooks`, `stores` |
| Mob | `like`, `group`, `size`, `attributes`, `fire_immune`, `experience`, `without`, `spawns`, `stores`, `hooks`, `every`, `parts`, `rider_stands`, `rider_can_click` |
| Effect | `category`, `color`, `modifiers`, `sound`, `immune`, `every`, `hooks` |

A block can take several fluids with a state for each: `"properties": {"level": ["0", "1", "2"]}` and `"states": [{"when": {"level": "1"}, "fluid": "minecraft:water"}, {"when": {"level": "2"}, "fluid": "lamps:oil"}]`. Buckets fill and empty it, and the fluid flows out of it like out of a waterlogged block.

`hooks` are the names in the documentation of `hook::BlockEvent`, `hook::ItemEvent` and `hook::MobEvent`, and `effect_start`, `effect_tick` and `effect_end`. The code only runs for those that are listed.

The server adds four attributes for mods, which items, effects and mobs can use like those of vanilla: `pumpkin:swim_speed` (usually 1), `pumpkin:nametag_distance` (64), `pumpkin:creative_flight` and `pumpkin:gliding` (0, and above that it works).

`declare::rarity` adds a rarity with a color, for the `rarity` component of items. `declare::mob_group` adds a `group` for mobs with a limit of its own for how many appear by themselves.

`declare::job` adds a job for villagers, with the blocks where they do it. Their trades are in the data files: `data/kit/trade_set/baker/level_1.json` up to level 5 for `kit:baker`. Without the mod they keep the job, but can not do it.

`declare::sound` adds a sound, which a mob can use as its `hurt_sound`, `death_sound` or `ambient_sound`. The files for it are in the client half of the mod.

## Data files

A dimension of a mod is named in messages with the text `dimension.lamps.cave`, or with its id if a client has no such text.

The files in `data` are those of a data pack, such as `data/lamps/recipe/lamp.json`. The crate `pumpkin-mod-data` writes them with a small program and finds mistakes early. Its example `press` writes those of the example mod.

Code that changes chunks while they are made is a file of its own, because it runs on other threads and can not ask the server anything. It is built with `pumpkin-worldgen-api`, and lies as `data/lamps/worldgen_worker/caves.wasm` next to `caves.json`:

```json
{"dimension": "minecraft:overworld", "phases": ["features"], "priority": 0, "config": "deep"}
```

A structure can have a step of its own for each block: `data/lamps/worldgen/processor_code/glow.wasm` is a module that uses nothing and has the function `process(config: i32, x: i32, y: i32, z: i32, block: i32, place: i32, random: i64) -> i32`. A list of processors uses it with `{"processor_type": "lamps:glow", "blocks": ["minecraft:torch", "lamps:lamp"], "config": 3}`. The function hears which of these blocks this one is and which is in that place now, or -1. It returns the number of the block that comes there, -1 to keep it or -2 to leave it out. If it takes too long, the server goes on without it.

The phases of a worker are `biomes`, `noise`, `surface`, `carvers` and `features`. If the code fails or takes too long, the server makes the chunks without it.

Items that already exist get other default values with `data/lamps/item_changes/torches.json`. They count for all stacks that do not say something else, and `!` takes a value away:

```json
{"items": ["minecraft:torch"], "components": "{max_stack_size:16,rarity:'rare'}"}
```

The file of a dimension can say what its clock does not listen to: `"pumpkin:clock": {"ignores_time_rule": true, "ignores_pause": true}`.

Texts go into `data/lamps/lang/en_us.json`, one file for each language. The server uses them for Bedrock players and in the console. Java clients still need them in a resource pack.

A file can have conditions. The server leaves the file out if one of them does not hold:

```json
{
    "pumpkin:load_if": {
        "mods": ["paint"],
        "without_mods": ["other_lamps"],
        "settings": {"lamps:cheap": true}
    }
}
```

### World types

`data/<namespace>/worldgen/world_preset/<name>.json` adds a type for new worlds, in the form of the game. The owner chooses it with `initial_world_type` in `pumpkin.toml`. A list named `pumpkin:settings` in the file offers settings, which the owner gives in `initial_world_settings`, such as `["height=8"]`:

```json
{"name": "height", "place": "/dimensions/minecraft:overworld/generator/settings/layers/0/height", "min": 1, "max": 64}
```

`place` is the JSON pointer to the value in the file, which is also the usual value. `min`, `max` and `choices` are optional. Worlds that exist keep their type.

## Tests

Tests are built in the game with test blocks and a test instance block. Put the saved structure into `data/lamps/structure` and the test into `data/lamps/test_instance`. Then run them all with `pumpkin --tests=lamps:* --mods .` in the folder of a server that has the mod. The server says which ones failed and why, and ends with an error if one did.

## Settings

The owner of the server finds the settings of a mod in `mods/settings/lamps.toml` after the first start. They count from the next start on.

## Giving it to others

`pumpkin-mod-tools new-key` makes a key, and `sign` puts a signature next to the package. Tell the owners of servers your public key. They can add it to `trusted_keys` in the part `[mods]` of the configuration, and refuse other mods with `require_signatures = true`.
