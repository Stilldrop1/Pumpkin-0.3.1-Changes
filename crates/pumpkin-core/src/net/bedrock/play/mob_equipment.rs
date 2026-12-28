#[allow(clippy::wildcard_imports)]
use super::*;

impl BedrockClient {
    pub fn select_hotbar_slot(
        &self,
        server: &Arc<Server>,
        player: &Arc<Player>,
        slot: u8,
        container_id: u8,
    ) {
        player.update_last_action_time();
        if slot >= 9 {
            return;
        }
        let previous_slot = player.inventory.get_selected_slot();
        if !player.change_selected_slot(server, slot) {
            self.try_enqueue_client_packet(&CPlayerHotbar {
                selected_slot: VarUInt(u32::from(previous_slot)),
                container_id,
                should_select_slot: true,
            });
            return;
        }

        player.update_bedrock_shield_sneaking();
    }

    pub fn handle_mob_equipment(
        &self,
        server: &Arc<Server>,
        player: &Arc<Player>,
        packet: &SMobEquipment,
    ) {
        self.select_hotbar_slot(server, player, packet.selected_slot, packet.container_id);
    }
}
