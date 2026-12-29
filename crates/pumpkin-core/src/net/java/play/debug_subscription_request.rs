#[allow(clippy::wildcard_imports)]
use super::*;

use pumpkin_protocol::java::server::play::{SDebugSubscriptionRequest, SDebugSubscriptions};

impl JavaClient {
    pub fn handle_debug_subscription_request(
        &self,
        player: &Arc<Player>,
        packet: &SDebugSubscriptions,
    ) {
        let tick_time = SDebugSubscriptionRequest::TICK_TIME;
        let wanted = packet.0.iter().any(|id| id.0 == tick_time);
        let allowed = player.permission_lvl.load() >= PermissionLvl::Two;
        player
            .subscribed_debug_sample
            .store(wanted && allowed, Ordering::Relaxed);
    }
}
