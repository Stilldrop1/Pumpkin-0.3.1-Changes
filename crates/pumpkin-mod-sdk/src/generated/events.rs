/* This file is generated. Do not edit manually. */
use crate::types::{Id, Pos, Stack, State, Text, Vec3};
use crate::{Event, Fixed, record};
use alloc::string::String;
use alloc::vec::Vec;

record! {
    /// An event that occurs when an area effect cloud applies its effect to entities.
    pub struct AreaEffectCloudApply {
        /// Entity ID of the area effect cloud.
        pub entity_id: Fixed<i32>,
        /// List of affected entity IDs.
        pub affected_entities: Fixed<Vec<i32>>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for AreaEffectCloudApply {
    const NAME: &'static str = "pumpkin:area_effect_cloud_apply";
}

record! {
    /// An event that occurs when the number of arrows stuck in an entity changes.
    pub struct ArrowBodyCountChange {
        /// Entity ID.
        pub entity_id: Fixed<i32>,
        /// Old arrow count.
        pub old_amount: Fixed<u32>,
        /// New arrow count.
        pub new_amount: u32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for ArrowBodyCountChange {
    const NAME: &'static str = "pumpkin:arrow_body_count_change";
}

record! {
    /// An asynchronous event that occurs when a player sends a chat message.
    pub struct AsyncPlayerChat {
        /// The player sending the message.
        pub player: Fixed<Id>,
        /// The chat message content.
        pub message: String,
        /// The formatted chat message.
        pub format: Text,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for AsyncPlayerChat {
    const NAME: &'static str = "pumpkin:async_player_chat";
}

record! {
    /// An asynchronous event that occurs when a connection attempts to pre-login.
    pub struct AsyncPlayerPreLogin {
        /// The player username.
        pub player_name: Fixed<String>,
        /// The player unique ID.
        pub player_uuid: Fixed<Id>,
        /// The remote IP address.
        pub ip_address: Fixed<String>,
        /// The kick message if the connection is rejected.
        pub kick_message: Text,
        /// What the server decided.
        pub result: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for AsyncPlayerPreLogin {
    const NAME: &'static str = "pumpkin:async_player_pre_login";
}

record! {
    /// An event that occurs when a structure is asynchronously generated.
    pub struct AsyncStructureGenerate {
        pub world_name: Fixed<String>,
        pub structure_name: Fixed<String>,
        pub pos: Fixed<Pos>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for AsyncStructureGenerate {
    const NAME: &'static str = "pumpkin:async_structure_generate";
}

record! {
    /// An event that occurs when a structure is asynchronously spawned.
    pub struct AsyncStructureSpawn {
        pub world_name: Fixed<String>,
        pub structure_name: Fixed<String>,
        pub pos: Fixed<Pos>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for AsyncStructureSpawn {
    const NAME: &'static str = "pumpkin:async_structure_spawn";
}

record! {
    /// An event that occurs when a bat toggles its sleep state.
    pub struct BatToggleSleep {
        /// Bat entity ID.
        pub entity_id: Fixed<i32>,
        /// Whether the bat is now awake.
        pub is_awake: Fixed<bool>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BatToggleSleep {
    const NAME: &'static str = "pumpkin:bat_toggle_sleep";
}

record! {
    /// A Bedrock packet from a client on a non-current protocol before play, in the client's format.
    pub struct BedrockConnectionPacketReceived {
        pub connection_id: Fixed<u64>,
        pub protocol_version: Fixed<u32>,
        pub version: Fixed<String>,
        pub packet_id: i32,
        pub payload: Vec<u8>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BedrockConnectionPacketReceived {
    const NAME: &'static str = "pumpkin:bedrock_connection_packet_received";
}

record! {
    /// A Bedrock packet to a client on a non-current protocol before play, in the current server format.
    pub struct BedrockConnectionPacketSent {
        pub connection_id: Fixed<u64>,
        pub protocol_version: Fixed<u32>,
        pub version: Fixed<String>,
        pub packet_id: i32,
        pub payload: Vec<u8>,
        pub extra_packets: Vec<(i32, Vec<u8>)>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BedrockConnectionPacketSent {
    const NAME: &'static str = "pumpkin:bedrock_connection_packet_sent";
}

record! {
    /// An event that occurs when a player responds to a Bedrock custom form.
    pub struct BedrockFormResponse {
        /// The player who responded to the form.
        pub player: Fixed<Id>,
        /// The ID of the form.
        pub form_id: u32,
        /// The response data as a JSON string. None if the form was closed.
        pub response_data: Option<String>,
    }
}

impl Event for BedrockFormResponse {
    const NAME: &'static str = "pumpkin:bedrock_form_response";
}

record! {
    /// An event that occurs when a bell resonates and highlights nearby raiders.
    pub struct BellResonate {
        pub block_pos: Fixed<Pos>,
        pub world: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BellResonate {
    const NAME: &'static str = "pumpkin:bell_resonate";
}

record! {
    /// An event that occurs when a bell is rung.
    pub struct BellRing {
        pub block_pos: Fixed<Pos>,
        pub world: Fixed<String>,
        pub entity: Fixed<Option<Id>>,
        pub direction: Fixed<Option<String>>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BellRing {
    const NAME: &'static str = "pumpkin:bell_ring";
}

record! {
    /// An event that occurs when a block is broken.
    pub struct BlockBreak {
        /// The world in which the block is being broken.
        pub world: Fixed<String>,
        /// The player who is breaking the block, if applicable.
        pub player: Fixed<Option<Id>>,
        /// The block that is being broken.
        pub block: String,
        /// The position of the block that is being broken.
        pub block_position: Pos,
        /// The amount of experience gained from breaking the block.
        pub exp: u32,
        /// A boolean indicating whether the block should drop items.
        pub drop: bool,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BlockBreak {
    const NAME: &'static str = "pumpkin:block_break";
}

record! {
    /// An event that occurs when a player brushes a brushable block (e.g. suspicious sand/gravel).
    pub struct BlockBrush {
        pub block_pos: Fixed<Pos>,
        pub world: Fixed<String>,
        pub player: Fixed<Id>,
        pub item: Fixed<Stack>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BlockBrush {
    const NAME: &'static str = "pumpkin:block_brush";
}

record! {
    /// An event that occurs when a block is burned.
    pub struct BlockBurn {
        /// The world the block is burning in.
        pub world: Fixed<String>,
        /// The block that is igniting the fire.
        pub igniting_block: String,
        /// The block that is burning.
        pub block: String,
        /// The position of the burning block.
        pub block_pos: Pos,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BlockBurn {
    const NAME: &'static str = "pumpkin:block_burn";
}

record! {
    /// An event that occurs when a player attempts to build on a block.
    pub struct BlockCanBuild {
        /// The block that the player is attempting to build.
        pub block_to_build: String,
        /// A boolean indicating whether building is allowed.
        pub buildable: bool,
        /// The player attempting to build.
        pub player: Fixed<Id>,
        /// The block being built upon.
        pub block: String,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BlockCanBuild {
    const NAME: &'static str = "pumpkin:block_can_build";
}

record! {
    /// An event that occurs when a block cooks an item (e.g. campfire).
    pub struct BlockCook {
        pub block_pos: Fixed<Pos>,
        pub world: Fixed<String>,
        pub source: Fixed<Stack>,
        pub result: Fixed<Stack>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BlockCook {
    const NAME: &'static str = "pumpkin:block_cook";
}

record! {
    /// An event that occurs when a player stops damaging/mining a block before breaking it.
    pub struct BlockDamageAbort {
        pub player: Fixed<Id>,
        pub block_pos: Fixed<Pos>,
        pub world: Fixed<String>,
        pub item_in_hand: Fixed<Stack>,
    }
}

impl Event for BlockDamageAbort {
    const NAME: &'static str = "pumpkin:block_damage_abort";
}

record! {
    /// An event that occurs when a player damages / breaks a block.
    pub struct BlockDamage {
        /// The player damaging the block.
        pub player: Fixed<Id>,
        /// The block being damaged.
        pub block: String,
        /// The position of the block.
        pub block_pos: Pos,
        /// Whether the block is instantly broken.
        pub insta_break: bool,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BlockDamage {
    const NAME: &'static str = "pumpkin:block_damage";
}

record! {
    /// An event that occurs when a block is destroyed because its supporting block was removed
    /// or its neighbor state became invalid (e.g. signs, torches, doors, rails).
    pub struct BlockDestroy {
        pub world: Fixed<String>,
        pub block: String,
        pub block_pos: Pos,
        pub should_drop: bool,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BlockDestroy {
    const NAME: &'static str = "pumpkin:block_destroy";
}

record! {
    /// An event that occurs when a dispenser equips armor on an entity.
    pub struct BlockDispenseArmor {
        pub block_pos: Fixed<Pos>,
        pub world: Fixed<String>,
        pub target: Fixed<Id>,
        pub item: Fixed<Stack>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BlockDispenseArmor {
    const NAME: &'static str = "pumpkin:block_dispense_armor";
}

record! {
    /// An event that occurs when a block dispenses an item.
    pub struct BlockDispense {
        pub block_pos: Pos,
        pub item_name: String,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BlockDispense {
    const NAME: &'static str = "pumpkin:block_dispense";
}

record! {
    /// An event that occurs when a block dispenses loot (e.g. vault, trial spawner).
    pub struct BlockDispenseLoot {
        pub block_pos: Fixed<Pos>,
        pub world: Fixed<String>,
        pub items: Fixed<Vec<Stack>>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BlockDispenseLoot {
    const NAME: &'static str = "pumpkin:block_dispense_loot";
}

record! {
    /// An event that occurs when a block drops items into the world.
    pub struct BlockDropItem {
        pub block_pos: Fixed<Pos>,
        pub world: Fixed<String>,
        pub player: Fixed<Option<Id>>,
        pub items: Fixed<Vec<Stack>>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BlockDropItem {
    const NAME: &'static str = "pumpkin:block_drop_item";
}

record! {
    /// An event that occurs when a block gives experience (e.g. mining ore).
    pub struct BlockExp {
        pub block_pos: Fixed<Pos>,
        pub world: Fixed<String>,
        pub exp: i32,
    }
}

impl Event for BlockExp {
    const NAME: &'static str = "pumpkin:block_exp";
}

record! {
    /// An event that occurs when a block explodes.
    pub struct BlockExplode {
        pub world: Fixed<String>,
        pub block_pos: Pos,
        pub yield_rate: f32,
        pub affected_blocks: Vec<Pos>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BlockExplode {
    const NAME: &'static str = "pumpkin:block_explode";
}

record! {
    /// An event that occurs when a block fades or melts away (e.g. ice, snow).
    pub struct BlockFade {
        pub world: Fixed<String>,
        /// The position of the fading block.
        pub block_pos: Pos,
        /// The block fading.
        pub block: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BlockFade {
    const NAME: &'static str = "pumpkin:block_fade";
}

record! {
    /// An event that occurs when a block is fertilized.
    pub struct BlockFertilize {
        pub block_pos: Fixed<Pos>,
        pub world: Fixed<String>,
        pub player: Fixed<Option<Id>>,
        pub changed_blocks: Fixed<Vec<(Pos, State)>>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BlockFertilize {
    const NAME: &'static str = "pumpkin:block_fertilize";
}

record! {
    /// An event that occurs when a block forms naturally (e.g. ice, snow, cobblestone).
    pub struct BlockForm {
        pub world: Fixed<String>,
        /// The position where the block forms.
        pub block_pos: Pos,
        /// The formed block type.
        pub block: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BlockForm {
    const NAME: &'static str = "pumpkin:block_form";
}

record! {
    /// An event that occurs when a block (such as fluid) spreads/flows from one location to another.
    pub struct BlockFromTo {
        pub world: Fixed<String>,
        /// The source block position.
        pub from_pos: Pos,
        /// The destination block position.
        pub to_pos: Pos,
        /// The block flowing.
        pub block: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BlockFromTo {
    const NAME: &'static str = "pumpkin:block_from_to";
}

record! {
    /// An event that occurs when a block grows.
    pub struct BlockGrow {
        /// The world where growth is happening.
        pub world: Fixed<String>,
        /// The original block before growth.
        pub old_block: String,
        /// The original block state id.
        pub old_state_id: State,
        /// The new block targeted by growth.
        pub new_block: String,
        /// The new block state id to apply.
        pub new_state_id: State,
        /// The position of the growing block.
        pub block_pos: Pos,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BlockGrow {
    const NAME: &'static str = "pumpkin:block_grow";
}

record! {
    /// An event that occurs when a block ignites.
    pub struct BlockIgnite {
        /// The position of the ignited block.
        pub block_pos: Pos,
        /// The block that ignited this block.
        pub igniting_block: String,
        /// The player that ignited the block, if any.
        pub player: Fixed<Option<Id>>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BlockIgnite {
    const NAME: &'static str = "pumpkin:block_ignite";
}

record! {
    /// An event that occurs when multiple blocks are placed at once (e.g. bed, door).
    pub struct BlockMultiPlace {
        pub player: Fixed<Id>,
        pub world: Fixed<String>,
        pub placed_blocks: Fixed<Vec<(Pos, State)>>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BlockMultiPlace {
    const NAME: &'static str = "pumpkin:block_multi_place";
}

record! {
    /// An event that occurs when a block physics check is run.
    pub struct BlockPhysics {
        pub world: Fixed<String>,
        pub block_pos: Pos,
        pub changed_pos: Pos,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BlockPhysics {
    const NAME: &'static str = "pumpkin:block_physics";
}

record! {
    /// An event that occurs when a piston extends.
    pub struct BlockPistonExtend {
        pub world: Fixed<String>,
        pub block_pos: Fixed<Pos>,
        pub direction: Fixed<String>,
        pub blocks: Fixed<Vec<Pos>>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BlockPistonExtend {
    const NAME: &'static str = "pumpkin:block_piston_extend";
}

record! {
    /// An event that occurs when a piston retracts.
    pub struct BlockPistonRetract {
        pub world: Fixed<String>,
        pub block_pos: Fixed<Pos>,
        pub direction: Fixed<String>,
        pub blocks: Fixed<Vec<Pos>>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BlockPistonRetract {
    const NAME: &'static str = "pumpkin:block_piston_retract";
}

record! {
    /// An event that occurs when a block is placed.
    pub struct BlockPlace {
        /// The player placing the block.
        pub player: Fixed<Id>,
        /// The block that is being placed.
        pub block_placed: String,
        /// The block that the new block is being placed against.
        pub block_placed_against: String,
        /// The position where the block is being placed.
        pub block_position: Pos,
        /// A boolean indicating whether the player can build.
        pub can_build: bool,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BlockPlace {
    const NAME: &'static str = "pumpkin:block_place";
}

record! {
    /// An event that occurs when a block receives a game event (e.g. sculk sensor).
    pub struct BlockReceiveGame {
        pub block_pos: Fixed<Pos>,
        pub world: Fixed<String>,
        pub game_event: Fixed<String>,
        pub source_entity: Fixed<Option<Id>>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BlockReceiveGame {
    const NAME: &'static str = "pumpkin:block_receive_game";
}

record! {
    /// An event that occurs when a block's redstone level changes.
    pub struct BlockRedstone {
        /// The world where the redstone level changed.
        pub world: Fixed<String>,
        /// The block state id whose redstone power changed.
        pub block_state_id: State,
        /// The position of the block.
        pub block_pos: Pos,
        /// The old redstone current.
        pub old_current: i32,
        /// The new redstone current.
        pub new_current: i32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BlockRedstone {
    const NAME: &'static str = "pumpkin:block_redstone";
}

record! {
    /// An event that occurs when a dispenser shears an entity.
    pub struct BlockShearEntity {
        pub block_pos: Fixed<Pos>,
        pub world: Fixed<String>,
        pub target: Fixed<Id>,
        pub item: Fixed<Stack>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BlockShearEntity {
    const NAME: &'static str = "pumpkin:block_shear_entity";
}

record! {
    /// An event that occurs when a block spreads to another position based on world conditions (e.g. grass, mycelium, fire).
    pub struct BlockSpread {
        pub source_pos: Fixed<Pos>,
        pub target_pos: Fixed<Pos>,
        pub world: Fixed<String>,
        pub new_state_id: State,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BlockSpread {
    const NAME: &'static str = "pumpkin:block_spread";
}

record! {
    /// An event that occurs when a brewing stand finishes brewing potion(s).
    pub struct Brew {
        /// The block position of the brewing stand.
        pub block_pos: Pos,
        /// The remaining fuel power.
        pub fuel_level: u8,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for Brew {
    const NAME: &'static str = "pumpkin:brew";
}

record! {
    /// An event that occurs when fuel is refilled or consumed in a brewing stand.
    pub struct BrewingStandFuel {
        /// The block position of the brewing stand.
        pub block_pos: Pos,
        /// The fuel power amount.
        pub fuel_power: u16,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BrewingStandFuel {
    const NAME: &'static str = "pumpkin:brewing_stand_fuel";
}

record! {
    /// An event that occurs when a brewing stand starts brewing.
    pub struct BrewingStart {
        pub block_pos: Fixed<Pos>,
        pub world: Fixed<String>,
        pub brewing_time: i32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for BrewingStart {
    const NAME: &'static str = "pumpkin:brewing_start";
}

record! {
    /// An event that occurs when a campfire starts cooking an item.
    pub struct CampfireStart {
        pub block_pos: Fixed<Pos>,
        pub world: Fixed<String>,
        pub item: Fixed<Stack>,
        pub slot: Fixed<u8>,
        pub cooking_time: i32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for CampfireStart {
    const NAME: &'static str = "pumpkin:campfire_start";
}

record! {
    /// An event that occurs when a cauldron's level changes.
    pub struct CauldronLevelChange {
        pub block_pos: Fixed<Pos>,
        pub world: Fixed<String>,
        pub old_level: Fixed<i32>,
        pub new_level: i32,
        pub reason: Fixed<String>,
        pub entity: Fixed<Option<Id>>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for CauldronLevelChange {
    const NAME: &'static str = "pumpkin:cauldron_level_change";
}

record! {
    /// An event that occurs when a chunk is loaded in a world.
    pub struct ChunkLoad {
        /// The world in which the chunk is being loaded.
        pub world: Fixed<String>,
        /// The chunk that was loaded.
        pub chunk: Fixed<(i32, i32)>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for ChunkLoad {
    const NAME: &'static str = "pumpkin:chunk_load";
}

record! {
    /// An event that occurs when a chunk is populated / generated.
    pub struct ChunkPopulate {
        /// Chunk coordinates.
        pub chunk_pos: Fixed<(i32, i32)>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for ChunkPopulate {
    const NAME: &'static str = "pumpkin:chunk_populate";
}

record! {
    /// An event that occurs when a chunk is saved in a world.
    pub struct ChunkSave {
        /// The world in which the chunk is being saved.
        pub world: Fixed<String>,
        /// The chunk that is being saved. The save goes on without waiting for plugins.
        pub chunk: Fixed<(i32, i32)>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for ChunkSave {
    const NAME: &'static str = "pumpkin:chunk_save";
}

record! {
    /// An event that occurs when a chunk is sent to a client.
    pub struct ChunkSend {
        /// The world from which the chunk is being sent.
        pub world: Fixed<String>,
        /// The chunk data being sent.
        pub chunk: Fixed<(i32, i32)>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for ChunkSend {
    const NAME: &'static str = "pumpkin:chunk_send";
}

record! {
    /// An event that occurs when a chunk is unloaded.
    pub struct ChunkUnload {
        /// Chunk coordinates.
        pub chunk_pos: Fixed<(i32, i32)>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for ChunkUnload {
    const NAME: &'static str = "pumpkin:chunk_unload";
}

record! {
    /// An event that occurs when a player crafts an item.
    pub struct CraftItem {
        /// The player crafting the item.
        pub player: Fixed<Id>,
        /// The recipe identifier.
        pub recipe_id: String,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for CraftItem {
    const NAME: &'static str = "pumpkin:craft_item";
}

record! {
    /// An event that occurs when an automated crafter crafts an item.
    pub struct CrafterCraft {
        pub block_pos: Fixed<Pos>,
        pub world: Fixed<String>,
        pub result: Fixed<Stack>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for CrafterCraft {
    const NAME: &'static str = "pumpkin:crafter_craft";
}

record! {
    /// An event that occurs when a creature spawns.
    pub struct CreatureSpawn {
        /// The ID of the spawned creature.
        pub entity_id: Fixed<i32>,
        /// The registry name of the entity type.
        pub entity_type: Fixed<String>,
        /// The position where the creature spawned.
        pub position: Fixed<Vec3>,
        /// The world in which the creature spawned.
        pub world: Fixed<String>,
        /// The reason why the creature spawned, see `CreatureSpawnReason`.
        pub spawn_reason: Fixed<String>,
        /// The player who caused the spawn, `None` for other sources such as a dispenser.
        pub player: Fixed<Option<Id>>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for CreatureSpawn {
    const NAME: &'static str = "pumpkin:creature_spawn";
}

record! {
    /// An event that occurs when a creeper is powered.
    pub struct CreeperPower {
        /// Creeper entity ID.
        pub entity_id: Fixed<i32>,
        /// Lightning bolt entity ID if caused by lightning.
        pub lightning_id: Fixed<Option<i32>>,
        /// Power cause.
        pub cause: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for CreeperPower {
    const NAME: &'static str = "pumpkin:creeper_power";
}

record! {
    /// An event that occurs when a dialog is cleared for a player.
    pub struct DialogClear {
        /// The player whose dialog is being cleared.
        pub player: Fixed<Id>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for DialogClear {
    const NAME: &'static str = "pumpkin:dialog_clear";
}

record! {
    /// An event that occurs when a player clicks a custom dialog button.
    pub struct DialogClickAction {
        /// The player who clicked the button.
        pub player: Fixed<Id>,
        /// The unique identifier for the action.
        pub id: String,
        /// Optional binary data associated with the action.
        pub payload: Option<Vec<u8>>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for DialogClickAction {
    const NAME: &'static str = "pumpkin:dialog_click_action";
}

record! {
    /// An event that occurs when a dialog is shown to a player.
    pub struct DialogShow {
        /// The player receiving the dialog.
        pub player: Fixed<Id>,
        /// The dialog being shown.
        pub dialog: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for DialogShow {
    const NAME: &'static str = "pumpkin:dialog_show";
}

record! {
    /// An event triggered when an item is enchanted at an enchanting table.
    pub struct EnchantItem {
        /// The player enchanting the item.
        pub player: Fixed<Id>,
        /// The item being enchanted.
        pub item: Stack,
        /// The button index selected (0, 1, or 2).
        pub option: i32,
        /// The cost in experience levels for the enchantment.
        pub exp_level_cost: i32,
        /// The list of enchantments and levels to apply.
        pub enchantments_to_add: Vec<(String, i32)>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EnchantItem {
    const NAME: &'static str = "pumpkin:enchant_item";
}

record! {
    /// An event that occurs when an Ender Dragon changes its phase.
    pub struct EnderDragonChangePhase {
        /// The ID of the Ender Dragon.
        pub entity_id: Fixed<i32>,
        /// The current dragon phase.
        pub current_phase: Fixed<String>,
        /// The new dragon phase.
        pub new_phase: String,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EnderDragonChangePhase {
    const NAME: &'static str = "pumpkin:ender_dragon_change_phase";
}

record! {
    /// An event that occurs when entities in a chunk are loaded.
    pub struct EntitiesLoad {
        /// Chunk coordinates.
        pub chunk_pos: Fixed<(i32, i32)>,
        /// Entity count.
        pub entity_count: Fixed<u64>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntitiesLoad {
    const NAME: &'static str = "pumpkin:entities_load";
}

record! {
    /// An event that occurs when entities in a chunk are unloaded.
    pub struct EntitiesUnload {
        /// Chunk coordinates.
        pub chunk_pos: Fixed<(i32, i32)>,
        /// Entity count.
        pub entity_count: Fixed<u64>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntitiesUnload {
    const NAME: &'static str = "pumpkin:entities_unload";
}

record! {
    /// An event that occurs when an entity's remaining air supply changes.
    pub struct EntityAirChange {
        /// The ID of the entity.
        pub entity_id: i32,
        /// The new air amount.
        pub amount: i32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityAirChange {
    const NAME: &'static str = "pumpkin:entity_air_change";
}

record! {
    /// An event that occurs when a block forms as a result of an entity's actions (e.g. frost walker, snow golem).
    pub struct EntityBlockForm {
        pub entity: Fixed<Id>,
        pub block_pos: Fixed<Pos>,
        pub world: Fixed<String>,
        pub new_state_id: State,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityBlockForm {
    const NAME: &'static str = "pumpkin:entity_block_form";
}

record! {
    /// An event that occurs when an entity breaks a door.
    pub struct EntityBreakDoor {
        /// The ID of the entity.
        pub entity_id: Fixed<i32>,
        /// Position of the door block.
        pub block_pos: Fixed<Pos>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityBreakDoor {
    const NAME: &'static str = "pumpkin:entity_break_door";
}

record! {
    /// An event that occurs when two entities breed to create a child.
    pub struct EntityBreed {
        /// The ID of the parent 1 entity.
        pub father_id: i32,
        /// The ID of the parent 2 entity.
        pub mother_id: i32,
        /// The ID of the child entity, `-1` when breeding spawns none (frogs lay spawn instead).
        pub child_id: i32,
        /// Experience the parents drop. Modifiable.
        pub experience: i32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityBreed {
    const NAME: &'static str = "pumpkin:entity_breed";
}

record! {
    /// An event that occurs when an entity changes a block in the world.
    pub struct EntityChangeBlock {
        /// The ID of the entity.
        pub entity_id: Fixed<i32>,
        /// Position of the block.
        pub block_pos: Fixed<Pos>,
        /// The new block state identifier.
        pub new_block: String,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityChangeBlock {
    const NAME: &'static str = "pumpkin:entity_change_block";
}

record! {
    /// An event that occurs when an entity is set on fire by a block.
    pub struct EntityCombustByBlock {
        /// Entity ID.
        pub entity_id: Fixed<i32>,
        /// Combuster block pos.
        pub combuster: Fixed<Pos>,
        /// Combust duration in seconds.
        pub duration: f32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityCombustByBlock {
    const NAME: &'static str = "pumpkin:entity_combust_by_block";
}

record! {
    /// An event that occurs when an entity is set on fire by another entity.
    pub struct EntityCombustByEntity {
        /// Entity ID being combusted.
        pub entity_id: Fixed<i32>,
        /// Combuster entity ID.
        pub combuster_id: Fixed<i32>,
        /// Combust duration in seconds.
        pub duration: f32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityCombustByEntity {
    const NAME: &'static str = "pumpkin:entity_combust_by_entity";
}

record! {
    /// An event that occurs when an entity catches fire.
    pub struct EntityCombust {
        /// The ID of the entity that caught fire.
        pub entity_id: i32,
        /// The duration in seconds the entity will burn.
        pub duration_secs: f32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityCombust {
    const NAME: &'static str = "pumpkin:entity_combust";
}

record! {
    /// An event that occurs when an entity takes damage from a block.
    pub struct EntityDamageByBlock {
        pub world: Fixed<String>,
        /// The ID of the entity taking damage.
        pub entity_id: Fixed<i32>,
        /// The position of the damaging block, if known.
        pub damager_pos: Fixed<Option<Pos>>,
        /// The amount of damage dealt.
        pub damage: f32,
        /// The damage cause.
        pub cause: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityDamageByBlock {
    const NAME: &'static str = "pumpkin:entity_damage_by_block";
}

record! {
    /// An event that occurs when an entity takes damage from another entity.
    pub struct EntityDamageByEntity {
        pub world: Fixed<String>,
        /// The ID of the entity taking damage.
        pub entity_id: Fixed<i32>,
        /// The ID of the damaging entity.
        pub damager_id: Fixed<i32>,
        /// The UUID of the projectile shooter / indirect owner, if different from the direct damager.
        pub shooter_uuid: Fixed<Option<Id>>,
        /// The amount of damage dealt.
        pub damage: f32,
        /// The damage cause.
        pub cause: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityDamageByEntity {
    const NAME: &'static str = "pumpkin:entity_damage_by_entity";
}

record! {
    /// An event that occurs when an entity takes damage.
    pub struct EntityDamage {
        pub world: Fixed<String>,
        /// The ID of the entity taking damage.
        pub entity_id: i32,
        /// The amount of damage taken.
        pub damage: f32,
        /// The damage type.
        pub damage_type: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityDamage {
    const NAME: &'static str = "pumpkin:entity_damage";
}

record! {
    /// An event that occurs when an entity dies, before its drops appear.
    pub struct EntityDeath {
        /// The ID of the entity that died.
        pub entity_id: i32,
        /// The amount of experience dropped by the entity.
        pub dropped_exp: i32,
        /// The dropped items.
        pub drops: Vec<Stack>,
        /// The kind of damage that killed the entity.
        pub damage_type: Fixed<String>,
        /// Who is responsible, such as the shooter of an arrow.
        pub killer: Fixed<Option<Id>>,
        /// What touched the entity, such as the arrow.
        pub direct_killer: Fixed<Option<Id>>,
    }
}

impl Event for EntityDeath {
    const NAME: &'static str = "pumpkin:entity_death";
}

record! {
    /// An event that occurs when an entity dismounts another entity.
    pub struct EntityDismount {
        /// The ID of the dismounting entity.
        pub entity_id: i32,
        /// The ID of the vehicle entity being dismounted.
        pub dismounted_id: i32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityDismount {
    const NAME: &'static str = "pumpkin:entity_dismount";
}

record! {
    /// An event that occurs when an entity drops an item.
    pub struct EntityDropItem {
        /// The ID of the entity.
        pub entity_id: Fixed<i32>,
        /// Registry name of the item.
        pub item_name: Fixed<String>,
        /// Amount dropped.
        pub count: Fixed<u8>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityDropItem {
    const NAME: &'static str = "pumpkin:entity_drop_item";
}

record! {
    /// An event that occurs when an entity is dyed.
    pub struct EntityDye {
        /// The ID of the dyed entity.
        pub entity_id: i32,
        /// The color applied.
        pub color: Fixed<String>,
        /// The player dyeing the entity, if any.
        pub player: Fixed<Option<Id>>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityDye {
    const NAME: &'static str = "pumpkin:entity_dye";
}

record! {
    /// An event that occurs when an entity enters a block.
    pub struct EntityEnterBlock {
        /// The ID of the entity.
        pub entity_id: Fixed<i32>,
        /// Position of the block entered.
        pub block_pos: Fixed<Pos>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityEnterBlock {
    const NAME: &'static str = "pumpkin:entity_enter_block";
}

record! {
    /// An event that occurs when an animal enters love mode for breeding.
    pub struct EntityEnterLoveMode {
        /// The ID of the animal entering love mode.
        pub entity_id: i32,
        /// The ID of the human player that fed the animal, if any.
        pub human_entity_id: Option<i32>,
        /// The duration of love mode in ticks.
        pub ticks_in_love: i32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityEnterLoveMode {
    const NAME: &'static str = "pumpkin:entity_enter_love_mode";
}

record! {
    /// An event that occurs when an entity experiences hunger exhaustion.
    pub struct EntityExhaustion {
        /// The ID of the entity.
        pub entity_id: Fixed<i32>,
        /// The amount of exhaustion added.
        pub exhaustion: f32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityExhaustion {
    const NAME: &'static str = "pumpkin:entity_exhaustion";
}

record! {
    /// An event that occurs when an entity explodes.
    pub struct EntityExplode {
        pub world: Fixed<String>,
        /// The ID of the exploding entity.
        pub entity_id: i32,
        /// The position where the explosion occurred.
        pub position: Vec3,
        /// The yield rate of blocks destroyed.
        pub yield_rate: f32,
        /// The list of block positions affected by the explosion.
        pub affected_blocks: Vec<Pos>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityExplode {
    const NAME: &'static str = "pumpkin:entity_explode";
}

record! {
    /// An event that occurs when an entity interacts with a block.
    pub struct EntityInteract {
        /// The ID of the entity.
        pub entity_id: Fixed<i32>,
        /// Position of the interacted block.
        pub block_pos: Fixed<Pos>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityInteract {
    const NAME: &'static str = "pumpkin:entity_interact";
}

record! {
    /// An event that occurs when an entity is knocked back by another entity.
    pub struct EntityKnockbackByEntity {
        /// Entity ID receiving knockback.
        pub entity_id: Fixed<i32>,
        /// Entity ID causing knockback.
        pub hit_by_id: Fixed<i32>,
        /// Knockback force.
        pub force: f64,
        /// X velocity change.
        pub x: f64,
        /// Y velocity change.
        pub y: f64,
        /// Z velocity change.
        pub z: f64,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityKnockbackByEntity {
    const NAME: &'static str = "pumpkin:entity_knockback_by_entity";
}

record! {
    /// An event that occurs when an entity receives knockback.
    pub struct EntityKnockback {
        /// The ID of the entity receiving knockback.
        pub entity_id: Fixed<i32>,
        /// The ID of the entity that caused the knockback, if any.
        pub hit_by_id: Fixed<Option<i32>>,
        /// The knockback vector.
        pub knockback: Vec3,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityKnockback {
    const NAME: &'static str = "pumpkin:entity_knockback";
}

record! {
    /// An event that occurs when an entity mounts another entity.
    pub struct EntityMount {
        /// The ID of the mounting entity.
        pub entity_id: i32,
        /// The ID of the vehicle entity being mounted.
        pub mount_id: i32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityMount {
    const NAME: &'static str = "pumpkin:entity_mount";
}

record! {
    /// An event that occurs when an entity picks up an item stack.
    pub struct EntityPickupItem {
        /// The ID of the picking entity.
        pub entity_id: i32,
        /// The registry name of the item.
        pub item_name: String,
        /// The count of items picked up.
        pub count: u8,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityPickupItem {
    const NAME: &'static str = "pumpkin:entity_pickup_item";
}

record! {
    /// An event that occurs when an entity places a block.
    pub struct EntityPlace {
        /// The ID of the entity.
        pub entity_id: Fixed<i32>,
        /// Position of the placed block.
        pub block_pos: Fixed<Pos>,
        /// The placed block state identifier.
        pub block_name: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityPlace {
    const NAME: &'static str = "pumpkin:entity_place";
}

record! {
    /// An event that occurs when an entity enters a portal.
    pub struct EntityPortalEnter {
        /// Entity ID.
        pub entity_id: Fixed<i32>,
        /// Location of the portal block entered.
        pub location: Fixed<Pos>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityPortalEnter {
    const NAME: &'static str = "pumpkin:entity_portal_enter";
}

record! {
    /// An event that occurs when an entity enters a portal to travel between dimensions.
    pub struct EntityPortal {
        /// The ID of the entity entering the portal.
        pub entity_id: i32,
        /// The position of the portal block.
        pub portal_pos: Pos,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityPortal {
    const NAME: &'static str = "pumpkin:entity_portal";
}

record! {
    /// An event that occurs when an entity exits a portal.
    pub struct EntityPortalExit {
        /// Entity ID.
        pub entity_id: Fixed<i32>,
        /// Portal from position.
        pub from_pos: Fixed<Pos>,
        /// Destination position.
        pub to_pos: Option<Pos>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityPortalExit {
    const NAME: &'static str = "pumpkin:entity_portal_exit";
}

record! {
    /// An event that occurs when an entity's pose changes.
    pub struct EntityPoseChange {
        /// The ID of the entity.
        pub entity_id: Fixed<i32>,
        /// The new pose name.
        pub pose: String,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityPoseChange {
    const NAME: &'static str = "pumpkin:entity_pose_change";
}

record! {
    /// An event that occurs when a potion status effect is applied to an entity.
    pub struct EntityPotionEffect {
        /// The ID of the entity.
        pub entity_id: Fixed<i32>,
        /// Effect name.
        pub effect_name: Fixed<String>,
        /// Duration in ticks.
        pub duration: i32,
        /// Amplifier.
        pub amplifier: u8,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityPotionEffect {
    const NAME: &'static str = "pumpkin:entity_potion_effect";
}

record! {
    /// An event that occurs when an entity regains health.
    pub struct EntityRegainHealth {
        /// The ID of the entity regaining health.
        pub entity_id: i32,
        /// The amount of health regained.
        pub amount: f32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityRegainHealth {
    const NAME: &'static str = "pumpkin:entity_regain_health";
}

record! {
    /// An event that occurs when an entity is removed from the world.
    pub struct EntityRemove {
        /// Entity ID.
        pub entity_id: Fixed<i32>,
        /// Removal cause.
        pub cause: String,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityRemove {
    const NAME: &'static str = "pumpkin:entity_remove";
}

record! {
    /// An event that occurs when an entity is saved from death by Totem of Undying.
    pub struct EntityResurrect {
        /// The ID of the resurrected entity.
        pub entity_id: i32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityResurrect {
    const NAME: &'static str = "pumpkin:entity_resurrect";
}

record! {
    /// An event that occurs when an entity shoots a bow or crossbow.
    pub struct EntityShootBow {
        /// The ID of the shooting entity.
        pub entity_id: i32,
        /// The registry name of the weapon item.
        pub weapon_name: String,
        /// The shot force/velocity factor.
        pub force: f32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityShootBow {
    const NAME: &'static str = "pumpkin:entity_shoot_bow";
}

record! {
    /// An event that occurs when an entity is spawned into a world.
    pub struct EntitySpawn {
        /// The ID of the spawned entity.
        pub entity_id: i32,
        /// The registry name of the entity type.
        pub entity_type: String,
        /// The position where the entity is spawned.
        pub position: Vec3,
        /// The world in which the entity is spawned.
        pub world: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntitySpawn {
    const NAME: &'static str = "pumpkin:entity_spawn";
}

record! {
    /// An event that occurs when a spellcasting entity casts a spell.
    pub struct EntitySpellCast {
        /// The ID of the spellcaster entity.
        pub entity_id: Fixed<i32>,
        /// The spell name being cast.
        pub spell: String,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntitySpellCast {
    const NAME: &'static str = "pumpkin:entity_spell_cast";
}

record! {
    /// An event that occurs when an entity is tamed by a player.
    pub struct EntityTame {
        /// The ID of the tamed entity.
        pub entity_id: i32,
        /// The player taming the entity.
        pub owner: Fixed<Id>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityTame {
    const NAME: &'static str = "pumpkin:entity_tame";
}

record! {
    /// An event that occurs when an entity targets a block.
    pub struct EntityTargetBlock {
        /// Entity ID.
        pub entity_id: Fixed<i32>,
        /// Targeted block position.
        pub block_pos: Fixed<Pos>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityTargetBlock {
    const NAME: &'static str = "pumpkin:entity_target_block";
}

record! {
    /// An event that occurs when a mob targets another entity or drops its target.
    pub struct EntityTarget {
        /// The ID of the targeting entity.
        pub entity_id: i32,
        /// The ID of the target entity, if any.
        pub target_id: Option<i32>,
        pub reason: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityTarget {
    const NAME: &'static str = "pumpkin:entity_target";
}

record! {
    /// An event that occurs when an entity targets a living entity.
    pub struct EntityTargetLivingEntity {
        /// The ID of the targeting entity.
        pub entity_id: Fixed<i32>,
        /// The ID of the target living entity, if any.
        pub target_id: Option<i32>,
        /// The targeting reason.
        pub reason: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityTargetLivingEntity {
    const NAME: &'static str = "pumpkin:entity_target_living_entity";
}

record! {
    /// An event that occurs when an entity teleports.
    pub struct EntityTeleport {
        /// The entity ID.
        pub entity_id: i32,
        /// The origin position.
        pub from_position: Vec3,
        /// The destination position.
        pub to_position: Vec3,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityTeleport {
    const NAME: &'static str = "pumpkin:entity_teleport";
}

record! {
    /// An event that occurs when an entity starts or stops gliding with an elytra.
    pub struct EntityToggleGlide {
        /// The ID of the entity.
        pub entity_id: i32,
        /// Whether the entity is now gliding.
        pub is_gliding: bool,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityToggleGlide {
    const NAME: &'static str = "pumpkin:entity_toggle_glide";
}

record! {
    /// An event that occurs when a tamed animal is ordered to sit or to stand up.
    pub struct EntityToggleSit {
        /// The ID of the animal.
        pub entity_id: i32,
        /// Whether the animal is now ordered to sit.
        pub sitting: bool,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityToggleSit {
    const NAME: &'static str = "pumpkin:entity_toggle_sit";
}

record! {
    /// An event that occurs when an entity starts or stops swimming.
    pub struct EntityToggleSwim {
        /// The ID of the entity.
        pub entity_id: Fixed<i32>,
        /// Whether the entity is swimming.
        pub is_swimming: bool,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityToggleSwim {
    const NAME: &'static str = "pumpkin:entity_toggle_swim";
}

record! {
    /// An event that occurs when an entity transforms into another entity.
    pub struct EntityTransform {
        /// The ID of the original entity.
        pub entity_id: i32,
        /// The ID of the new transformed entity.
        pub new_entity_id: i32,
        /// The reason for transformation.
        pub transform_reason: String,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityTransform {
    const NAME: &'static str = "pumpkin:entity_transform";
}

record! {
    /// An event that occurs when an entity is unleashed.
    pub struct EntityUnleash {
        /// Entity ID being unleashed.
        pub entity_id: Fixed<i32>,
        /// Unleash reason.
        pub reason: String,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for EntityUnleash {
    const NAME: &'static str = "pumpkin:entity_unleash";
}

record! {
    /// An event that occurs when an experience bottle breaks.
    pub struct ExpBottle {
        /// Bottle entity ID.
        pub entity_id: Fixed<i32>,
        /// Experience amount.
        pub experience: i32,
        /// Location of the bottle break.
        pub location: Fixed<Pos>,
        /// Whether to show the particle effect.
        pub show_effect: bool,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for ExpBottle {
    const NAME: &'static str = "pumpkin:exp_bottle";
}

record! {
    /// An event that occurs when an entity is primed to explode.
    pub struct ExplosionPrime {
        /// The ID of the entity.
        pub entity_id: Fixed<i32>,
        /// The explosion radius.
        pub radius: f32,
        /// Whether it creates fire.
        pub fire: bool,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for ExplosionPrime {
    const NAME: &'static str = "pumpkin:explosion_prime";
}

record! {
    /// An event that occurs when a firework rocket explodes.
    pub struct FireworkExplode {
        /// The ID of the firework entity.
        pub entity_id: Fixed<i32>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for FireworkExplode {
    const NAME: &'static str = "pumpkin:firework_explode";
}

record! {
    /// An event that occurs when a fluid's level changes.
    pub struct FluidLevelChange {
        pub block_pos: Fixed<Pos>,
        pub world: Fixed<String>,
        pub new_state_id: State,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for FluidLevelChange {
    const NAME: &'static str = "pumpkin:fluid_level_change";
}

record! {
    /// An event that occurs when an entity's food level changes.
    pub struct FoodLevelChange {
        /// Entity ID.
        pub entity_id: Fixed<i32>,
        /// The new food level.
        pub food_level: u8,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for FoodLevelChange {
    const NAME: &'static str = "pumpkin:food_level_change";
}

record! {
    /// An event that occurs when an item is consumed as fuel in a furnace.
    pub struct FurnaceBurn {
        /// The position of the furnace block.
        pub block_pos: Pos,
        /// The registry key of the fuel item.
        pub fuel_item: String,
        /// The burn time in ticks.
        pub burn_time: u32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for FurnaceBurn {
    const NAME: &'static str = "pumpkin:furnace_burn";
}

record! {
    /// An event that occurs when a player extracts items from a furnace output slot.
    pub struct FurnaceExtract {
        /// The player taking the item.
        pub player: Fixed<Id>,
        /// The position of the furnace block.
        pub block_pos: Pos,
        /// The registry key of the extracted item.
        pub item_id: String,
        /// The amount of item extracted.
        pub item_amount: u32,
        /// The experience gained from extracting.
        pub exp_gained: f32,
    }
}

impl Event for FurnaceExtract {
    const NAME: &'static str = "pumpkin:furnace_extract";
}

record! {
    /// An event that occurs when a furnace smelts an item.
    pub struct FurnaceSmelt {
        /// The position of the furnace block.
        pub block_pos: Pos,
        /// The source item being smelted.
        pub source_item: String,
        /// The resulting smelted item.
        pub result_item: String,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for FurnaceSmelt {
    const NAME: &'static str = "pumpkin:furnace_smelt";
}

record! {
    /// An event that occurs when a furnace starts smelting an item.
    pub struct FurnaceStartSmelt {
        /// The position of the furnace block.
        pub block_pos: Pos,
        /// The registry key of the item to smelt.
        pub source_item: String,
        /// Total cooking time required in ticks.
        pub cooking_time: u32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for FurnaceStartSmelt {
    const NAME: &'static str = "pumpkin:furnace_start_smelt";
}

record! {
    /// An event that occurs when a generic game event is triggered in a world.
    pub struct GenericGame {
        /// The key or type of the game event.
        pub event_key: Fixed<String>,
        /// The position where the game event occurred.
        pub position: Fixed<Vec3>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for GenericGame {
    const NAME: &'static str = "pumpkin:generic_game";
}

record! {
    /// An event that occurs when a hanging entity is broken by another entity.
    pub struct HangingBreakByEntity {
        /// The hanging entity that was broken.
        pub entity: Fixed<Id>,
        /// The entity that broke the hanging entity.
        pub remover: Fixed<Id>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for HangingBreakByEntity {
    const NAME: &'static str = "pumpkin:hanging_break_by_entity";
}

record! {
    /// An event that occurs when a hanging entity (e.g. painting, item frame) is broken.
    pub struct HangingBreak {
        /// The hanging entity that was broken.
        pub entity: Fixed<Id>,
        /// The entity that caused the break, if any.
        pub remover: Fixed<Option<Id>>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for HangingBreak {
    const NAME: &'static str = "pumpkin:hanging_break";
}

record! {
    /// An event that occurs when a hanging entity is placed.
    pub struct HangingPlace {
        /// The hanging entity being placed.
        pub entity: Fixed<Id>,
        /// The player placing the entity, if placed by a player.
        pub player: Fixed<Option<Id>>,
        /// The position of the block against which the entity is placed.
        pub block_pos: Fixed<Pos>,
        /// The face of the block where the entity is placed.
        pub block_face: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for HangingPlace {
    const NAME: &'static str = "pumpkin:hanging_place";
}

record! {
    /// An event that occurs when a hopper searches for a container inventory.
    pub struct HopperInventorySearch {
        /// The block position of the hopper.
        pub block_pos: Pos,
        /// The target search position.
        pub search_pos: Pos,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for HopperInventorySearch {
    const NAME: &'static str = "pumpkin:hopper_inventory_search";
}

record! {
    /// An event that occurs when a horse jumps.
    pub struct HorseJump {
        /// Horse entity ID.
        pub entity_id: Fixed<i32>,
        /// Jump power.
        pub power: f32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for HorseJump {
    const NAME: &'static str = "pumpkin:horse_jump";
}

record! {
    /// An event that occurs when an inventory block starts an operation.
    pub struct InventoryBlockStart {
        pub block_pos: Pos,
        pub world: Fixed<String>,
    }
}

impl Event for InventoryBlockStart {
    const NAME: &'static str = "pumpkin:inventory_block_start";
}

record! {
    /// Event that is triggered when a player clicks in an inventory.
    pub struct InventoryClick {
        /// The player who performed the interaction.
        pub player: Fixed<Id>,
        /// The window type of the inventory being interacted with.
        pub window_type: Fixed<Option<String>>,
        /// The type of click performed.
        pub click_type: Fixed<String>,
        /// The slot index that was clicked.
        pub slot: i16,
        /// The raw slot number clicked, ready for passing to #getItem(int)
        /// This slot number is unique for the view.
        pub raw_slot: i16,
        /// The item stack that was in the slot being clicked.
        pub clicked_item: Option<Stack>,
        /// The current `ItemStack` on the cursor.
        pub cursor: Option<Stack>,
        /// If the `ClickType` is `NUMBER_KEY`, this field will return the index of the pressed key (0-8).
        pub hotbar_button: i32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for InventoryClick {
    const NAME: &'static str = "pumpkin:inventory_click";
}

record! {
    /// Event that is triggered when a player closes an inventory.
    pub struct InventoryClose {
        /// The player who closed the inventory.
        pub player: Fixed<Id>,
        /// The window type of the inventory that was closed.
        pub window_type: Fixed<Option<String>>,
    }
}

impl Event for InventoryClose {
    const NAME: &'static str = "pumpkin:inventory_close";
}

record! {
    /// An event that occurs when a creative mode player sets an inventory slot.
    pub struct InventoryCreative {
        /// The player taking creative action.
        pub player: Fixed<Id>,
        /// The target slot index.
        pub slot: i16,
        /// The item ID set into the slot.
        pub item_id: String,
        /// The item count set.
        pub item_count: u8,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for InventoryCreative {
    const NAME: &'static str = "pumpkin:inventory_creative";
}

record! {
    /// An event that occurs when a player drags items across inventory slots.
    pub struct InventoryDrag {
        /// The player dragging items.
        pub player: Fixed<Id>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for InventoryDrag {
    const NAME: &'static str = "pumpkin:inventory_drag";
}

record! {
    /// Base event triggered during inventory interaction.
    pub struct InventoryInteract {
        /// The player interacting with the inventory.
        pub player: Fixed<Id>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for InventoryInteract {
    const NAME: &'static str = "pumpkin:inventory_interact";
}

record! {
    /// An event that occurs when an item is moved between inventories.
    pub struct InventoryMoveItem {
        pub world: Fixed<String>,
        /// The source inventory position.
        pub source_pos: Pos,
        /// The destination inventory position.
        pub target_pos: Pos,
        /// The registry key of the item moved.
        pub item_id: String,
        /// The quantity of item moved.
        pub item_amount: u32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for InventoryMoveItem {
    const NAME: &'static str = "pumpkin:inventory_move_item";
}

record! {
    /// An event that occurs when a player opens an inventory.
    pub struct InventoryOpen {
        /// The world in which the inventory is being opened.
        pub world: Fixed<String>,
        /// The player opening the inventory.
        pub player: Fixed<Id>,
        /// The block position of the container being opened, if applicable.
        pub block_pos: Option<Pos>,
        /// The screen/window type being opened, if applicable.
        pub window_type: Fixed<Option<String>>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for InventoryOpen {
    const NAME: &'static str = "pumpkin:inventory_open";
}

record! {
    /// An event that occurs when a container (like a hopper) picks up an item entity.
    pub struct InventoryPickupItem {
        /// The block position of the container.
        pub block_pos: Pos,
        /// The entity ID of the picked up item.
        pub item_entity_id: i32,
        /// The registry key of the item.
        pub item_id: String,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for InventoryPickupItem {
    const NAME: &'static str = "pumpkin:inventory_pickup_item";
}

record! {
    /// An event that occurs when an item entity despawns after aging.
    pub struct ItemDespawn {
        /// The ID of the item entity.
        pub entity_id: Fixed<i32>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for ItemDespawn {
    const NAME: &'static str = "pumpkin:item_despawn";
}

record! {
    /// An event that occurs when two item entities merge.
    pub struct ItemMerge {
        /// The ID of the primary item entity.
        pub entity_id: Fixed<i32>,
        /// The ID of the target item entity being merged into the primary.
        pub target_id: Fixed<i32>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for ItemMerge {
    const NAME: &'static str = "pumpkin:item_merge";
}

record! {
    /// An event that occurs when an item entity spawns in the world.
    pub struct ItemSpawn {
        /// The ID of the item entity.
        pub entity_id: Fixed<i32>,
        /// Position of the item entity.
        pub position: Fixed<Vec3>,
        /// Item registry name.
        pub item_name: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for ItemSpawn {
    const NAME: &'static str = "pumpkin:item_spawn";
}

record! {
    /// A Java packet from a client below `CURRENT_MC_VERSION` before play, in the client's format.
    pub struct JavaConnectionPacketReceived {
        pub connection_id: Fixed<u64>,
        pub version: Fixed<String>,
        pub state: Fixed<String>,
        pub packet_id: i32,
        pub payload: Vec<u8>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for JavaConnectionPacketReceived {
    const NAME: &'static str = "pumpkin:java_connection_packet_received";
}

record! {
    /// A Java packet to a client below `CURRENT_MC_VERSION` before play, in the current format.
    /// The login encryption request and response are in the 26.3 format, which has the RSA fields.
    pub struct JavaConnectionPacketSent {
        pub connection_id: Fixed<u64>,
        pub version: Fixed<String>,
        pub state: Fixed<String>,
        pub packet_id: i32,
        pub payload: Vec<u8>,
        pub extra_packets: Vec<(i32, Vec<u8>)>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for JavaConnectionPacketSent {
    const NAME: &'static str = "pumpkin:java_connection_packet_sent";
}

record! {
    /// An event that occurs when leaves decay naturally.
    pub struct LeavesDecay {
        pub block_pos: Fixed<Pos>,
        pub world: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for LeavesDecay {
    const NAME: &'static str = "pumpkin:leaves_decay";
}

record! {
    /// An event that occurs when a lightning bolt strikes in a world.
    pub struct LightningStrike {
        /// The location of the strike.
        pub position: Fixed<Vec3>,
        /// Whether this strike was spawned by an effect.
        pub is_effect: Fixed<bool>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for LightningStrike {
    const NAME: &'static str = "pumpkin:lightning_strike";
}

record! {
    /// An event that occurs when a lingering potion splashes.
    pub struct LingeringPotionSplash {
        /// Potion entity ID.
        pub entity_id: Fixed<i32>,
        /// Location of the splash.
        pub location: Fixed<Pos>,
        /// Potion item name.
        pub potion_item: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for LingeringPotionSplash {
    const NAME: &'static str = "pumpkin:lingering_potion_splash";
}

record! {
    /// An event that occurs when the loot of a container is generated, before it goes in.
    pub struct LootGenerate {
        /// Loot table identifier. The loot is already made, so changing it does nothing.
        pub loot_table: String,
        /// What goes into the container.
        pub items: Vec<Stack>,
        /// The place of the container.
        pub position: Option<Pos>,
        /// The ID of the entity that opened or broke it. Hoppers have none.
        pub entity_id: Option<i32>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for LootGenerate {
    const NAME: &'static str = "pumpkin:loot_generate";
}

record! {
    /// An event that occurs when a map is initialized.
    pub struct MapInitialize {
        /// The ID of the initialized map.
        pub map_id: i32,
    }
}

impl Event for MapInitialize {
    const NAME: &'static str = "pumpkin:map_initialize";
}

record! {
    /// An event that occurs when farmland moisture level changes.
    pub struct MoistureChange {
        pub block_pos: Fixed<Pos>,
        pub world: Fixed<String>,
        pub new_moisture: i32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for MoistureChange {
    const NAME: &'static str = "pumpkin:moisture_change";
}

record! {
    /// An event that occurs when a note block plays.
    pub struct NotePlay {
        pub block_pos: Pos,
        pub instrument: String,
        pub note: u8,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for NotePlay {
    const NAME: &'static str = "pumpkin:note_play";
}

record! {
    pub struct PacketReceived {
        pub player: Fixed<Id>,
        pub packet_id: i32,
        pub payload: Vec<u8>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PacketReceived {
    const NAME: &'static str = "pumpkin:packet_received";
}

record! {
    pub struct PacketSent {
        pub player: Fixed<Id>,
        pub packet_id: i32,
        pub payload: Vec<u8>,
        /// Sent right after this packet, even when it is cancelled.
        pub extra_packets: Vec<(i32, Vec<u8>)>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PacketSent {
    const NAME: &'static str = "pumpkin:packet_sent";
}

record! {
    /// An event that occurs when a pig is struck by lightning and transforms.
    pub struct PigZap {
        /// Pig entity ID.
        pub entity_id: Fixed<i32>,
        /// Lightning bolt entity ID.
        pub lightning_id: Fixed<i32>,
        /// Resulting pig zombie entity ID.
        pub pig_zombie_id: Fixed<i32>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PigZap {
    const NAME: &'static str = "pumpkin:pig_zap";
}

record! {
    /// An event that occurs when a pig zombie becomes angry.
    pub struct PigZombieAnger {
        /// Pig zombie entity ID.
        pub entity_id: Fixed<i32>,
        /// Target entity ID that caused anger.
        pub target_id: Fixed<Option<i32>>,
        /// New anger level.
        pub new_anger: i32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PigZombieAnger {
    const NAME: &'static str = "pumpkin:pig_zombie_anger";
}

record! {
    /// An event that occurs when a piglin barters.
    pub struct PiglinBarter {
        /// The ID of the piglin entity.
        pub entity_id: Fixed<i32>,
        /// The item given to the piglin.
        pub input_item: Fixed<Stack>,
        /// The outcome item stacks produced by the barter.
        pub outcome: Fixed<Vec<Stack>>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PiglinBarter {
    const NAME: &'static str = "pumpkin:piglin_barter";
}

record! {
    /// An event that occurs when a player completes an advancement.
    pub struct PlayerAdvancementDone {
        /// The player who completed the advancement.
        pub player: Fixed<Id>,
        /// The advancement identifier.
        pub advancement_id: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerAdvancementDone {
    const NAME: &'static str = "pumpkin:player_advancement_done";
}

record! {
    /// An event that occurs when a player performs an animation.
    pub struct PlayerAnimation {
        /// The player performing the animation.
        pub player: Fixed<Id>,
        /// The type of animation.
        pub animation_type: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerAnimation {
    const NAME: &'static str = "pumpkin:player_animation";
}

record! {
    /// An event that occurs when a player manipulates an armor stand.
    pub struct PlayerArmorStandManipulate {
        /// The player manipulating the armor stand.
        pub player: Fixed<Id>,
        /// The ID of the armor stand entity.
        pub armor_stand_id: Fixed<i32>,
        /// The armor stand slot.
        pub slot: Fixed<u8>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerArmorStandManipulate {
    const NAME: &'static str = "pumpkin:player_armor_stand_manipulate";
}

record! {
    /// An event that occurs when a player enters a bed.
    pub struct PlayerBedEnter {
        /// The player entering the bed.
        pub player: Fixed<Id>,
        /// The position of the bed.
        pub bed_pos: Pos,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerBedEnter {
    const NAME: &'static str = "pumpkin:player_bed_enter";
}

record! {
    /// An event that occurs when a player leaves a bed.
    pub struct PlayerBedLeave {
        /// The player leaving the bed.
        pub player: Fixed<Id>,
        /// The position of the bed.
        pub bed_pos: Pos,
    }
}

impl Event for PlayerBedLeave {
    const NAME: &'static str = "pumpkin:player_bed_leave";
}

record! {
    /// An event that occurs when a player empties a bucket.
    pub struct PlayerBucketEmpty {
        pub world: Fixed<String>,
        /// The player emptying the bucket.
        pub player: Fixed<Id>,
        /// The target block position where the bucket is emptied.
        pub block_pos: Pos,
        /// The bucket item used.
        pub bucket: String,
        /// The hand holding the bucket.
        pub hand: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerBucketEmpty {
    const NAME: &'static str = "pumpkin:player_bucket_empty";
}

record! {
    /// An event that occurs when a player captures an entity with a bucket.
    pub struct PlayerBucketEntity {
        /// The player using the bucket.
        pub player: Fixed<Id>,
        /// The ID of the captured entity.
        pub entity_id: Fixed<i32>,
        /// The resulting bucket item name.
        pub bucket_item: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerBucketEntity {
    const NAME: &'static str = "pumpkin:player_bucket_entity";
}

record! {
    /// An event that occurs when a player fills a bucket.
    pub struct PlayerBucketFill {
        pub world: Fixed<String>,
        /// The player filling the bucket.
        pub player: Fixed<Id>,
        /// The target block position being targeted for filling.
        pub block_pos: Pos,
        /// The bucket item used.
        pub bucket: String,
        /// The hand holding the bucket.
        pub hand: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerBucketFill {
    const NAME: &'static str = "pumpkin:player_bucket_fill";
}

record! {
    /// An event that occurs when a player gets teleported to another world.
    pub struct PlayerChangeWorld {
        /// The player who is teleporting to another world.
        pub player: Fixed<Id>,
        /// The previous world the player was in.
        pub previous_world: Fixed<String>,
        /// The new world the player is in.
        pub new_world: Fixed<String>,
        /// The position the player is teleported to.
        pub position: Vec3,
        /// The yaw of the player after teleportation.
        pub yaw: f32,
        /// The pitch of the player after teleportation.
        pub pitch: f32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerChangeWorld {
    const NAME: &'static str = "pumpkin:player_change_world";
}

record! {
    /// An event that occurs when a player changes their main hand.
    pub struct PlayerChangedMainHand {
        /// The player whose main hand changed.
        pub player: Fixed<Id>,
        /// The player's new main hand.
        pub main_hand: Fixed<String>,
    }
}

impl Event for PlayerChangedMainHand {
    const NAME: &'static str = "pumpkin:player_changed_main_hand";
}

record! {
    /// An event that occurs after a player has changed worlds.
    pub struct PlayerChangedWorld {
        /// The player who changed worlds.
        pub player: Fixed<Id>,
        /// The world the player came from.
        pub from_world: Fixed<String>,
        /// The world the player arrived in.
        pub to_world: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerChangedWorld {
    const NAME: &'static str = "pumpkin:player_changed_world";
}

record! {
    /// An event that occurs when a player changes/registers a plugin messaging channel.
    pub struct PlayerChannel {
        /// The player involved.
        pub player: Fixed<Id>,
        /// The plugin message channel name.
        pub channel: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerChannel {
    const NAME: &'static str = "pumpkin:player_channel";
}

record! {
    /// An event that occurs when a player sends a chat message.
    pub struct PlayerChat {
        /// The player who sent the message.
        pub player: Fixed<Id>,
        /// The message being sent.
        pub message: String,
        /// The recipients of the message. If empty, the message is broadcasted to all players.
        pub recipients: Fixed<Vec<Id>>,
        /// The optional 256-byte cryptographic signature of the message.
        pub signature: Option<Vec<u8>>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerChat {
    const NAME: &'static str = "pumpkin:player_chat";
}

record! {
    /// Fired before a player command is executed, allowing a blocking handler
    /// to modify or cancel it.
    pub struct PlayerCommandPreprocess {
        /// The player sending the command.
        pub player: Fixed<Id>,
        /// The raw command string.
        pub command: String,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerCommandPreprocess {
    const NAME: &'static str = "pumpkin:player_command_preprocess";
}

record! {
    /// Fired when the list of available server commands is sent to a player.
    pub struct PlayerCommandSend {
        pub player: Fixed<Id>,
        pub commands: Vec<String>,
    }
}

impl Event for PlayerCommandSend {
    const NAME: &'static str = "pumpkin:player_command_send";
}

record! {
    /// An event that occurs when a player sends a custom payload packet.
    pub struct PlayerCustomPayload {
        /// The player who sent the custom payload.
        pub player: Fixed<Id>,
        /// The payload channel identifier (e.g. `voicechat:request_secret`).
        pub channel: String,
        /// The raw payload data.
        pub data: Vec<u8>,
    }
}

impl Event for PlayerCustomPayload {
    const NAME: &'static str = "pumpkin:player_custom_payload";
}

record! {
    /// An event that occurs when a player dies.
    pub struct PlayerDeath {
        /// The player that died.
        pub player: Fixed<Id>,
        /// The death message to be broadcasted.
        pub death_message: Text,
        /// The amount of experience dropped by the player.
        pub dropped_exp: i32,
        /// Whether the player keeps their inventory upon death.
        pub keep_inventory: bool,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerDeath {
    const NAME: &'static str = "pumpkin:player_death";
}

record! {
    /// An event that occurs when a player drops an item.
    pub struct PlayerDropItem {
        /// The player dropping the item.
        pub player: Fixed<Id>,
        /// The registry name of the dropped item.
        pub item_name: String,
        /// The stack count of dropped items.
        pub count: u8,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerDropItem {
    const NAME: &'static str = "pumpkin:player_drop_item";
}

record! {
    /// An event that occurs when a player edits or signs a book.
    pub struct PlayerEditBook {
        /// The player editing the book.
        pub player: Fixed<Id>,
        /// The inventory slot of the book.
        pub slot: Fixed<u32>,
        /// The book pages.
        pub pages: Vec<String>,
        /// The book title, if signing.
        pub title: Option<String>,
        /// Whether the book is being signed.
        pub signing: Fixed<bool>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerEditBook {
    const NAME: &'static str = "pumpkin:player_edit_book";
}

record! {
    /// An event that occurs when a player's egg hits something.
    pub struct PlayerEggThrow {
        /// The player who threw the egg.
        pub player: Fixed<Id>,
        /// The UUID of the egg entity.
        pub egg_uuid: Id,
        /// Whether the egg should hatch.
        pub hatching: bool,
        /// The number of entities that should hatch.
        pub num_hatches: u8,
        /// The entity type that should hatch.
        pub hatching_type: String,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerEggThrow {
    const NAME: &'static str = "pumpkin:player_egg_throw";
}

record! {
    /// An event that occurs when a player boosts their elytra flight using a firework.
    pub struct PlayerElytraBoost {
        /// The gliding player.
        pub player: Fixed<Id>,
        /// The ID of the firework entity.
        pub firework_id: Fixed<i32>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerElytraBoost {
    const NAME: &'static str = "pumpkin:player_elytra_boost";
}

record! {
    /// An event that occurs when a player gains experience points.
    pub struct PlayerExpChange {
        /// The player gaining experience.
        pub player: Fixed<Id>,
        /// The amount of experience to add.
        pub amount: i32,
    }
}

impl Event for PlayerExpChange {
    const NAME: &'static str = "pumpkin:player_exp_change";
}

record! {
    /// An event that occurs when a player's experience cooldown changes.
    pub struct PlayerExpCooldownChange {
        /// The player involved.
        pub player: Fixed<Id>,
        /// The new cooldown ticks.
        pub new_cooldown: i32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerExpCooldownChange {
    const NAME: &'static str = "pumpkin:player_exp_cooldown_change";
}

record! {
    /// An event that occurs when a player fishes.
    pub struct PlayerFish {
        /// The player who is fishing.
        pub player: Fixed<Id>,
        /// The UUID of the caught entity, if any.
        pub caught_uuid: Option<Id>,
        /// The caught entity type (registry key).
        pub caught_type: String,
        /// The UUID of the fishing hook.
        pub hook_uuid: Id,
        /// The fish event state.
        pub state: Fixed<String>,
        /// The hand used for fishing.
        pub hand: Fixed<String>,
        /// Experience to drop.
        pub exp_to_drop: i32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerFish {
    const NAME: &'static str = "pumpkin:player_fish";
}

record! {
    /// An event that occurs when a player changes gamemode.
    pub struct PlayerGamemodeChange {
        /// The player whose gamemode is changing.
        pub player: Fixed<Id>,
        /// The previous gamemode of the player.
        pub previous_gamemode: u8,
        /// The new gamemode of the player.
        pub new_gamemode: u8,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerGamemodeChange {
    const NAME: &'static str = "pumpkin:player_gamemode_change";
}

record! {
    /// An event that occurs when a player harvests a block (e.g. sweet berry bush, bee hive).
    pub struct PlayerHarvestBlock {
        /// The player harvesting the block.
        pub player: Fixed<Id>,
        /// The position of the harvested block.
        pub block_pos: Fixed<Pos>,
        /// The items harvested.
        pub harvested_items: Fixed<Vec<Stack>>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerHarvestBlock {
    const NAME: &'static str = "pumpkin:player_harvest_block";
}

record! {
    /// An event that occurs when an entity is hidden from a player.
    pub struct PlayerHideEntity {
        /// The player from whom the entity is hidden.
        pub player: Fixed<Id>,
        /// The ID of the hidden entity.
        pub entity_id: Fixed<i32>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerHideEntity {
    const NAME: &'static str = "pumpkin:player_hide_entity";
}

record! {
    /// An event that occurs when player inputs are received.
    pub struct PlayerInput {
        /// The player.
        pub player: Fixed<Id>,
        /// Input descriptor.
        pub input: String,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerInput {
    const NAME: &'static str = "pumpkin:player_input";
}

record! {
    /// An event that occurs when a player interacts at a specific location on an entity.
    pub struct PlayerInteractAtEntity {
        /// The player.
        pub player: Fixed<Id>,
        /// Target entity ID.
        pub entity_id: Fixed<i32>,
        /// Clicked X.
        pub clicked_x: Fixed<f64>,
        /// Clicked Y.
        pub clicked_y: Fixed<f64>,
        /// Clicked Z.
        pub clicked_z: Fixed<f64>,
        /// Hand used (0 = main hand, 1 = off hand).
        pub hand: Fixed<u8>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerInteractAtEntity {
    const NAME: &'static str = "pumpkin:player_interact_at_entity";
}

record! {
    /// Event that is triggered when a player interacts with an entity.
    pub struct PlayerInteractEntity {
        /// The player who performed the interaction.
        pub player: Fixed<Id>,
        /// The entity that was interacted with.
        pub target: Fixed<Id>,
        /// The type of interaction (Interact, Attack, or `InteractAt`).
        pub action: Fixed<String>,
        /// The position on the entity that was clicked (only for `InteractAt`).
        pub target_position: Fixed<Option<Vec3>>,
        /// Whether the player was sneaking during the interaction.
        pub sneaking: bool,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerInteractEntity {
    const NAME: &'static str = "pumpkin:player_interact_entity";
}

record! {
    /// Event that is triggered when a player interacts with a block or air.
    pub struct PlayerInteract {
        /// The player who performed the interaction.
        pub player: Fixed<Id>,
        /// The type of action the player performed.
        pub action: Fixed<String>,
        /// The position of the block that was clicked, if any.
        pub clicked_pos: Option<Pos>,
        /// The block face that was clicked, if any.
        pub clicked_face: Fixed<Option<String>>,
        /// The hand used to perform the interaction.
        pub hand: Fixed<String>,
        /// The block that was interacted with.
        pub block: String,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerInteract {
    const NAME: &'static str = "pumpkin:player_interact";
}

record! {
    /// Event that is triggered when a player interacts with an entity that was not found in the world.
    pub struct PlayerInteractUnknownEntity {
        /// The player who performed the interaction.
        pub player: Fixed<Id>,
        /// The entity ID that was targeted.
        pub entity_id: i32,
        /// The type of interaction (Interact, Attack, or `InteractAt`).
        pub action: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerInteractUnknownEntity {
    const NAME: &'static str = "pumpkin:player_interact_unknown_entity";
}

record! {
    /// An event that occurs when a player breaks an item.
    pub struct PlayerItemBreak {
        /// The player whose item broke.
        pub player: Fixed<Id>,
        /// The registry key of the broken item.
        pub item_name: String,
    }
}

impl Event for PlayerItemBreak {
    const NAME: &'static str = "pumpkin:player_item_break";
}

record! {
    /// An event that occurs when a player consumes an item (food, potion, etc.).
    pub struct PlayerItemConsume {
        /// The player consuming the item.
        pub player: Fixed<Id>,
        /// The registry name of the item being consumed.
        pub item_name: String,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerItemConsume {
    const NAME: &'static str = "pumpkin:player_item_consume";
}

record! {
    /// An event that occurs when an item held or worn by a player takes durability damage.
    pub struct PlayerItemDamage {
        /// The player whose item is taking damage.
        pub player: Fixed<Id>,
        /// The registry name of the item taking damage.
        pub item_name: String,
        /// The amount of durability damage.
        pub damage: i32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerItemDamage {
    const NAME: &'static str = "pumpkin:player_item_damage";
}

record! {
    /// An event that occurs when a player changes their held hotbar slot.
    pub struct PlayerItemHeld {
        /// The player who changed the held slot.
        pub player: Fixed<Id>,
        /// The previous hotbar slot.
        pub previous_slot: u8,
        /// The new hotbar slot.
        pub new_slot: u8,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerItemHeld {
    const NAME: &'static str = "pumpkin:player_item_held";
}

record! {
    /// An event that occurs when a player's item is mended with experience.
    pub struct PlayerItemMend {
        /// The player owning the item.
        pub player: Fixed<Id>,
        /// The name of the item repaired.
        pub item_name: Fixed<String>,
        /// The durability points repaired.
        pub repair_amount: i32,
        /// The experience points consumed.
        pub exp_consumed: i32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerItemMend {
    const NAME: &'static str = "pumpkin:player_item_mend";
}

record! {
    /// An event that occurs when a player is spawned and joined the game.
    pub struct PlayerJoin {
        /// The player who is joining the game.
        pub player: Fixed<Id>,
        /// The message to display when the player joins.
        pub join_message: Text,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerJoin {
    const NAME: &'static str = "pumpkin:player_join";
}

record! {
    /// An event that occurs when a player is kicked from the server.
    pub struct PlayerKick {
        /// The player being kicked.
        pub player: Fixed<Id>,
        /// The reason for the kick.
        pub reason: String,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerKick {
    const NAME: &'static str = "pumpkin:player_kick";
}

record! {
    /// An event that occurs when a player leashes an entity.
    pub struct PlayerLeashEntity {
        /// The player leashing the entity.
        pub player: Fixed<Id>,
        /// The ID of the leashed entity.
        pub entity_id: Fixed<i32>,
        /// The ID of the holder entity or fence.
        pub holder_id: Fixed<i32>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerLeashEntity {
    const NAME: &'static str = "pumpkin:player_leash_entity";
}

record! {
    /// An event that occurs when a player leaves the game.
    pub struct PlayerLeave {
        /// The player who is leaving the game.
        pub player: Fixed<Id>,
        /// The message to display when the player leaves.
        pub leave_message: Text,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerLeave {
    const NAME: &'static str = "pumpkin:player_leave";
}

record! {
    /// An event that occurs when a player's experience level changes.
    pub struct PlayerLevelChange {
        /// The player whose level changed.
        pub player: Fixed<Id>,
        /// The old level.
        pub old_level: i32,
        /// The new level.
        pub new_level: i32,
    }
}

impl Event for PlayerLevelChange {
    const NAME: &'static str = "pumpkin:player_level_change";
}

record! {
    /// An event that occurs when server links are sent to a player.
    pub struct PlayerLinksSend {
        /// The player.
        pub player: Fixed<Id>,
        /// Links sent.
        pub links: Vec<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerLinksSend {
    const NAME: &'static str = "pumpkin:player_links_send";
}

record! {
    /// An event that occurs when a player changes their client language/locale setting.
    pub struct PlayerLocaleChange {
        /// The player involved.
        pub player: Fixed<Id>,
        /// The new locale code (e.g. "`en_us`").
        pub new_locale: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerLocaleChange {
    const NAME: &'static str = "pumpkin:player_locale_change";
}

record! {
    /// An event that occurs before a player joins the game.
    pub struct PlayerLogin {
        /// The player who is joining the game.
        pub player: Fixed<Id>,
        /// The kick message to display if the event is cancelled.
        pub kick_message: Text,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerLogin {
    const NAME: &'static str = "pumpkin:player_login";
}

record! {
    /// An event that occurs when a player moves.
    pub struct PlayerMove {
        /// The player who moved.
        pub player: Fixed<Id>,
        /// The position from which the player moved.
        pub from: Vec3,
        /// The position to which the player moved.
        pub to: Vec3,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerMove {
    const NAME: &'static str = "pumpkin:player_move";
}

record! {
    /// An event that occurs when a player names an entity using a name tag.
    pub struct PlayerNameEntity {
        /// The player naming the entity.
        pub player: Fixed<Id>,
        /// The ID of the named entity.
        pub entity_id: Fixed<i32>,
        /// The custom name applied.
        pub name: Text,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerNameEntity {
    const NAME: &'static str = "pumpkin:player_name_entity";
}

record! {
    /// An event that occurs when a sign editor is opened for a player.
    pub struct PlayerOpenSign {
        /// The player opening the sign.
        pub player: Fixed<Id>,
        /// The sign block position.
        pub block_pos: Fixed<Pos>,
        /// Whether the front side is being edited.
        pub is_front: Fixed<bool>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerOpenSign {
    const NAME: &'static str = "pumpkin:player_open_sign";
}

record! {
    pub struct PlayerPermissionCheck {
        pub player: Fixed<Id>,
        pub permission: String,
        pub result: bool,
    }
}

impl Event for PlayerPermissionCheck {
    const NAME: &'static str = "pumpkin:player_permission_check";
}

record! {
    /// An event that occurs when a player picks up an arrow.
    pub struct PlayerPickupArrow {
        /// The player.
        pub player: Fixed<Id>,
        /// Arrow entity ID.
        pub arrow_id: Fixed<i32>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerPickupArrow {
    const NAME: &'static str = "pumpkin:player_pickup_arrow";
}

record! {
    /// An event that occurs when a player uses a portal.
    pub struct PlayerPortal {
        /// The player using the portal.
        pub player: Fixed<Id>,
        /// The portal position where the player entered.
        pub from_pos: Fixed<Pos>,
        /// The destination position, if known.
        pub to_pos: Option<Pos>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerPortal {
    const NAME: &'static str = "pumpkin:player_portal";
}

record! {
    /// An event that occurs synchronously when a player pre-logins.
    pub struct PlayerPreLogin {
        /// The player username.
        pub player_name: Fixed<String>,
        /// The player unique ID.
        pub player_uuid: Fixed<Id>,
        /// The remote IP address.
        pub ip_address: Fixed<String>,
        /// The kick message if rejected.
        pub kick_message: Text,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerPreLogin {
    const NAME: &'static str = "pumpkin:player_pre_login";
}

record! {
    /// An event that occurs when a player clicks a recipe in the recipe book.
    pub struct PlayerRecipeBookClick {
        /// The player.
        pub player: Fixed<Id>,
        /// Recipe identifier.
        pub recipe_id: String,
        /// Whether Shift was held (craft max).
        pub make_all: bool,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerRecipeBookClick {
    const NAME: &'static str = "pumpkin:player_recipe_book_click";
}

record! {
    /// An event that occurs when a player changes recipe book settings.
    pub struct PlayerRecipeBookSettingsChange {
        /// The player.
        pub player: Fixed<Id>,
        /// Recipe book type (crafting, furnace, etc.).
        pub book_type: String,
        /// Whether book is open.
        pub is_open: bool,
        /// Whether filter is active.
        pub is_filtering: bool,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerRecipeBookSettingsChange {
    const NAME: &'static str = "pumpkin:player_recipe_book_settings_change";
}

record! {
    /// An event that occurs when a player discovers a recipe.
    pub struct PlayerRecipeDiscover {
        /// The player.
        pub player: Fixed<Id>,
        /// Recipe ID.
        pub recipe_id: String,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerRecipeDiscover {
    const NAME: &'static str = "pumpkin:player_recipe_discover";
}

record! {
    /// An event that occurs when a plugin channel is registered for a player.
    pub struct PlayerRegisterChannel {
        /// The player.
        pub player: Fixed<Id>,
        /// Channel name.
        pub channel: String,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerRegisterChannel {
    const NAME: &'static str = "pumpkin:player_register_channel";
}

record! {
    /// An event that occurs when a player responds to a resource pack request.
    pub struct PlayerResourcePackStatus {
        /// The player.
        pub player: Fixed<Id>,
        /// Pack ID.
        pub pack_id: Fixed<String>,
        /// Status description.
        pub status: String,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerResourcePackStatus {
    const NAME: &'static str = "pumpkin:player_resource_pack_status";
}

record! {
    /// An event that occurs when a player respawns.
    pub struct PlayerRespawn {
        /// The player who respawned.
        pub player: Fixed<Id>,
        /// The world the player respawned from (where they died).
        pub previous_world: Fixed<String>,
        /// The world the player respawned into.
        pub respawned_world: Fixed<String>,
        /// The position the player respawned at.
        pub position: Vec3,
        /// The yaw the player respawned with.
        pub yaw: f32,
        /// The pitch the player respawned with.
        pub pitch: f32,
        /// Whether the player kept their data (`true` when respawning while still
        /// alive, e.g. when leaving the End).
        pub alive: bool,
        /// What decided the position.
        pub place: Fixed<String>,
    }
}

impl Event for PlayerRespawn {
    const NAME: &'static str = "pumpkin:player_respawn";
}

record! {
    /// An event that occurs when a player activates the riptide trident enchantment.
    pub struct PlayerRiptide {
        /// The player activating riptide.
        pub player: Fixed<Id>,
        /// The riptide item name.
        pub item_name: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerRiptide {
    const NAME: &'static str = "pumpkin:player_riptide";
}

record! {
    /// An event that occurs when a player shears an entity.
    pub struct PlayerShearEntity {
        /// The shearing player.
        pub player: Fixed<Id>,
        /// The sheared entity ID.
        pub entity_id: Fixed<i32>,
        /// Hand used (0 = main hand, 1 = off hand).
        pub hand: Fixed<u8>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerShearEntity {
    const NAME: &'static str = "pumpkin:player_shear_entity";
}

record! {
    /// An event that occurs when an entity is made visible to a player.
    pub struct PlayerShowEntity {
        /// The observing player.
        pub player: Fixed<Id>,
        /// The entity ID revealed.
        pub entity_id: Fixed<i32>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerShowEntity {
    const NAME: &'static str = "pumpkin:player_show_entity";
}

record! {
    /// An event that occurs when a player's spawn location changes (e.g. bed/respawn anchor).
    pub struct PlayerSpawnChange {
        /// The player whose spawn changed.
        pub player: Fixed<Id>,
        /// The new spawn position, if set.
        pub new_spawn: Option<Pos>,
        /// Whether this spawn point is forced.
        pub forced: Fixed<bool>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerSpawnChange {
    const NAME: &'static str = "pumpkin:player_spawn_change";
}

record! {
    /// An event that occurs when determining player spawn position.
    pub struct PlayerSpawnLocation {
        /// The player.
        pub player: Fixed<Id>,
        /// Spawn position.
        pub spawn_pos: Vec3,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerSpawnLocation {
    const NAME: &'static str = "pumpkin:player_spawn_location";
}

record! {
    /// An event that occurs when a player's statistic is incremented.
    pub struct PlayerStatisticIncrement {
        /// The player whose statistic changed.
        pub player: Fixed<Id>,
        /// The statistic identifier name.
        pub statistic_id: Fixed<String>,
        /// The amount incremented.
        pub amount: i32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerStatisticIncrement {
    const NAME: &'static str = "pumpkin:player_statistic_increment";
}

record! {
    /// An event that occurs when a player swaps items between main hand and offhand.
    pub struct PlayerSwapHandItems {
        /// The player swapping hand items.
        pub player: Fixed<Id>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerSwapHandItems {
    const NAME: &'static str = "pumpkin:player_swap_hand_items";
}

record! {
    /// An event that occurs when a player takes a book from a lectern.
    pub struct PlayerTakeLecternBook {
        /// The player taking the book.
        pub player: Fixed<Id>,
        /// The position of the lectern.
        pub block_pos: Fixed<Pos>,
        /// The book item stack.
        pub book: Fixed<Stack>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerTakeLecternBook {
    const NAME: &'static str = "pumpkin:player_take_lectern_book";
}

record! {
    /// An event that occurs when a player teleports.
    pub struct PlayerTeleport {
        /// The player who teleported.
        pub player: Fixed<Id>,
        /// The position from which the player teleported.
        pub from: Vec3,
        /// The position to which the player teleported.
        pub to: Vec3,
        /// The yaw the player ends up with. `None` keeps the player's own view.
        pub yaw: Option<f32>,
        /// The pitch the player ends up with. `None` keeps the player's own view.
        pub pitch: Option<f32>,
        /// Why the player is teleported.
        pub cause: Fixed<String>,
        /// The world the player leaves. Changing it does nothing.
        pub from_world: Fixed<String>,
        /// The world the player ends up in. Changing it does nothing.
        pub to_world: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerTeleport {
    const NAME: &'static str = "pumpkin:player_teleport";
}

record! {
    /// An event that occurs when a player toggles their flight state.
    pub struct PlayerToggleFlight {
        /// The player who toggled their flight state.
        pub player: Fixed<Id>,
        /// The new flight state of the player.
        pub is_flying: bool,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerToggleFlight {
    const NAME: &'static str = "pumpkin:player_toggle_flight";
}

record! {
    /// An event that occurs when a player toggles their sneak state.
    pub struct PlayerToggleSneak {
        /// The player who toggled their sneak state.
        pub player: Fixed<Id>,
        /// The new sneak state of the player.
        pub is_sneaking: bool,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerToggleSneak {
    const NAME: &'static str = "pumpkin:player_toggle_sneak";
}

record! {
    /// An event that occurs when a player toggles their sprint state.
    pub struct PlayerToggleSprint {
        /// The player who toggled their sprint state.
        pub player: Fixed<Id>,
        /// The new sprint state of the player.
        pub is_sprinting: bool,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerToggleSprint {
    const NAME: &'static str = "pumpkin:player_toggle_sprint";
}

record! {
    /// A transfer request that a blocking handler can cancel or redirect.
    pub struct PlayerTransfer {
        pub player: Fixed<Id>,
        pub host: String,
        pub port: u16,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerTransfer {
    const NAME: &'static str = "pumpkin:player_transfer";
}

record! {
    /// An event that occurs when a player unleashes an entity.
    pub struct PlayerUnleashEntity {
        /// The player unleashing the entity.
        pub player: Fixed<Id>,
        /// The ID of the unleashed entity.
        pub entity_id: Fixed<i32>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerUnleashEntity {
    const NAME: &'static str = "pumpkin:player_unleash_entity";
}

record! {
    /// An event that occurs when a plugin channel is unregistered for a player.
    pub struct PlayerUnregisterChannel {
        /// The player.
        pub player: Fixed<Id>,
        /// Channel name.
        pub channel: String,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerUnregisterChannel {
    const NAME: &'static str = "pumpkin:player_unregister_channel";
}

record! {
    /// An event that occurs when a player's velocity changes.
    pub struct PlayerVelocity {
        /// The player involved.
        pub player: Fixed<Id>,
        /// The new velocity vector.
        pub velocity: Vec3,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PlayerVelocity {
    const NAME: &'static str = "pumpkin:player_velocity";
}

record! {
    /// An event that occurs when a plugin is disabled.
    pub struct PluginDisable {
        /// Name of the plugin being disabled.
        pub plugin_name: String,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PluginDisable {
    const NAME: &'static str = "pumpkin:plugin_disable";
}

record! {
    /// An event that occurs when a plugin is enabled.
    pub struct PluginEnable {
        /// Name of the plugin being enabled.
        pub plugin_name: String,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PluginEnable {
    const NAME: &'static str = "pumpkin:plugin_enable";
}

record! {
    /// An event that occurs when a nether or end portal frame/block is created.
    pub struct PortalCreate {
        /// The block position of the portal creation.
        pub block_pos: Fixed<Pos>,
        /// The type of portal created.
        pub portal_type: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PortalCreate {
    const NAME: &'static str = "pumpkin:portal_create";
}

record! {
    /// An event that occurs when a splash potion impacts and applies effects.
    pub struct PotionSplash {
        /// Potion entity ID.
        pub entity_id: Fixed<i32>,
        /// Splash location.
        pub location: Fixed<Pos>,
        /// Potion item name.
        pub potion_item: Fixed<String>,
        /// Affected entity IDs.
        pub affected_entities: Fixed<Vec<i32>>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PotionSplash {
    const NAME: &'static str = "pumpkin:potion_splash";
}

record! {
    /// An event that occurs when an item is prepared in an anvil.
    pub struct PrepareAnvil {
        /// The player using the anvil.
        pub player: Fixed<Id>,
        /// The name prepared in the anvil input text field.
        pub rename_text: String,
        /// The repair cost in experience levels.
        pub repair_cost: u32,
    }
}

impl Event for PrepareAnvil {
    const NAME: &'static str = "pumpkin:prepare_anvil";
}

record! {
    /// An event that occurs when items are placed into a grindstone.
    pub struct PrepareGrindstone {
        /// The player using the grindstone.
        pub player: Fixed<Id>,
        /// The resulting item ID prepared in the output slot.
        pub result_item: Option<String>,
    }
}

impl Event for PrepareGrindstone {
    const NAME: &'static str = "pumpkin:prepare_grindstone";
}

record! {
    /// Generalized event that occurs when an inventory result slot item is prepared.
    pub struct PrepareInventoryResult {
        /// The player interacting with the inventory.
        pub player: Fixed<Id>,
        /// The result item ID, if any.
        pub result_item: Option<String>,
    }
}

impl Event for PrepareInventoryResult {
    const NAME: &'static str = "pumpkin:prepare_inventory_result";
}

record! {
    /// An event that occurs when a recipe is prepared in a crafting matrix.
    pub struct PrepareItemCraft {
        /// The player crafting the item.
        pub player: Fixed<Id>,
        /// The recipe ID prepared.
        pub recipe_id: String,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PrepareItemCraft {
    const NAME: &'static str = "pumpkin:prepare_item_craft";
}

record! {
    /// An event triggered when an item is prepared for enchanting in an enchanting table.
    pub struct PrepareItemEnchant {
        /// The player preparing the enchantment.
        pub player: Fixed<Id>,
        /// The item being enchanted.
        pub item: Stack,
        /// The required level costs for each of the 3 slots.
        pub level_requirements: Pos,
        /// The enchantment clue ID for each of the 3 slots (-1 if none).
        pub enchantment_id: Pos,
        /// The enchantment clue level for each of the 3 slots (-1 if none).
        pub enchantment_level: Pos,
        /// The bookshelf count surrounding the enchanting table.
        pub bookshelf_count: i32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for PrepareItemEnchant {
    const NAME: &'static str = "pumpkin:prepare_item_enchant";
}

record! {
    /// An event that occurs when items are placed into a smithing table.
    pub struct PrepareSmithing {
        /// The player using the smithing table.
        pub player: Fixed<Id>,
        /// The resulting item ID prepared in the output slot.
        pub result_item: Option<String>,
    }
}

impl Event for PrepareSmithing {
    const NAME: &'static str = "pumpkin:prepare_smithing";
}

record! {
    /// An event that occurs when a projectile hits an entity or block.
    pub struct ProjectileHit {
        /// The ID of the projectile entity.
        pub entity_id: Fixed<i32>,
        /// Hit position.
        pub hit_position: Fixed<Vec3>,
        /// ID of hit entity if applicable.
        pub hit_entity_id: Fixed<Option<i32>>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for ProjectileHit {
    const NAME: &'static str = "pumpkin:projectile_hit";
}

record! {
    /// An event that occurs when a projectile is launched.
    pub struct ProjectileLaunch {
        /// The ID of the projectile entity.
        pub entity_id: Fixed<i32>,
        /// The ID of the shooter entity if applicable.
        pub shooter_id: Fixed<Option<i32>>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for ProjectileLaunch {
    const NAME: &'static str = "pumpkin:projectile_launch";
}

record! {
    /// An event that occurs when a raid finishes.
    pub struct RaidFinish {
        /// Whether victory was achieved by players.
        pub victory: Fixed<bool>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for RaidFinish {
    const NAME: &'static str = "pumpkin:raid_finish";
}

record! {
    /// An event that occurs when a wave of a raid spawns.
    pub struct RaidSpawnWave {
        /// Wave number.
        pub wave: Fixed<u32>,
        /// Spawn position.
        pub pos: Fixed<Pos>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for RaidSpawnWave {
    const NAME: &'static str = "pumpkin:raid_spawn_wave";
}

record! {
    /// An event that occurs when a raid stops.
    pub struct RaidStop {
        /// Reason for raid stopping.
        pub reason: String,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for RaidStop {
    const NAME: &'static str = "pumpkin:raid_stop";
}

record! {
    /// An event that occurs when a raid is triggered.
    pub struct RaidTrigger {
        /// Raid center block position.
        pub pos: Fixed<Pos>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for RaidTrigger {
    const NAME: &'static str = "pumpkin:raid_trigger";
}

record! {
    /// An event that occurs when a sculk catalyst blooms.
    pub struct SculkBloom {
        pub block_pos: Fixed<Pos>,
        pub world: Fixed<String>,
        pub charge: i32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for SculkBloom {
    const NAME: &'static str = "pumpkin:sculk_bloom";
}

record! {
    /// An event that occurs when something tries to broadcast a message to the server.
    pub struct ServerBroadcast {
        /// The message being broadcast.
        pub message: Text,
        /// The name of the sender as a `TextComponent`.
        pub sender: Text,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for ServerBroadcast {
    const NAME: &'static str = "pumpkin:server_broadcast";
}

record! {
    /// An event that occurs when a command is sent to the server console.
    pub struct ServerCommand {
        /// The command being executed.
        pub command: String,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for ServerCommand {
    const NAME: &'static str = "pumpkin:server_command";
}

record! {
    /// An event that occurs when the server responds to a status ping.
    pub struct ServerListPing {
        /// The hostname the client used to ping the server.
        pub hostname: Fixed<String>,
        /// The address the ping came from.
        pub address: Fixed<String>,
        /// The MOTD shown in the server list.
        pub motd: Text,
        /// The maximum player count.
        pub max_players: u32,
        /// The current online player count.
        pub num_players: u32,
        /// The favicon as a data URI (if any).
        pub favicon: Option<String>,
    }
}

impl Event for ServerListPing {
    const NAME: &'static str = "pumpkin:server_list_ping";
}

record! {
    /// An event that fires once the server has finished loading.
    pub struct ServerLoad {
        /// Why the server load event was emitted.
        pub load_type: Fixed<String>,
    }
}

impl Event for ServerLoad {
    const NAME: &'static str = "pumpkin:server_load";
}

record! {
    /// An event that fires at the end of every server tick.
    pub struct ServerTickEnd {
        /// 0-indexed number of the tick that just finished.
        pub tick: i32,
        /// Duration (in nanoseconds) of the tick that just finished.
        pub duration_nanos: i64,
    }
}

impl Event for ServerTickEnd {
    const NAME: &'static str = "pumpkin:server_tick_end";
}

record! {
    /// An event that fires at the start of every server tick.
    pub struct ServerTickStart {
        /// 0-indexed number of the tick about to run.
        pub tick: i32,
    }
}

impl Event for ServerTickStart {
    const NAME: &'static str = "pumpkin:server_tick_start";
}

record! {
    /// An event that occurs when a service is registered.
    pub struct ServiceRegister {
        /// Name of the service.
        pub service_name: String,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for ServiceRegister {
    const NAME: &'static str = "pumpkin:service_register";
}

record! {
    /// An event that occurs when a service is unregistered.
    pub struct ServiceUnregister {
        /// Name of the service.
        pub service_name: String,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for ServiceUnregister {
    const NAME: &'static str = "pumpkin:service_unregister";
}

record! {
    /// An event that occurs when a sheep has its wool dyed.
    pub struct SheepDyeWool {
        /// The ID of the sheep.
        pub entity_id: Fixed<i32>,
        /// The new dye color index.
        pub dye_color: u8,
        /// The player ID who dyed the sheep, if any.
        pub player_id: Fixed<Option<i32>>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for SheepDyeWool {
    const NAME: &'static str = "pumpkin:sheep_dye_wool";
}

record! {
    /// An event that occurs when a sheep regrows its wool.
    pub struct SheepRegrowWool {
        /// The ID of the sheep entity.
        pub entity_id: Fixed<i32>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for SheepRegrowWool {
    const NAME: &'static str = "pumpkin:sheep_regrow_wool";
}

record! {
    /// An event that occurs when a sign's text is changed.
    pub struct SignChange {
        pub world: Fixed<String>,
        pub player: Fixed<Id>,
        pub block_pos: Pos,
        pub lines: Vec<String>,
        pub is_front_text: bool,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for SignChange {
    const NAME: &'static str = "pumpkin:sign_change";
}

record! {
    /// An event that occurs when a slime, magma cube or sulfur cube splits into smaller ones.
    pub struct SlimeSplit {
        /// The ID of the parent entity.
        pub entity_id: Fixed<i32>,
        /// The number of smaller cubes created.
        pub count: i32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for SlimeSplit {
    const NAME: &'static str = "pumpkin:slime_split";
}

record! {
    /// An event that occurs when an item is crafted/upgraded in a smithing table.
    pub struct SmithItem {
        /// The player taking the item from the smithing output.
        pub player: Fixed<Id>,
        /// The recipe ID used for smithing.
        pub recipe_id: String,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for SmithItem {
    const NAME: &'static str = "pumpkin:smith_item";
}

record! {
    /// An event that occurs when the world spawn point changes.
    pub struct SpawnChange {
        /// The world whose spawn point changed.
        pub world: Fixed<String>,
        /// The previous spawn position.
        pub previous_position: Pos,
        /// The previous spawn yaw.
        pub previous_yaw: f32,
        /// The previous spawn pitch.
        pub previous_pitch: f32,
        /// The new spawn position.
        pub new_position: Pos,
        /// The new spawn yaw.
        pub new_yaw: f32,
        /// The new spawn pitch.
        pub new_pitch: f32,
    }
}

impl Event for SpawnChange {
    const NAME: &'static str = "pumpkin:spawn_change";
}

record! {
    /// An event that occurs when a monster spawner spawns an entity.
    pub struct SpawnerSpawn {
        /// Spawned entity ID.
        pub entity_id: Fixed<i32>,
        /// Spawner block position.
        pub spawner_pos: Fixed<Pos>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for SpawnerSpawn {
    const NAME: &'static str = "pumpkin:spawner_spawn";
}

record! {
    /// An event that occurs when a sponge absorbs water.
    pub struct SpongeAbsorb {
        pub world: Fixed<String>,
        pub block_pos: Pos,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for SpongeAbsorb {
    const NAME: &'static str = "pumpkin:sponge_absorb";
}

record! {
    /// An event that occurs when a strider's shivering status changes.
    pub struct StriderTemperatureChange {
        /// The ID of the strider entity.
        pub entity_id: Fixed<i32>,
        /// Whether the strider is now shivering.
        pub is_shivering: bool,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for StriderTemperatureChange {
    const NAME: &'static str = "pumpkin:strider_temperature_change";
}

record! {
    /// An event that occurs when a structure (like a tree or mushroom) grows.
    pub struct StructureGrow {
        /// The origin block position where growth started.
        pub block_pos: Fixed<Pos>,
        /// The type of structure growing.
        pub species: Fixed<String>,
        /// Whether bone meal was used.
        pub bone_meal: Fixed<bool>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for StructureGrow {
    const NAME: &'static str = "pumpkin:structure_grow";
}

record! {
    /// An event that occurs when TNT is primed.
    pub struct TNTPrime {
        pub block_pos: Pos,
        pub prime_reason: String,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for TNTPrime {
    const NAME: &'static str = "pumpkin:tnt_prime";
}

record! {
    /// An event that occurs when tab completions are requested.
    pub struct TabComplete {
        /// Buffer / text being completed.
        pub buffer: String,
        /// Completion suggestions.
        pub completions: Vec<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for TabComplete {
    const NAME: &'static str = "pumpkin:tab_complete";
}

record! {
    /// An event that occurs when thundering state changes in a world.
    pub struct ThunderChange {
        /// The world where thunder state is changing.
        pub world: Fixed<String>,
        /// The new thunder state (true = thundering, false = clear).
        pub to_thunder_state: bool,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for ThunderChange {
    const NAME: &'static str = "pumpkin:thunder_change";
}

record! {
    /// An event that occurs when world time is skipped.
    pub struct TimeSkip {
        /// Ticks skipped.
        pub skip_amount: Fixed<i64>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for TimeSkip {
    const NAME: &'static str = "pumpkin:time_skip";
}

record! {
    /// An event that occurs when a player selects a trade recipe with a merchant.
    pub struct TradeSelect {
        /// The player selecting the trade.
        pub player: Fixed<Id>,
        /// The index of the selected trade slot.
        pub slot_index: u8,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for TradeSelect {
    const NAME: &'static str = "pumpkin:trade_select";
}

record! {
    /// An event that occurs when a trial spawner spawns an entity.
    pub struct TrialSpawnerSpawn {
        /// Spawned entity ID.
        pub entity_id: Fixed<i32>,
        /// Trial spawner block position.
        pub spawner_pos: Fixed<Pos>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for TrialSpawnerSpawn {
    const NAME: &'static str = "pumpkin:trial_spawner_spawn";
}

record! {
    /// An event that occurs when a vault displays an item.
    pub struct VaultDisplayItem {
        pub block_pos: Fixed<Pos>,
        pub world: Fixed<String>,
        pub item: Fixed<Stack>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for VaultDisplayItem {
    const NAME: &'static str = "pumpkin:vault_display_item";
}

record! {
    /// An event that occurs when a vehicle collides with a block.
    pub struct VehicleBlockCollision {
        /// The ID of the vehicle entity.
        pub vehicle_id: Fixed<i32>,
        /// Position of the collided block.
        pub block_pos: Pos,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for VehicleBlockCollision {
    const NAME: &'static str = "pumpkin:vehicle_block_collision";
}

record! {
    /// Base event triggered when a vehicle collides.
    pub struct VehicleCollision {
        /// The ID of the vehicle entity.
        pub vehicle_id: Fixed<i32>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for VehicleCollision {
    const NAME: &'static str = "pumpkin:vehicle_collision";
}

record! {
    /// An event that occurs when a vehicle is created.
    pub struct VehicleCreate {
        /// The ID of the vehicle entity.
        pub vehicle_id: Fixed<i32>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for VehicleCreate {
    const NAME: &'static str = "pumpkin:vehicle_create";
}

record! {
    /// An event that occurs when a vehicle takes damage.
    pub struct VehicleDamage {
        /// The ID of the vehicle entity.
        pub vehicle_id: Fixed<i32>,
        /// The damage amount.
        pub damage: f32,
        /// ID of attacker if applicable.
        pub attacker_id: Option<i32>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for VehicleDamage {
    const NAME: &'static str = "pumpkin:vehicle_damage";
}

record! {
    /// An event that occurs when a vehicle is destroyed.
    pub struct VehicleDestroy {
        /// The ID of the vehicle entity.
        pub vehicle_id: Fixed<i32>,
        /// ID of attacker if applicable.
        pub attacker_id: Option<i32>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for VehicleDestroy {
    const NAME: &'static str = "pumpkin:vehicle_destroy";
}

record! {
    /// An event that occurs when an entity enters a vehicle.
    pub struct VehicleEnter {
        /// The ID of the vehicle entity.
        pub vehicle_id: Fixed<i32>,
        /// The ID of the entering entity.
        pub entered_id: Fixed<i32>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for VehicleEnter {
    const NAME: &'static str = "pumpkin:vehicle_enter";
}

record! {
    /// An event that occurs when a vehicle collides with another entity.
    pub struct VehicleEntityCollision {
        /// The ID of the vehicle entity.
        pub vehicle_id: Fixed<i32>,
        /// The ID of the collided entity.
        pub collided_entity_id: Fixed<i32>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for VehicleEntityCollision {
    const NAME: &'static str = "pumpkin:vehicle_entity_collision";
}

record! {
    /// An event that occurs when an entity exits a vehicle.
    pub struct VehicleExit {
        /// The ID of the vehicle entity.
        pub vehicle_id: Fixed<i32>,
        /// The ID of the exiting entity.
        pub exited_id: Fixed<i32>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for VehicleExit {
    const NAME: &'static str = "pumpkin:vehicle_exit";
}

record! {
    /// An event that occurs when a vehicle moves.
    pub struct VehicleMove {
        /// The ID of the vehicle entity.
        pub vehicle_id: Fixed<i32>,
        /// Starting position.
        pub from: Vec3,
        /// Target position.
        pub to: Vec3,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for VehicleMove {
    const NAME: &'static str = "pumpkin:vehicle_move";
}

record! {
    /// An event that occurs when a vehicle is updated per tick.
    pub struct VehicleUpdate {
        /// The ID of the vehicle entity.
        pub vehicle_id: Fixed<i32>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for VehicleUpdate {
    const NAME: &'static str = "pumpkin:vehicle_update";
}

record! {
    /// An event that occurs when a villager acquires a new trade.
    pub struct VillagerAcquireTrade {
        /// The ID of the villager entity.
        pub entity_id: Fixed<i32>,
        /// The trade recipe index.
        pub recipe_index: i32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for VillagerAcquireTrade {
    const NAME: &'static str = "pumpkin:villager_acquire_trade";
}

record! {
    /// An event that occurs when a villager changes its profession.
    pub struct VillagerCareerChange {
        /// The ID of the villager entity.
        pub entity_id: Fixed<i32>,
        /// The new profession name.
        pub profession: String,
        /// The reason for the change.
        pub reason: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for VillagerCareerChange {
    const NAME: &'static str = "pumpkin:villager_career_change";
}

record! {
    /// An event that occurs when a villager replenishes its trades.
    pub struct VillagerReplenishTrade {
        /// The ID of the villager entity.
        pub entity_id: Fixed<i32>,
        /// The number of times the trade was restocked.
        pub restock_quantity: i32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for VillagerReplenishTrade {
    const NAME: &'static str = "pumpkin:villager_replenish_trade";
}

record! {
    /// An event that occurs when a villager's reputation changes for a player.
    pub struct VillagerReputationChange {
        /// Villager entity ID.
        pub entity_id: Fixed<i32>,
        /// Target player entity ID.
        pub target_id: Fixed<i32>,
        /// Reputation change amount.
        pub reputation_change: i32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for VillagerReputationChange {
    const NAME: &'static str = "pumpkin:villager_reputation_change";
}

record! {
    /// An event that occurs when a warden's anger towards an entity changes.
    pub struct WardenAngerChange {
        /// The ID of the warden entity.
        pub entity_id: Fixed<i32>,
        /// The ID of the target entity.
        pub target_id: Fixed<i32>,
        /// The previous anger level.
        pub old_anger: Fixed<i32>,
        /// The new anger level.
        pub new_anger: i32,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for WardenAngerChange {
    const NAME: &'static str = "pumpkin:warden_anger_change";
}

record! {
    /// An event that occurs when weather (raining) changes in a world.
    pub struct WeatherChange {
        /// The world where weather is changing.
        pub world: Fixed<String>,
        /// The new weather state (true = raining, false = clear).
        pub to_weather_state: bool,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for WeatherChange {
    const NAME: &'static str = "pumpkin:weather_change";
}

record! {
    /// An event that occurs when a world is initialized.
    pub struct WorldInit {
        /// The world being initialized.
        pub world: Fixed<String>,
    }
}

impl Event for WorldInit {
    const NAME: &'static str = "pumpkin:world_init";
}

record! {
    /// An event that occurs when a world is loaded.
    pub struct WorldLoad {
        /// The world that was loaded.
        pub world: Fixed<String>,
    }
}

impl Event for WorldLoad {
    const NAME: &'static str = "pumpkin:world_load";
}

record! {
    /// An event that occurs when a world is saved.
    pub struct WorldSave {
        /// World name.
        pub world_name: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for WorldSave {
    const NAME: &'static str = "pumpkin:world_save";
}

record! {
    /// An event that occurs when a world is unloaded.
    pub struct WorldUnload {
        /// The world being unloaded.
        pub world: Fixed<String>,
        /// Whether it was refused so far. Answer to change this.
        pub cancelled: Fixed<bool>,
    }
}

impl Event for WorldUnload {
    const NAME: &'static str = "pumpkin:world_unload";
}
