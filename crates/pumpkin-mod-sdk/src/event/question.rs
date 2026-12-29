//! Events that only mods hear of, besides the ones of plugins.
use super::Event;
use crate::types::{Id, Pos, Stack, State, Vec3};
use crate::{Fixed, record};
use alloc::string::String;
use alloc::vec::Vec;

macro_rules! events {
    ($($(#[$note:meta])* $name:ident = $event:literal {
        $($(#[$about:meta])* $field:ident: $kind:ty,)*
    })*) => {
        record! {$(
            $(#[$note])*
            pub struct $name {
                $($(#[$about])* pub $field: $kind,)*
            }
        )*}

        $(impl Event for $name {
            const NAME: &'static str = concat!("pumpkin:", $event);
        })*
    };
}

events! {
    /// The worlds are there, and nothing ticks yet. Plugins are loaded after this.
    ServerStarting = "server_starting" {}

    /// The worlds are ready, and players can join soon.
    ServerStarted = "server_started" {}

    /// The last player left, and the worlds are saved next.
    ServerStopping = "server_stopping" {}

    /// An entity is about to get a status effect.
    EffectAdding = "effect_adding" {
        world: Fixed<String>,
        entity: Fixed<Id>,
        effect: Fixed<String>,
        ticks: Fixed<i32>,
        /// 0 is level one.
        amplifier: Fixed<u8>,
    }

    /// A status effect is about to end.
    EffectEnding = "effect_ending" {
        world: Fixed<String>,
        entity: Fixed<Id>,
        effect: Fixed<String>,
        ticks: Fixed<i32>,
        /// 0 is level one.
        amplifier: Fixed<u8>,
        /// 0 if something removes it, 1 if it ran out and 2 if the entity died. Only the first can be
        /// refused.
        reason: Fixed<u8>,
    }

    /// An axe, a hoe or a shovel is about to change a block.
    ToolUsing = "tool_using" {
        world: Fixed<String>,
        player: Fixed<Id>,
        position: Fixed<Pos>,
        state: Fixed<State>,
        /// What the tool does, such as `axe_strip`.
        ability: Fixed<String>,
        new_state: State,
    }

    /// A player is about to sleep, and nothing of the game is against it. With no, or with a text,
    /// the player stays awake.
    Sleeping = "sleeping" {
        world: Fixed<String>,
        player: Fixed<Id>,
        bed: Fixed<Pos>,
        /// Tells the player why not.
        refusal: Option<crate::types::Text>,
    }

    /// A player breaks a block, or starts to.
    Harvesting = "harvesting" {
        world: Fixed<String>,
        player: Fixed<Id>,
        state: Fixed<State>,
        gives_drops: bool,
    }

    /// How fast a player mines a block. Clients show their own speed, so change it on both sides.
    MiningSpeed = "mining_speed" {
        world: Fixed<String>,
        player: Fixed<Id>,
        block: Fixed<String>,
        speed: f32,
    }

    /// A player is about to attack an entity.
    Attacking = "attacking" {
        world: Fixed<String>,
        player: Fixed<Id>,
        target: Fixed<Id>,
        /// How much of the usual damage it does.
        share: f64,
    }

    /// A player hit an entity.
    Attacked = "attacked" {
        world: Fixed<String>,
        player: Fixed<Id>,
        target: Fixed<Id>,
        /// Before armor.
        damage: Fixed<f64>,
    }

    /// Whether an entity is immune to a hit. This comes before everything else about a hit.
    Immune = "immune" {
        world: Fixed<String>,
        entity: Fixed<Id>,
        /// Such as `minecraft:lava`.
        damage_type: Fixed<String>,
        attacker: Fixed<Option<Id>>,
        immune: bool,
    }

    /// An entity blocks a hit with its item. With no, it does not.
    Blocking = "blocking" {
        world: Fixed<String>,
        entity: Fixed<Id>,
        damage_type: Fixed<String>,
        attacker: Fixed<Option<Id>>,
        damage: Fixed<f32>,
        blocked: f32,
        /// How much this wears out the item.
        wear: i32,
    }

    /// A hit wears out what an entity wears.
    GearWearing = "gear_wearing" {
        world: Fixed<String>,
        entity: Fixed<Id>,
        damage_type: Fixed<String>,
        /// Not known here.
        attacker: Fixed<Option<Id>>,
        /// Such as `chest`.
        slot: Fixed<String>,
        item: Fixed<Stack>,
        wear: i32,
    }

    /// Armor, effects and enchantments made a hit weaker. With no, nothing is left of it.
    HitReduced = "hit_reduced" {
        world: Fixed<String>,
        entity: Fixed<Id>,
        damage_type: Fixed<String>,
        attacker: Fixed<Option<Id>>,
        before: Fixed<f32>,
        left: f32,
    }

    /// A part of a mob is hit, such as its head. With no, nothing happens.
    PartHit = "part_hit" {
        world: Fixed<String>,
        entity: Fixed<Id>,
        damage_type: Fixed<String>,
        attacker: Fixed<Option<Id>>,
        part: Fixed<String>,
        damage: f32,
    }

    /// A hit landed.
    HitLanded = "hit_landed" {
        world: Fixed<String>,
        entity: Fixed<Id>,
        damage_type: Fixed<String>,
        attacker: Fixed<Option<Id>>,
        lost_health: Fixed<f32>,
    }

    /// A teleport of a player ended, and the client of the player is there too.
    Teleported = "teleported" {
        world: Fixed<String>,
        player: Fixed<Id>,
        position: Fixed<Vec3>,
    }

    /// A hit also reaches others that are this close to the entity that was hit.
    Sweeping = "sweeping" {
        world: Fixed<String>,
        attacker: Fixed<Id>,
        target: Fixed<Id>,
        sides: f64,
        up: f64,
    }

    /// The server wants to know whether a player has a permission. Only one mod can listen to this,
    /// and its answers are kept for a second.
    AskingPermission = "permission" {
        world: Fixed<String>,
        player: Fixed<Id>,
        /// Such as `minecraft:command.give`.
        permission: Fixed<String>,
        /// What the files of the server say.
        allowed: bool,
    }

    /// A living entity landed.
    Falling = "falling" {
        world: Fixed<String>,
        entity: Fixed<Id>,
        distance: f64,
        /// What the damage is multiplied with.
        damage: f32,
    }

    /// A bow or crossbow of a player needs ammunition, and the inventory comes after you. Give one
    /// arrow, or a rocket for a crossbow, such as from a quiver. Take it out only if `take` is set. The
    /// client also needs to know that there is an arrow, or it does not draw the bow.
    FindingAmmo = "finding_ammo" {
        world: Fixed<String>,
        player: Fixed<Id>,
        weapon: Fixed<Stack>,
        take: Fixed<bool>,
        ammo: Option<Stack>,
    }

    /// A living entity jumped.
    Jumped = "jumped" {
        world: Fixed<String>,
        entity: Fixed<Id>,
    }

    /// A living entity wears or holds something else than a tick ago.
    EquipmentChanged = "equipment_changed" {
        world: Fixed<String>,
        entity: Fixed<Id>,
        /// Such as `mainhand` or `chest`.
        slot: Fixed<String>,
        old: Fixed<Stack>,
        new: Fixed<Stack>,
    }

    /// An entity is in another section of 16 by 16 by 16 blocks than a tick ago. This is told for
    /// players and for kinds of entities with the tag `pumpkin:tells_sections`.
    SectionChanged = "section_changed" {
        world: Fixed<String>,
        entity: Fixed<Id>,
        /// Both are counted in sections and not in blocks.
        old: Fixed<Pos>,
        new: Fixed<Pos>,
    }

    /// An entity came into the world. This is told once a tick, so it can be gone again. Players
    /// have their own events.
    EntityAdded = "entity_added" {
        world: Fixed<String>,
        entity: Fixed<Id>,
        /// Such as `minecraft:cow`.
        kind: Fixed<String>,
        position: Fixed<Vec3>,
        /// Whether it comes from a saved chunk and is not new.
        saved: Fixed<bool>,
    }

    /// Whether an entity of a saved chunk comes back. If not, it is gone for good, with everything
    /// that rides it. It is not in the world yet. New ones have the plugin event `EntitySpawn`.
    EntityLoading = "entity_loading" {
        world: Fixed<String>,
        entity: Fixed<Id>,
        kind: Fixed<String>,
        position: Fixed<Vec3>,
        comes: bool,
    }

    /// An entity is not in the world any more. This is told once a tick.
    EntityRemoved = "entity_removed" {
        world: Fixed<String>,
        entity: Fixed<Id>,
        kind: Fixed<String>,
        position: Fixed<Vec3>,
        /// Such as `killed`, `discarded`, `unloaded` or `changed_dimension`.
        reason: Fixed<String>,
    }

    /// A mob is about to spawn by itself, and the place fits it. This does not come for spawners,
    /// eggs, commands and new chunks.
    SpawnTried = "spawn_tried" {
        world: Fixed<String>,
        /// Such as `minecraft:cow`.
        kind: Fixed<String>,
        position: Fixed<Pos>,
        may: bool,
    }

    /// A mob is ready to be put into the world. Nobody sees it yet.
    MobSpawning = "mob_spawning" {
        world: Fixed<String>,
        kind: Fixed<String>,
        mob: Fixed<Id>,
        position: Fixed<Vec3>,
        /// Why it spawns, such as `Natural` or `Spawner`.
        reason: Fixed<String>,
        /// Stacks that it gets, by slots such as `mainhand`.
        gear: Vec<(String, Stack)>,
        /// Base values that it gets, by the names of the attributes.
        attributes: Vec<(String, f64)>,
    }

    /// Whether a living entity can breathe where it is.
    Breathing = "breathing" {
        world: Fixed<String>,
        entity: Fixed<Id>,
        breathes: bool,
    }

    /// An entity of a mod is about to tick. Listen to this only for your own.
    MobTicking = "mob_ticking" {
        world: Fixed<String>,
        entity: Fixed<Id>,
        /// Such as `caves:brute`.
        kind: Fixed<String>,
    }

    /// How well mobs see an entity. They notice it from that part of the usual distance.
    Visibility = "visibility" {
        world: Fixed<String>,
        entity: Fixed<Id>,
        part: f64,
    }

    /// Whether a player stares at an enderman or a creaking.
    Staring = "staring" {
        world: Fixed<String>,
        mob: Fixed<Id>,
        player: Fixed<Id>,
        stares: bool,
    }

    /// A player clicks a slot of a menu with a stack. If a mod changes the stacks or says yes, that is
    /// all that happens.
    Stacking = "stacking" {
        world: Fixed<String>,
        player: Fixed<Id>,
        right_click: Fixed<bool>,
        in_slot: Stack,
        held: Stack,
    }

    /// A player took what a station made.
    ResultTaken = "result_taken" {
        world: Fixed<String>,
        player: Fixed<Id>,
        /// Such as `crafting`, `smelting` or `anvil`.
        station: Fixed<String>,
        result: Fixed<Stack>,
    }

    /// An anvil works out its result. With no, there is none.
    AnvilWorking = "anvil_working" {
        world: Fixed<String>,
        player: Fixed<Id>,
        first: Fixed<Stack>,
        second: Fixed<Stack>,
        name: Fixed<Option<String>>,
        result: Stack,
        levels: i32,
        /// How many items of the second slot are used, where 0 means all of them.
        materials: i32,
    }

    /// A chunk is loaded. This is told once a tick, so it can be gone again.
    ChunkLoaded = "chunk_loaded" {
        world: Fixed<String>,
        /// Counted in chunks.
        chunk: Fixed<(i32, i32)>,
    }

    /// A chunk was made just now and not read from a file. This comes after `ChunkLoaded`.
    ChunkGenerated = "chunk_generated" {
        world: Fixed<String>,
        chunk: Fixed<(i32, i32)>,
    }

    /// A chunk is not loaded any more.
    ChunkUnloaded = "chunk_unloaded" {
        world: Fixed<String>,
        chunk: Fixed<(i32, i32)>,
    }

    /// Something changed how far a chunk is loaded. 33 is a whole chunk, less is nearer to what
    /// loads it, and nothing is not loaded.
    ChunkLevel = "chunk_level" {
        world: Fixed<String>,
        chunk: Fixed<(i32, i32)>,
        old: Fixed<Option<i32>>,
        new: Fixed<Option<i32>>,
    }

    /// How likely an anvil gets damaged.
    AnvilBreaking = "anvil_breaking" {
        world: Fixed<String>,
        player: Fixed<Id>,
        position: Fixed<Pos>,
        chance: f32,
    }

    /// A command is about to run. With no, it does not.
    CommandRunning = "command_running" {
        world: Fixed<String>,
        /// This is `player`, `console`, `command_block` or `other`.
        from: Fixed<String>,
        /// The name that the source of the command has.
        name: Fixed<String>,
        player: Fixed<Option<Id>>,
        command: String,
    }

    /// A grindstone works out its result. With no, there is none.
    Grinding = "grinding" {
        world: Fixed<String>,
        player: Fixed<Id>,
        first: Fixed<Stack>,
        second: Fixed<Stack>,
        result: Stack,
    }

    /// What a player gets for the enchantments that a grindstone removed.
    GrindstoneExperience = "grindstone_experience" {
        world: Fixed<String>,
        player: Fixed<Id>,
        first: Fixed<Stack>,
        second: Fixed<Stack>,
        experience: i32,
    }

    /// Which sounds mods want to be asked about in [`SoundPlaying`]. This is asked once. Add names
    /// such as `entity.cow.ambient`.
    AskedSounds = "asked_sounds" {
        names: Vec<String>,
    }

    /// A sound in [`AskedSounds`] is about to be played. With no, it is not. This can come in the
    /// middle of other work, so only answer it.
    SoundPlaying = "sound_playing" {
        world: Fixed<String>,
        x: Fixed<f64>,
        y: Fixed<f64>,
        z: Fixed<f64>,
        name: String,
        volume: f32,
        pitch: f32,
    }

    /// A recipe has an ingredient with a `test`. No stack passes until a mod says so.
    TestingIngredient = "testing_ingredient" {
        test: Fixed<String>,
        /// The JSON of the ingredient.
        ingredient: Fixed<String>,
        stack: Fixed<Stack>,
        passes: bool,
    }

    /// A recipe is `computed`. With no, it does not fit.
    Crafting = "crafting" {
        recipe: Fixed<String>,
        /// The JSON of the recipe.
        file: Fixed<String>,
        columns: Fixed<u32>,
        /// Row by row.
        items: Fixed<Vec<Stack>>,
        result: Stack,
        /// What stays in the first places. Nothing means as usual.
        leftovers: Vec<Option<Stack>>,
    }

    /// The remote control calls a method that the server does not have. Say yes for your own
    /// methods, with the result as JSON. With no, the result says what is wrong.
    RemoteCall = "remote_call" {
        /// Such as `shop:prices`.
        method: Fixed<String>,
        /// JSON.
        parameters: Fixed<String>,
        result: String,
    }

    /// Which methods you answer in [`RemoteCall`], for the list that `rpc.discover` gives. Add JSON
    /// objects as in `OpenRPC`, such as `{"name": "shop:prices", "params": []}`.
    RemoteMethods = "remote_methods" {
        methods: Vec<String>,
    }

    /// Whether an item can get an enchantment.
    AcceptingEnchantment = "accepting_enchantment" {
        world: Fixed<String>,
        player: Fixed<Id>,
        item: Fixed<Stack>,
        enchantment: Fixed<String>,
        /// Whether this is an enchanting table and not an anvil.
        in_table: Fixed<bool>,
        accepts: bool,
    }

    /// The client of a player has got a chunk.
    ///
    /// Data about it that you send now comes after it.
    ChunkShown = "chunk_shown" {
        world: Fixed<String>,
        player: Fixed<Id>,
        x: Fixed<i32>,
        z: Fixed<i32>,
    }

    /// The client of a player drops a chunk.
    ///
    /// There is no news of it if the player leaves the world.
    ChunkHidden = "chunk_hidden" {
        world: Fixed<String>,
        player: Fixed<Id>,
        x: Fixed<i32>,
        z: Fixed<i32>,
    }

    /// An enchanting table enchanted an item, which can still become another one.
    Enchanted = "enchanted" {
        world: Fixed<String>,
        player: Fixed<Id>,
        result: Stack,
    }

    /// A command has a selector of a mod, such as `@town:mayors`. Say yes for your own names.
    Selecting = "selecting" {
        world: Fixed<String>,
        /// Without the `@`.
        name: Fixed<String>,
        x: Fixed<f64>,
        y: Fixed<f64>,
        z: Fixed<f64>,
        entities: Vec<Id>,
    }

    /// A block is about to tell the blocks next to it that it changed.
    TellingNeighbors = "telling_neighbors" {
        world: Fixed<String>,
        position: Fixed<Pos>,
        block: Fixed<String>,
        /// A bit for each side: down, up, north, south, west and east.
        sides: u8,
    }

    /// A player is about to hit an entity. A critical hit does not sweep.
    Hitting = "hitting" {
        world: Fixed<String>,
        player: Fixed<Id>,
        target: Fixed<Id>,
        critical: bool,
        sweeps: bool,
        /// What a critical hit multiplies the damage with.
        factor: f64,
    }

    /// A player touches an experience orb. With no, it stays.
    PickingUpExperience = "picking_up_experience" {
        world: Fixed<String>,
        player: Fixed<Id>,
        orb: Fixed<Id>,
        amount: i32,
    }

    /// A player changed the settings of the game.
    ClientSettings = "client_settings" {
        world: Fixed<String>,
        player: Fixed<Id>,
        /// Such as `en_us`.
        language: Fixed<String>,
        view_distance: Fixed<u8>,
        /// Whether the right hand is the main one.
        right_handed: Fixed<bool>,
    }

    /// Someone is about to become an operator, get another level or lose it.
    ChangingOperator = "changing_operator" {
        name: Fixed<String>,
        player: Fixed<Id>,
        /// 0 is no operator.
        level: Fixed<u8>,
        happens: bool,
    }

    /// Mobs that do not spawn like the others are about to come.
    SpawnerRunning = "spawner_running" {
        world: Fixed<String>,
        /// `phantoms`, `patrol`, `cats`, `village_siege` or `wandering_trader`.
        spawner: Fixed<String>,
        /// That of a siege is in the village.
        position: Fixed<Pos>,
        comes: bool,
    }

    /// Lightning is about to strike an entity.
    LightningStriking = "lightning_striking" {
        world: Fixed<String>,
        entity: Fixed<Id>,
        lightning: Fixed<Id>,
        strikes: bool,
    }

    /// The server started or its difficulty changed.
    Difficulty = "difficulty" {
        /// Such as `hard`.
        difficulty: Fixed<String>,
    }

    /// A mob, or something of a mob, is about to change blocks or pick up an item.
    Griefing = "griefing" {
        world: Fixed<String>,
        entity: Fixed<Id>,
        position: Fixed<Pos>,
        /// The game rule `mob_griefing` at first.
        may: bool,
    }

    /// The client of a player is told of an entity.
    EntityShown = "entity_shown" {
        world: Fixed<String>,
        player: Fixed<Id>,
        entity: Fixed<Id>,
        /// Such as `minecraft:cow`.
        kind: Fixed<String>,
    }

    /// The client of a player forgets an entity that is still there.
    EntityHidden = "entity_hidden" {
        world: Fixed<String>,
        player: Fixed<Id>,
        entity: Fixed<Id>,
        kind: Fixed<String>,
    }
}
