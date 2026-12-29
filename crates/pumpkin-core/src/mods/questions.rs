//! Questions and news that only mods get, besides the events of plugins.
//!
//! The data of a question ends with a value that mods can change. Everything before it is fixed.
//! Do not ask while a lock is held that code of a mod could need, such as the one of an inventory.
use super::{Answer, Mods, fields::Input, fields::Value, hooks::Call};
use crate::world::World;

macro_rules! names {
    ($($(#[$text:meta])* $name:ident = $value:literal;)*) => {
        $($(#[$text])* pub const $name: &str = $value;)*
        pub(super) const ALL: &[&str] = &[$($name,)*];
        #[cfg(test)]
        pub(super) const ALL_NAMES: &[&str] = &[$(stringify!($name),)*];
    };
}

names! {
    /// An axe, a hoe or a shovel is about to change a block. The data is the player, the position,
    /// the state of the block and what the tool does, such as `axe_strip`. The value is the new
    /// state.
    TOOL_USING = "pumpkin:tool_using";
    /// A player is about to sleep, and nothing of the game is against it.
    ///
    /// The data is the player and the position of the bed. The value is a text that says why not, if
    /// there is one. With no, or with a text, the player stays awake.
    SLEEPING = "pumpkin:sleeping";
    /// A player breaks a block, or starts to. The data is the player and the state of the block.
    /// The value is whether the block gives its drops.
    HARVESTING = "pumpkin:harvesting";
    /// The data is the player and the block. The value is how fast the player mines it. Clients
    /// show their own speed, so change it on both sides.
    MINING_SPEED = "pumpkin:mining_speed";
    /// A player is about to attack an entity. The data is the player and the entity, and the value
    /// is how much of the usual damage it does.
    ATTACKING = "pumpkin:attacking";
    /// A player hit an entity. The data is the player, the entity and the damage before armor.
    ATTACKED = "pumpkin:attacked";
    /// Whether an entity is immune to a hit. The data is the entity, the kind of damage and who
    /// caused it, if somebody did. This comes before everything else about a hit.
    IMMUNE = "pumpkin:immune";
    /// An entity blocks a hit with its item. The data is like for `immune`, and then the damage.
    /// The value is how much is blocked, and how much that wears out the item.
    BLOCKING = "pumpkin:blocking";
    /// A hit wears out what an entity wears. The data is like for `immune`, but never has who
    /// caused it, and then the slot and the stack. The value is by how much.
    GEAR_WEARING = "pumpkin:gear_wearing";
    /// Armor, effects and enchantments made a hit weaker. The data is like for `immune`, and then
    /// the damage before that. The value is what is left. With no, there is none.
    HIT_REDUCED = "pumpkin:hit_reduced";
    /// A part of a mob of a mod is hit. The data is like for `immune`, and then the name of the part.
    /// The value is the damage. With no, nothing happens.
    PART_HIT = "pumpkin:part_hit";
    /// A hit landed. The data is like for `immune`, and then the lost health.
    HIT_LANDED = "pumpkin:hit_landed";
    /// A teleport of a player ended, and the client of the player is there too. The data is the
    /// player and the place. `player_teleport` comes before it, and can change or stop it.
    TELEPORTED = "pumpkin:teleported";
    /// A hit also reaches others. The data is the player and the entity that was hit. The value is
    /// how far around it the others can be, to the sides and up.
    SWEEPING = "pumpkin:sweeping";
    /// The server wants to know whether a player has a permission.
    ///
    /// The data is the player and the name of the permission, such as `minecraft:command.give`. The
    /// value is what the files of the server say. Only one mod can listen to this, and its answers
    /// are kept for a second.
    PERMISSION = "pumpkin:permission";
    /// A living entity landed. The data is the entity, and the value is how far it fell and what
    /// its damage is multiplied with.
    FALLING = "pumpkin:falling";
    /// A player looks for ammunition, before the inventory is searched.
    ///
    /// The data is the player, the weapon and whether to take it. The value is one item, or none. Take it out of your quiver only
    /// if the data says so.
    FINDING_AMMO = "pumpkin:finding_ammo";
    /// A living entity jumped. The data is the entity.
    JUMPED = "pumpkin:jumped";
    /// A living entity wears or holds something else than a tick ago. The data is the entity, the
    /// slot such as `mainhand`, and the old and the new stack.
    EQUIPMENT_CHANGED = "pumpkin:equipment_changed";
    /// An entity is in another section of 16 by 16 by 16 blocks than a tick ago.
    ///
    /// The data is the entity, and the old and the new place of the section, counted in sections.
    /// The world is the new one. This is told for players and for kinds of entities with the tag
    /// `pumpkin:tells_sections`.
    SECTION_CHANGED = "pumpkin:section_changed";
    /// An entity came into the world, new or from the saved ones of a chunk.
    ///
    /// The data is the entity, its kind, where it is and whether it was saved. This is told once a
    /// tick, so it can be gone again. Players are told by the events of plugins.
    ENTITY_ADDED = "pumpkin:entity_added";
    /// The data is a saved entity, its kind and where it is. The value is whether it comes back.
    ///
    /// If not, it is gone for good, with everything that rides it. This is asked before its chunk
    /// comes to life, so the entity can not be found yet.
    ENTITY_LOADING = "pumpkin:entity_loading";
    /// An entity is not in the world any more.
    ///
    /// The data is the entity, its kind, where it was and why it left: `killed`, `discarded`,
    /// `unloaded` or `changed_dimension`. This is told once a tick.
    ENTITY_REMOVED = "pumpkin:entity_removed";
    /// A mob is about to spawn by itself, and the place fits it.
    ///
    /// The data is the kind of mob and the position. The value is whether it may. This does not come
    /// for spawners, eggs, commands and new chunks, and not more than 200 times in a tick.
    SPAWN_TRIED = "pumpkin:spawn_tried";
    /// The data is a living entity. The value is whether it can breathe here.
    BREATHING = "pumpkin:breathing";
    /// An entity of a mod is about to tick. The data is the entity and its kind.
    MOB_TICKING = "pumpkin:mob_ticking";
    /// The data is an entity. The value is how well mobs see it: they notice it from that part of
    /// the usual distance.
    VISIBILITY = "pumpkin:visibility";
    /// A mob is ready to be put into the world. Nobody sees it yet.
    ///
    /// The data is the kind of mob, its id and position, and why it spawns, such as `Spawner`. The
    /// value is what it gets on top: stacks with their slots, such as `mainhand`, and base values of
    /// attributes with their names.
    MOB_SPAWNING = "pumpkin:mob_spawning";
    /// The data is an enderman or a creaking, and a player. The value is whether the mob takes
    /// this as staring at it.
    STARING = "pumpkin:staring";
    /// A player clicks a slot with the held stack in a menu.
    ///
    /// The data is the player and whether it is a right click. The value is the stack in the slot
    /// and the held one. A mod that changes them or answers yes decides what happens. With no,
    /// nothing happens.
    ///
    /// A number key holds the stack of the hotbar against the slot. A drag asks for each slot, and
    /// so does a double click for each stack that it collects. A click with shift asks once, for
    /// the slot that was clicked. Bedrock clients only say which stack goes where, so there a
    /// stack that moves from slot to slot is the held one.
    STACKING = "pumpkin:stacking";
    /// A player took what a station made. The data is the player, the station and the items. The
    /// station is `crafting`, `smelting`, `smithing`, `stonecutting`, `brewing`, `anvil`,
    /// `grindstone` or `trading`.
    RESULT_TAKEN = "pumpkin:result_taken";
    /// An anvil works out its result.
    ///
    /// The data is the player, both items and the name that was
    /// typed in. The value is the result, the levels it costs, and how many items of the second
    /// slot are used, where 0 means all of them. With no, there is no result.
    ANVIL_WORKING = "pumpkin:anvil_working";
    /// A chunk is loaded. The data is its position, counted in chunks. This is told once a tick, so
    /// the chunk can be gone again.
    CHUNK_LOADED = "pumpkin:chunk_loaded";
    /// A chunk was made just now and not read from a file. This comes after `chunk_loaded` and has
    /// the same data.
    CHUNK_GENERATED = "pumpkin:chunk_generated";
    /// A chunk is not loaded any more. The data is like for `chunk_loaded`.
    CHUNK_UNLOADED = "pumpkin:chunk_unloaded";
    /// Tickets changed how far a chunk is loaded. The data is its position and the old and the new
    /// level, or nothing for a level that is not loaded. 33 is a whole chunk, and less is nearer to
    /// what loads it.
    CHUNK_LEVEL = "pumpkin:chunk_level";
    /// The data is the player and the position. The value is how likely the anvil gets damaged.
    ANVIL_BREAKING = "pumpkin:anvil_breaking";
    /// A command is about to run, from a player, the console, a command block or a function.
    ///
    /// The data is where it comes from (`player`, `console`, `command_block` or `other`), the name
    /// that the source has, and the player if there is one. The value is the command. With no, it
    /// does not run.
    COMMAND_RUNNING = "pumpkin:command_running";
    /// A grindstone works out its result, which is the value. The data is the player and both
    /// items. With no, there is no result.
    GRINDING = "pumpkin:grinding";
    /// The data is like for `grinding`. The value is the experience the player gets.
    GRINDSTONE_EXPERIENCE = "pumpkin:grindstone_experience";
    /// Which sounds mods want to be asked about in `sound_playing`. This is asked once, without a
    /// world. The value is a list of names such as `entity.cow.ambient`, to which mods add theirs.
    ASKED_SOUNDS = "pumpkin:asked_sounds";
    /// One of the sounds in `asked_sounds` is about to be played for the players near it.
    ///
    /// The data is the place. The value is the name of the sound, the volume and the pitch. With no,
    /// it is not played. This can come in the middle of other work, so only answer it.
    SOUND_PLAYING = "pumpkin:sound_playing";
    /// A recipe has an ingredient with a `test`. The data is that name, the JSON of the ingredient
    /// and the stack, without a world. The value is whether the stack passes, and is no until a mod
    /// says yes.
    TESTING_INGREDIENT = "pumpkin:testing_ingredient";
    /// A recipe is `computed`.
    ///
    /// The data is its id and file, how many columns the grid has and the
    /// items in it row by row, without a world. The value is the result and, for the places from the
    /// first on, what stays there: nothing for as usual, or an item, which can be empty. With no,
    /// the recipe does not fit.
    CRAFTING = "pumpkin:crafting";
    /// The remote control calls a method that the server does not have, such as `shop:prices`.
    ///
    /// The data is the name of the method and its parameters as JSON, without a world. The value is
    /// the result as JSON. Say yes for your own methods. With no, the value says what is wrong.
    REMOTE_CALL = "pumpkin:remote_call";
    /// Which methods mods answer in `remote_call`, for the list that `rpc.discover` gives. This comes
    /// without a world. The value is a list of JSON objects as in `OpenRPC`, to which mods add theirs.
    REMOTE_METHODS = "pumpkin:remote_methods";
    /// The data is the player, an item, an enchantment and whether this is an enchanting table
    /// and not an anvil. The value is whether the item can get the enchantment.
    ACCEPTING_ENCHANTMENT = "pumpkin:accepting_enchantment";
    /// The client of a player has got a chunk. The data is the player and the position of the chunk.
    CHUNK_SHOWN = "pumpkin:chunk_shown";
    /// The client of a player drops a chunk. The data is the same. There is no news of it if the
    /// player leaves the world.
    CHUNK_HIDDEN = "pumpkin:chunk_hidden";
    /// An enchanting table enchanted an item. The data is the player. The value is what comes
    /// out, which can be another item.
    ENCHANTED = "pumpkin:enchanted";
    /// Loot is about to be rolled.
    ///
    /// The data is the entity it is about, the one who killed it, the position and the tool, each
    /// only if there is one. The value is the luck.
    LOOT_LUCK = "pumpkin:loot_luck";
    /// Loot depends on an enchantment. The data is like for `loot_luck`, and then the enchantment.
    /// The value is its level.
    LOOT_LEVEL = "pumpkin:loot_level";
    /// A loot table has a condition of a mod.
    ///
    /// The data is like for `loot_luck`, and then the name
    /// and the JSON of the condition. The value is whether it holds, and is no until a mod says yes.
    TESTING_LOOT = "pumpkin:testing_loot";
    /// A loot table has a function of a mod. The data is like for `testing_loot`. The value is the
    /// item and how many of it there are. With no, there are none.
    CHANGING_LOOT = "pumpkin:changing_loot";
    /// A command has a selector of a mod, such as `@town:mayors`.
    ///
    /// The data is the name, `town:mayors`, and the place it is used at. The value is the UUIDs of
    /// the entities. Say yes for your own names.
    SELECTING = "pumpkin:selecting";
    /// A block is about to tell the blocks next to it that it changed. The data is the position
    /// and the block. The value has a bit for each side: down, up, north, south, west and east.
    TELLING_NEIGHBORS = "pumpkin:telling_neighbors";
    /// A player is about to hit an entity.
    ///
    /// The data is the player and the entity. The value is whether the hit is critical, whether it
    /// sweeps, and what a critical one multiplies the damage with. A critical one does not sweep.
    HITTING = "pumpkin:hitting";
    /// A player touches an item on the ground and can pick it up.
    ///
    /// The data is the player and the UUID of the entity. The value is the stack, and what is left
    /// of it goes to the inventory. Take a part of it for a bag, and save your data with the
    /// player or in an item it has. Both are then saved together. With no, nothing happens. This
    /// also comes when the inventory is full.
    PICKING_UP = "pumpkin:picking_up";
    /// A player touches an experience orb.
    ///
    /// The data is the player and the orb. The value is how
    /// much the player gets. With no, the orb stays.
    PICKING_UP_EXPERIENCE = "pumpkin:picking_up_experience";
    /// A player changed the settings of the game.
    ///
    /// The data is the player, the language, the view
    /// distance and whether the right hand is the main one.
    CLIENT_SETTINGS = "pumpkin:client_settings";
    /// Someone is about to become an operator, get another level or lose it.
    ///
    /// The data is the name, the UUID and the new level, which is 0 for no operator, without a
    /// world. The value is whether it happens.
    CHANGING_OPERATOR = "pumpkin:changing_operator";
    /// Phantoms, a patrol, cats, a village siege or a wandering trader are about to come.
    ///
    /// The data is which of them, such as `phantoms`, `patrol`, `cats`, `village_siege` or
    /// `wandering_trader`, and the place. That of a siege is in the village. The value is whether
    /// they come.
    SPAWNER_RUNNING = "pumpkin:spawner_running";
    /// Something explodes.
    ///
    /// The data is the place, the power and the UUID of what exploded, if it is an entity. The
    /// value is whether it lights fires.
    LIGHTING_FIRES = "pumpkin:lighting_fires";
    /// Lightning is about to strike an entity. The data is the entity and the lightning. The value
    /// is whether something happens to the entity.
    LIGHTNING_STRIKING = "pumpkin:lightning_striking";
    /// The server started or its difficulty changed. The data is the difficulty, such as `hard`,
    /// without a world.
    DIFFICULTY = "pumpkin:difficulty";
    /// A mob, or something of a mob, is about to change blocks or pick up an item.
    ///
    /// The data is the entity and where it is. The value is whether it may, which is the game rule
    /// `mob_griefing` at first.
    GRIEFING = "pumpkin:griefing";
    /// A plant could grow now, and has enough light.
    ///
    /// The data is the position and the state of the plant. The value is whether it grows, which
    /// is left to chance at first. With yes it grows as soon as it has room, and a sapling gets to
    /// its next stage. Cactus, sugar cane and chorus flowers do not ask this.
    PLANT_GROWING = "pumpkin:plant_growing";
    /// A sapling is about to become a tree.
    ///
    /// The data is the position and the state of the sapling. The value is the name of a
    /// configured feature that grows instead of the usual tree, if there is one. With no, the
    /// sapling stays.
    TREE_GROWING = "pumpkin:tree_growing";
    /// The client of a player is told of an entity. The data is the player, the entity and its
    /// kind.
    ENTITY_SHOWN = "pumpkin:entity_shown";
    /// The client of a player forgets an entity that is still there. The data is the same.
    ENTITY_HIDDEN = "pumpkin:entity_hidden";
}

/// Whether it is worth to put a question together.
pub(crate) fn has_listeners(world: &World, question: &str) -> bool {
    let server = world.server.upgrade();
    let mods = server.as_ref().and_then(|server| server.mods.as_ref());
    mods.is_some_and(|mods| mods.listens(question))
}

/// Like [`ask`] when the answer is the same as a value of yes or no.
pub(crate) fn decide(
    world: &World,
    question: &str,
    data: impl FnOnce(Call) -> Call,
    usual: bool,
) -> bool {
    decided(ask(world, question, data, usual))
}

pub(crate) fn decided((answer, value): (Answer, bool)) -> bool {
    match answer {
        Answer::Usual => value,
        answer => answer == Answer::Yes,
    }
}

/// Tells the mods something. All data starts with the world.
pub(crate) fn tell(world: &World, news: &str, data: impl FnOnce(Call) -> Call) {
    let server = world.server.upgrade();
    let mods = server.as_ref().and_then(|server| server.mods.as_ref());
    if let Some(mods) = mods.filter(|mods| mods.listens(news)) {
        mods.notify(news, data(Call::data_only().with(world)).data());
    }
}

/// Asks the mods. All data starts with the world. Without an answer, the value is the same.
pub(crate) fn ask<T: Value>(
    world: &World,
    question: &str,
    data: impl FnOnce(Call) -> Call,
    value: T,
) -> (Answer, T) {
    let server = world.server.upgrade();
    let mods = server.as_ref().and_then(|server| server.mods.as_deref());
    ask_mods(mods, question, |call| data(call.with(world)), value)
}

/// Like [`ask`] for things that are the same in all worlds. The data does not have a world.
pub(crate) fn ask_mods<T: Value>(
    mods: Option<&dyn Mods>,
    question: &str,
    data: impl FnOnce(Call) -> Call,
    value: T,
) -> (Answer, T) {
    let Some(mods) = mods.filter(|mods| mods.listens(question)) else {
        return (Answer::Usual, value);
    };
    let fixed = data(Call::data_only());
    let fixed = fixed.data();
    let mut all = fixed.to_vec();
    Value::write(&value, &mut all);
    let read = |data: &[u8]| {
        let mut input = Input(data.strip_prefix(fixed)?);
        let value = T::read(&mut input)?;
        input.0.is_empty().then_some(value)
    };
    let (answer, all) = mods.ask(question, all, &|data| read(data).is_some());
    (answer, read(&all).unwrap_or(value))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::entity::ai::test_support::{java_sound_recipient, server_with_mods};
    use crate::entity::experience_orb::ExperienceOrbEntity;
    use crate::entity::{Entity, EntityBase, combat::AttackType, living::LivingEntity};
    use crate::mods::{ModPack, clients::ClientNeeds, commands::ModCommand, tests::NO_NEEDS};
    use crate::server::RecipeManager;
    use crate::server::Server;
    use crate::world::entity_tracker::TrackedEntity;
    use crate::world::loot::{LootContextParameters, generate_dynamic_loot_with_context};
    use pumpkin_data::item::Item;
    use pumpkin_data::item_stack::ItemStack;
    use pumpkin_data::{Block, damage::DamageType, dimension::Dimension, entity::EntityType};
    use pumpkin_inventory::Inventory;
    use pumpkin_inventory::crafting::crafting_inventory::CraftingInventory;
    use pumpkin_inventory::crafting::crafting_screen_handler::match_crafting_recipe;
    use pumpkin_inventory::screen_handler::{AnvilWork, InventoryPlayer, ScreenHandler};
    use pumpkin_protocol::java::server::play::SlotActionType;
    use pumpkin_util::loot_table::parser::parse_loot_table;
    use pumpkin_util::math::vector3::Vector3;
    use pumpkin_util::permission::PermissionLvl;
    use pumpkin_util::{Difficulty, math::position::BlockPos};
    use std::sync::{Arc, Mutex, Weak};

    /// Answers with these ends of the data, and keeps the news.
    pub struct Answers {
        pub answers: Vec<(&'static str, Answer, Vec<u8>)>,
        pub news: Mutex<Vec<String>>,
    }

    impl Mods for Answers {
        fn data_packs(&self) -> Vec<ModPack> {
            Vec::new()
        }
        fn client_needs(&self) -> &ClientNeeds {
            &NO_NEEDS
        }
        fn connect(&self, _server: Weak<Server>) {}
        fn tick(&self, _time: i64) {}
        fn commands(&self) -> Vec<ModCommand> {
            Vec::new()
        }
        fn run_command(&self, _name: &str, _data: &[u8]) -> Option<Vec<u8>> {
            None
        }
        fn run_hook(&self, _name: &str, _data: &[u8]) -> Option<Vec<u8>> {
            None
        }
        fn listens(&self, event: &str) -> bool {
            ALL.contains(&event)
        }
        fn notify(&self, event: &str, _data: &[u8]) {
            self.news.lock().unwrap().push(event.to_owned());
        }
        fn ask(
            &self,
            event: &str,
            data: Vec<u8>,
            valid: &dyn Fn(&[u8]) -> bool,
        ) -> (Answer, Vec<u8>) {
            let mut answers = self.answers.iter();
            let Some((_, answer, end)) = answers.find(|(name, ..)| *name == event) else {
                return (Answer::Usual, data);
            };
            // The value starts where the new data can be read.
            let mut changed = (0..data.len()).map(|start| [&data[..start], end].concat());
            let changed = changed.find(|changed| valid(changed));
            (*answer, changed.unwrap_or(data))
        }
    }

    pub fn bytes(value: &impl Value) -> Vec<u8> {
        let mut bytes = Vec::new();
        Value::write(value, &mut bytes);
        bytes
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mods_combine_the_stacks_of_a_click() -> Result<(), Box<dyn std::error::Error>> {
        let stick = ItemStack::new(3, &Item::STICK);
        let combined = (ItemStack::new(1, &Item::TORCH), ItemStack::EMPTY.clone());
        let mods = Arc::new(Answers {
            answers: vec![(STACKING, Answer::Usual, bytes(&combined))],
            news: Mutex::default(),
        });
        let folder = tempfile::tempdir()?;
        let server = server_with_mods(&folder, mods).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "clicks")?;
        player
            .inventory
            .set_stack(0, ItemStack::new(1, &Item::COAL));
        {
            let mut menu = player.player_screen_handler.lock().map_err(|_| "lock")?;
            *menu
                .get_behaviour()
                .cursor_stack
                .lock()
                .map_err(|_| "lock")? = stick;
            // The first slot of the hotbar.
            menu.on_slot_click(36, 0, SlotActionType::Pickup, player.as_ref());
            let held = menu.get_behaviour().cursor_stack.lock();
            assert!(held.map_err(|_| "lock")?.is_empty());
        };
        assert_eq!(player.inventory.get_stack(0).item, &Item::TORCH);
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mods_combine_stacks_in_each_kind_of_click() -> Result<(), Box<dyn std::error::Error>> {
        use SlotActionType::{Pickup, PickupAll, QuickCraft, QuickMove, Swap};
        let combined = (ItemStack::new(1, &Item::TORCH), ItemStack::EMPTY.clone());
        let mods = Arc::new(Answers {
            answers: vec![(STACKING, Answer::Usual, bytes(&combined))],
            news: Mutex::default(),
        });
        let folder = tempfile::tempdir()?;
        let server = server_with_mods(&folder, mods).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "clicks")?;
        let coal = || ItemStack::new(1, &Item::COAL);
        crate::stores::moves::tests::add_test_items();
        let own = Item::from_registry_key("test:ice").ok_or("no item")?;
        let stick = || ItemStack::new(3, own);
        let none = || ItemStack::EMPTY.clone();
        // The slots 36 and 37 of the menu are the first ones of the hotbar.
        let drag = [
            (-999, 0, QuickCraft),
            (37, 1, QuickCraft),
            (38, 1, QuickCraft),
            (-999, 2, QuickCraft),
        ];
        for (name, held, key, in_slot, clicks) in [
            ("left", stick(), none(), coal(), &[(37, 0, Pickup)][..]),
            ("right", stick(), none(), coal(), &[(37, 1, Pickup)]),
            ("shift", stick(), none(), coal(), &[(37, 0, QuickMove)]),
            ("number", none(), stick(), coal(), &[(37, 0, Swap)]),
            ("double", stick(), none(), stick(), &[(36, 0, PickupAll)]),
            ("drag", stick(), none(), none(), &drag),
        ] {
            player.inventory.set_stack(0, key);
            player.inventory.set_stack(1, in_slot);
            let mut menu = player.player_screen_handler.lock().map_err(|_| "lock")?;
            let cursor = menu.get_behaviour().cursor_stack.clone();
            *cursor.lock().map_err(|_| "lock")? = held;
            for (slot, button, kind) in clicks {
                menu.on_slot_click(*slot, *button, kind.clone(), player.as_ref());
            }
            drop(menu);
            assert_eq!(player.inventory.get_stack(1).item, &Item::TORCH, "{name}");
            assert!(player.inventory.get_stack(0).is_empty(), "{name}");
            assert!(player.inventory.get_stack(2).is_empty(), "{name}");
            assert!(cursor.lock().map_err(|_| "lock")?.is_empty(), "{name}");
        }
        // The key of the slot itself changes nothing.
        player.inventory.set_stack(0, coal());
        {
            let mut menu = player.player_screen_handler.lock().map_err(|_| "lock")?;
            menu.on_slot_click(36, 0, Swap, player.as_ref());
        };
        assert_eq!(player.inventory.get_stack(0).item, &Item::COAL);
        server.shutdown().await;
        Ok(())
    }

    #[test]
    fn a_mod_tests_ingredients_and_computes_results() {
        let leftovers = vec![Some(ItemStack::new(1, &Item::STICK)), None];
        let made = (ItemStack::new(3, &Item::TORCH), leftovers);
        let recipes = |test: Answer, craft: Answer| {
            let mods = Answers {
                answers: vec![
                    (TESTING_INGREDIENT, test, Vec::new()),
                    (CRAFTING, craft, bytes(&made)),
                ],
                news: Mutex::default(),
            };
            let recipes = RecipeManager::with_mods(Some(Arc::new(mods)));
            let json = r#"{"type": "pumpkin:crafting", "computed": true,
                "ingredients": [{"test": "kit:charged", "items": "coal"}, "dirt"]}"#;
            recipes.add_from_json("kit:made", json).unwrap();
            recipes
        };
        let table = CraftingInventory::new(3, 3);
        table.set_stack(0, ItemStack::new(1, &Item::COAL));
        table.set_stack(1, ItemStack::new(1, &Item::DIRT));
        let craft = |test, craft| match_crafting_recipe(&table, Some(&recipes(test, craft)));
        assert!(craft(Answer::Usual, Answer::Usual).is_none());
        assert!(craft(Answer::Yes, Answer::No).is_none());
        let found = craft(Answer::Yes, Answer::Usual).unwrap();
        let result = found.to_item_stack();
        assert_eq!((result.item, result.item_count), (&Item::TORCH, 3));
        let left = |place| found.remaining_item_for_slot(place, &table.get_stack(place));
        assert_eq!(left(0).map(|stack| stack.item), Some(&Item::STICK));
        assert!(left(1).is_none());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mods_have_a_say_in_loot() -> Result<(), Box<dyn std::error::Error>> {
        let usual = Answer::Usual;
        let mods = Arc::new(Answers {
            answers: vec![
                (LOOT_LUCK, usual, bytes(&3.0f32)),
                (LOOT_LEVEL, usual, bytes(&2i32)),
                (TESTING_LOOT, Answer::Yes, Vec::new()),
                (
                    CHANGING_LOOT,
                    usual,
                    bytes(&(ItemStack::new(1, &Item::DIAMOND), 70i32)),
                ),
            ],
            news: Mutex::default(),
        });
        let folder = tempfile::tempdir()?;
        let server = server_with_mods(&folder, mods).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let roll = |json: &str, world| {
            let table = parse_loot_table(json).ok_or("no table")?;
            let params = LootContextParameters {
                world,
                ..Default::default()
            };
            let drops = generate_dynamic_loot_with_context(&table, 5, &params);
            Ok::<_, &str>(
                drops
                    .iter()
                    .map(|drop| (drop.item, drop.item_count))
                    .collect::<Vec<_>>(),
            )
        };
        let lucky = r#"{"pools": [{"rolls": 1, "bonus_rolls": 1, "entries": [
            {"type": "item", "name": "stick"}]}]}"#;
        assert_eq!(roll(lucky, Some(&*world))?.len(), 4);
        assert_eq!(roll(lucky, None)?.len(), 1);
        let looting = r#"{"pools": [{"rolls": 1, "entries": [{"type": "item", "name": "stick",
            "functions": [{"function": "enchanted_count_increase", "count": 3}]}]}]}"#;
        assert_eq!(roll(looting, Some(&*world))?, [(&Item::STICK, 7)]);
        let code = r#"{"pools": [{"rolls": 1, "conditions": [{"condition": "test:sunny"}],
            "entries": [{"type": "item", "name": "stick",
            "functions": [{"function": "test:enrich", "by": 2}]}]}]}"#;
        let many = [(&Item::DIAMOND, 64), (&Item::DIAMOND, 6)];
        assert_eq!(roll(code, Some(&*world))?, many);
        assert!(roll(code, None)?.is_empty());
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mods_hear_once_what_a_player_crafted() -> Result<(), Box<dyn std::error::Error>> {
        let mods = Arc::new(Answers {
            answers: Vec::new(),
            news: Mutex::default(),
        });
        let folder = tempfile::tempdir()?;
        let server = server_with_mods(&folder, mods.clone()).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "crafter")?;
        {
            let mut menu = player.player_screen_handler.lock().map_err(|_| "lock")?;
            let log = ItemStack::new(1, &Item::OAK_LOG);
            menu.get_behaviour().slots[1].set_stack(log);
            menu.get_behaviour().slots[0].set_stack(ItemStack::EMPTY.clone());
            menu.on_slot_click(0, 0, SlotActionType::Pickup, player.as_ref());
            let held = menu.get_behaviour().cursor_stack.lock();
            assert_eq!(held.map_err(|_| "lock")?.item, &Item::OAK_PLANKS);
        };
        let news = mods.news.lock().map_err(|_| "lock")?.clone();
        let taken = news.iter().filter(|name| *name == RESULT_TAKEN);
        assert_eq!(taken.count(), 1);
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mods_change_what_the_game_works_out() -> Result<(), Box<dyn std::error::Error>> {
        let usual = Answer::Usual;
        let mods = Arc::new(Answers {
            answers: vec![
                (HARVESTING, usual, bytes(&true)),
                (MINING_SPEED, usual, bytes(&7.5f32)),
                (FALLING, usual, bytes(&(23.0f64, 0.5f32))),
                (VISIBILITY, usual, bytes(&0.25f64)),
                (STARING, Answer::Yes, Vec::new()),
                (
                    ANVIL_WORKING,
                    usual,
                    bytes(&(ItemStack::new(1, &Item::STICK), (5i32, 2i32))),
                ),
                (GRINDING, Answer::No, Vec::new()),
                (GRINDSTONE_EXPERIENCE, usual, bytes(&44i32)),
                (ACCEPTING_ENCHANTMENT, Answer::Yes, Vec::new()),
                (ENCHANTED, usual, bytes(&ItemStack::new(1, &Item::STICK))),
            ],
            news: Mutex::default(),
        });
        let folder = tempfile::tempdir()?;
        let server = server_with_mods(&folder, mods.clone()).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "asked")?;
        let stone = &Block::STONE;
        assert!(player.can_harvest(stone.default_state, stone));
        assert_eq!(player.get_mining_speed(stone).to_bits(), 7.5f32.to_bits());
        let seen = player.living_entity.visibility_percent(None);
        assert_eq!(seen.to_bits(), 0.25f64.to_bits());
        assert!(decide(&world, STARING, |data| data, false));
        let sharpness = &pumpkin_data::Enchantment::SHARPNESS;
        let stick = ItemStack::new(1, &Item::STICK);
        assert!(player.accepts_enchantment(&stick, sharpness, true, false));
        let made = player.finish_enchanting(ItemStack::new(1, &Item::IRON_SWORD));
        assert_eq!(made.item, &Item::STICK);
        let sword = ItemStack::new(1, &Item::IRON_SWORD);
        let mut work = AnvilWork {
            result: ItemStack::EMPTY.clone(),
            cost: 0,
            materials: 0,
        };
        player.change_anvil_work([&sword, &stick], None, &mut work);
        assert_eq!(
            (work.result.item, work.cost, work.materials),
            (&Item::STICK, 5, 2)
        );
        let ground = player.change_grindstone_result([&sword, &sword], sword.clone());
        assert!(ground.is_empty());
        assert_eq!(player.grindstone_experience([&sword, &sword], 3), 44);
        player.jump();
        assert_eq!(*mods.news.lock().map_err(|_| "lock")?, [JUMPED]);

        // From 23 blocks, half of the damage is 10.
        let cow = Entity::new(
            world.clone(),
            Vector3::new(0.0, 80.0, 0.0),
            &EntityType::COW,
        );
        let cow = LivingEntity::new(cow);
        let health = cow.health.load();
        cow.handle_fall_damage_from(&cow, 1.0, 1.0, DamageType::FALL);
        assert!((health - cow.health.load() - 10.0).abs() < 0.01);
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mods_choose_the_kind_of_a_hit() -> Result<(), Box<dyn std::error::Error>> {
        let mods = Arc::new(Answers {
            answers: vec![(HITTING, Answer::Usual, bytes(&((true, false), 2.0f64)))],
            news: Mutex::default(),
        });
        let folder = tempfile::tempdir()?;
        let server = server_with_mods(&folder, mods.clone()).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "hits")?;
        let (kind, factor) = AttackType::Strong.after_mods(&player, player.as_ref());
        assert_eq!(
            (kind, factor.to_bits()),
            (AttackType::Critical, 2.0f64.to_bits())
        );
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_mod_keeps_experience_from_a_player() -> Result<(), Box<dyn std::error::Error>> {
        let mods = Arc::new(Answers {
            answers: vec![(PICKING_UP_EXPERIENCE, Answer::No, Vec::new())],
            news: Mutex::default(),
        });
        let folder = tempfile::tempdir()?;
        let server = server_with_mods(&folder, mods.clone()).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "orbs")?;
        let place = Vector3::new(0.0, 80.0, 0.0);
        let orb = Entity::new(world.clone(), place, &EntityType::EXPERIENCE_ORB);
        let orb = ExperienceOrbEntity::new(orb, 7);
        orb.on_player_collision(&player);
        assert!(!orb.get_entity().is_removed());
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_mod_refuses_operators() -> Result<(), Box<dyn std::error::Error>> {
        let mods = Arc::new(Answers {
            answers: vec![(CHANGING_OPERATOR, Answer::No, Vec::new())],
            news: Mutex::default(),
        });
        let folder = tempfile::tempdir()?;
        let server = server_with_mods(&folder, mods.clone()).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let changed = server.may_change_operator("someone", uuid::Uuid::nil(), PermissionLvl::Four);
        assert!(world.server.upgrade().is_some() && !changed);
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mods_have_a_say_in_the_world() -> Result<(), Box<dyn std::error::Error>> {
        let mods = Arc::new(Answers {
            answers: vec![(SPAWNER_RUNNING, Answer::No, Vec::new())],
            news: Mutex::default(),
        });
        let folder = tempfile::tempdir()?;
        let server = server_with_mods(&folder, mods.clone()).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let place = BlockPos::new(0, 80, 0);
        assert!(!crate::world::spawner::may_run(&world, "cats", place));
        server.set_difficulty(Difficulty::Hard, true);
        assert_eq!(*mods.news.lock().map_err(|_| "lock")?, [DIFFICULTY]);
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_mod_stops_the_griefing_of_a_mob() -> Result<(), Box<dyn std::error::Error>> {
        let mods = Arc::new(Answers {
            answers: vec![(GRIEFING, Answer::No, Vec::new())],
            news: Mutex::default(),
        });
        let folder = tempfile::tempdir()?;
        let server = server_with_mods(&folder, mods.clone()).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let place = Vector3::new(0.0, 80.0, 0.0);
        let creeper = Entity::new(world.clone(), place, &EntityType::CREEPER);
        assert!(world.level_info.load().game_rules.mob_griefing);
        assert!(!world.may_grief(&creeper));
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mods_hear_who_sees_an_entity() -> Result<(), Box<dyn std::error::Error>> {
        let mods = Arc::new(Answers {
            answers: vec![],
            news: Mutex::default(),
        });
        let folder = tempfile::tempdir()?;
        let server = server_with_mods(&folder, mods.clone()).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "watcher")?;
        let place = Vector3::new(0.0, 80.0, 0.0);
        let entity = Entity::new(world.clone(), place, &EntityType::EXPERIENCE_ORB);
        let orb = TrackedEntity::new(Arc::new(ExperienceOrbEntity::new(entity, 7)), 64, 1, true);
        orb.add_pairing(&player);
        orb.remove_player(&player);
        orb.remove_player(&player);
        let news = mods.news.lock().map_err(|_| "lock")?.clone();
        assert_eq!(news, [ENTITY_SHOWN, ENTITY_HIDDEN]);
        server.shutdown().await;
        Ok(())
    }
}
