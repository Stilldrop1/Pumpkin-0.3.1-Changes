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

    /// A hit also reaches others that are this close to the entity that was hit.
    Sweeping = "sweeping" {
        world: Fixed<String>,
        attacker: Fixed<Id>,
        target: Fixed<Id>,
        sides: f64,
        up: f64,
    }

    /// A living entity landed.
    Falling = "falling" {
        world: Fixed<String>,
        entity: Fixed<Id>,
        distance: f64,
        /// What the damage is multiplied with.
        damage: f32,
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

    /// How likely an anvil gets damaged.
    AnvilBreaking = "anvil_breaking" {
        world: Fixed<String>,
        player: Fixed<Id>,
        position: Fixed<Pos>,
        chance: f32,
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

    /// An enchanting table enchanted an item, which can still become another one.
    Enchanted = "enchanted" {
        world: Fixed<String>,
        player: Fixed<Id>,
        result: Stack,
    }

    /// A block is about to tell the blocks next to it that it changed.
    TellingNeighbors = "telling_neighbors" {
        world: Fixed<String>,
        position: Fixed<Pos>,
        block: Fixed<String>,
        /// A bit for each side: down, up, north, south, west and east.
        sides: u8,
    }
}
