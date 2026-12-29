//! Asks mods how fast a player mines, once for each block and tool and not in every tick.
use super::Player;
use crate::mods::Answer;
use crate::mods::fields::Value;
use crate::mods::hooks::Call;
use crate::mods::questions::{self, MINING_SPEED};
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::{Block, BlockId};
use pumpkin_protocol::java::client::play::CCustomPayload;
use std::sync::PoisonError;
use std::sync::atomic::Ordering;

/// Tells the client of the player how much faster it mines a block: the number of the block and
/// what to multiply the usual speed with.
const CHANNEL: &str = "pumpkin:mining_speed";

pub(super) struct MiningAnswer {
    /// When the player started. The next time, mods are asked again.
    start: i32,
    block: BlockId,
    tool: ItemStack,
    factor: f32,
}

impl Player {
    /// What becomes of the usual speed. Effects and water still count while the answer is kept.
    pub(super) fn ask_mining_speed(
        &self,
        block: &'static Block,
        tool: &ItemStack,
        usual: f32,
    ) -> f32 {
        let world = self.world();
        if !questions::has_listeners(&world, MINING_SPEED) {
            return usual;
        }
        let start = self.start_mining_time.load(Ordering::Relaxed);
        let kept = {
            let known = self.mining_answer.lock();
            let known = known.unwrap_or_else(PoisonError::into_inner);
            let known = known.as_ref().filter(|known| {
                known.start == start && known.block == block.id && known.tool.are_equal(tool)
            });
            known.map(|known| known.factor)
        };
        if let Some(factor) = kept {
            return usual * factor;
        }
        let data = |data: Call| data.with(self).with(&block);
        let speed = match questions::ask(&world, MINING_SPEED, data, usual) {
            (Answer::No, _) => 0.0,
            (_, speed) => speed,
        };
        let factor = if usual > 0.0 { speed / usual } else { 0.0 };
        let answer = MiningAnswer {
            start,
            block: block.id,
            tool: tool.clone(),
            factor,
        };
        *self
            .mining_answer
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(answer);
        self.tell_mining_speed(block, factor);
        speed
    }

    fn tell_mining_speed(&self, block: &Block, factor: f32) {
        let world = self.world();
        let server = world.server.upgrade();
        let mods = server.as_ref().and_then(|server| server.mods.as_ref());
        if mods.is_some_and(|mods| mods.client_needs().any()) {
            let mut message = Vec::new();
            Value::write(&(block.id.as_u16(), factor), &mut message);
            self.try_send_client_packet(&CCustomPayload::new(CHANNEL, &message));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::entity::ai::test_support::{java_sound_recipient, server_with_mods};
    use crate::mods::tests::NO_NEEDS;
    use crate::mods::{Answer, ModPack, Mods, clients::ClientNeeds, commands::ModCommand};
    use crate::server::Server;
    use pumpkin_data::Block;
    use pumpkin_data::dimension::Dimension;
    use pumpkin_data::item::Item;
    use pumpkin_data::item_stack::ItemStack;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, Weak};

    /// Says 6 each time and counts.
    #[derive(Default)]
    struct Fast(AtomicU32);

    impl Mods for Fast {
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
            event == super::MINING_SPEED
        }
        fn notify(&self, _event: &str, _data: &[u8]) {}
        fn ask(
            &self,
            _event: &str,
            mut data: Vec<u8>,
            _valid: &dyn Fn(&[u8]) -> bool,
        ) -> (Answer, Vec<u8>) {
            self.0.fetch_add(1, Ordering::Relaxed);
            data.truncate(data.len() - 4);
            data.extend(6.0f32.to_be_bytes());
            (Answer::Usual, data)
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mods_are_asked_once_for_each_tool() -> Result<(), Box<dyn std::error::Error>> {
        let mods = Arc::new(Fast::default());
        let folder = tempfile::tempdir()?;
        let server = server_with_mods(&folder, mods.clone()).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "miner")?;
        let asked = |times| {
            for _ in 0..3 {
                let speed = player.get_mining_speed(&Block::STONE);
                assert!((speed - 6.0).abs() < 0.001);
            }
            assert_eq!(mods.0.load(Ordering::Relaxed), times);
        };
        asked(1);
        let slot = usize::from(player.inventory.get_selected_slot());
        player
            .inventory
            .set_slot(slot, ItemStack::new(1, &Item::STONE_PICKAXE));
        asked(2);
        player.start_mining_time.store(40, Ordering::Relaxed);
        asked(3);
        server.shutdown().await;
        Ok(())
    }
}
