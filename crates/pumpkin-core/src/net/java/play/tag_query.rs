#[allow(clippy::wildcard_imports)]
use super::*;
use pumpkin_nbt::{END_ID, Nbt, compound::NbtCompound};
use pumpkin_protocol::java::{
    client::play::CTagQueryResponse,
    server::play::{SBlockEntityTagQuery, SEntityTagQuery},
};

impl JavaClient {
    pub fn handle_block_entity_tag_query(&self, player: &Player, packet: &SBlockEntityTagQuery) {
        if player.permission_lvl.load() < PermissionLvl::Two {
            return;
        }

        let nbt_bytes = player
            .world()
            .get_block_entity(&packet.location)
            .map_or_else(
                // No data, which is not the same as empty data.
                || bytes::Bytes::from_static(&[END_ID]),
                |block_entity| {
                    let mut compound = NbtCompound::new();
                    block_entity.write_nbt(&mut compound);
                    Nbt::new(String::new(), compound).write_unnamed()
                },
            );
        self.try_send_packet(&CTagQueryResponse::new(packet.transaction_id, &nbt_bytes));
    }

    pub fn handle_entity_tag_query(&self, player: &Player, packet: &SEntityTagQuery) {
        if player.permission_lvl.load() < PermissionLvl::Two {
            return;
        }

        let Some(entity) = player.world().get_entity_by_id(packet.entity_id.0) else {
            return;
        };
        let mut compound = NbtCompound::new();
        entity.write_nbt(&mut compound);
        // Vanilla `saveWithoutId`.
        compound.child_tags.remove("id");
        let nbt_bytes = Nbt::new(String::new(), compound).write_unnamed();
        self.try_send_packet(&CTagQueryResponse::new(packet.transaction_id, &nbt_bytes));
    }
}
