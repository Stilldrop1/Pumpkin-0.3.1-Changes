#[allow(clippy::wildcard_imports)]
use super::*;
use crate::mods::Mods;
use crate::mods::clients::{
    CHANNELS, COMMON_CHANNELS, COMMON_VERSION, COMMON_VERSIONS, DATA_MAPS, JOIN_TIME, JoinStep,
    data_map_messages, knows_common_version,
};
use crate::mods::hooks::Call;
use bytes::Bytes;
use pumpkin_protocol::java::client::config::CPluginMessage;
use pumpkin_protocol::java::server::config::SPluginMessage;
use pumpkin_util::version::JavaMinecraftVersion;

impl PendingConnection {
    pub async fn handle_login_acknowledged(
        &mut self,
        server: &Server,
    ) -> Option<PacketHandlerResult> {
        debug!("Handling login acknowledgement");
        // Only valid once `CLoginSuccess` went out. Without this the claimed
        // profile from `SLoginStart` reaches the config phase, and from there the
        // play phase, without ever being authenticated.
        if !self.login_success_sent {
            self.kick(TextComponent::text("Unexpected login acknowledgement"))
                .await;
            return Some(PacketHandlerResult::Stop);
        }
        if let Some(compression) = self.requested_compression.take() {
            self.set_compression(&compression);
        }
        self.connection_state.store(ConnectionState::Config);
        self.send_packet_now(&server.get_branding()).await;

        if server.advanced_config.server_links.enabled {
            let mut links: Vec<Link> = Vec::new();

            let bug_report = &server.advanced_config.server_links.bug_report;
            if !bug_report.is_empty() {
                links.push(Link::new(Label::BuiltIn(LinkType::BugReport), bug_report));
            }

            let support = &server.advanced_config.server_links.support;
            if !support.is_empty() {
                links.push(Link::new(Label::BuiltIn(LinkType::Support), support));
            }

            let status = &server.advanced_config.server_links.status;
            if !status.is_empty() {
                links.push(Link::new(Label::BuiltIn(LinkType::Status), status));
            }

            let feedback = &server.advanced_config.server_links.feedback;
            if !feedback.is_empty() {
                links.push(Link::new(Label::BuiltIn(LinkType::Feedback), feedback));
            }

            let community = &server.advanced_config.server_links.community;
            if !community.is_empty() {
                links.push(Link::new(Label::BuiltIn(LinkType::Community), community));
            }

            let website = &server.advanced_config.server_links.website;
            if !website.is_empty() {
                links.push(Link::new(Label::BuiltIn(LinkType::Website), website));
            }

            let forums = &server.advanced_config.server_links.forums;
            if !forums.is_empty() {
                links.push(Link::new(Label::BuiltIn(LinkType::Forums), forums));
            }

            let news = &server.advanced_config.server_links.news;
            if !news.is_empty() {
                links.push(Link::new(Label::BuiltIn(LinkType::News), news));
            }

            let announcements = &server.advanced_config.server_links.announcements;
            if !announcements.is_empty() {
                links.push(Link::new(
                    Label::BuiltIn(LinkType::Announcements),
                    announcements,
                ));
            }

            for (key, value) in &server.advanced_config.server_links.custom {
                links.push(Link::new(
                    Label::TextComponent(TextComponent::text(key.clone()).into()),
                    value,
                ));
            }

            self.send_packet_now(&CConfigServerLinks::new(&links)).await;
        }

        let resource_config = &server.advanced_config.resource_pack.java;
        if resource_config.enabled {
            let uuid = Uuid::new_v3(&uuid::Uuid::NAMESPACE_DNS, resource_config.url.as_bytes());
            let resource_pack = CConfigAddResourcePack::new(
                &uuid,
                &resource_config.url,
                &resource_config.sha1,
                resource_config.force,
                if resource_config.prompt_message.is_empty() {
                    None
                } else {
                    Some(TextComponent::text(resource_config.prompt_message.clone()))
                },
            );

            self.send_packet_now(&resource_pack).await;
        } else {
            self.start_known_packs(server).await;
        }
        debug!("login acknowledged");
        None
    }

    /// Starts the known packs exchange. Clients before 1.20.5 have no known packs, so
    /// the registries follow right away.
    pub async fn start_known_packs(&mut self, server: &Server) {
        if std::mem::replace(&mut self.known_packs_started, true) {
            return;
        }
        if let Some(mods) = &server.mods
            && mods.client_needs().any()
        {
            let question = mods.client_needs().question();
            let channel = crate::mods::clients::CHANNEL;
            self.send_packet_now(&CPluginMessage::new(channel, &question))
                .await;
        }
        self.offer_channels(server).await;
        if self.version.load() >= JavaMinecraftVersion::V_1_20_5 {
            self.send_known_packs(server).await;
        } else {
            let features = server.get_enabled_features();
            let features: Vec<_> = features.iter().map(String::as_str).collect();
            self.send_packet_now(&CFeatureFlags::new(&features)).await;
            self.handle_known_packs(server).await;
        }
    }

    /// Names the channels of mods in the ways that clients with other loaders and proxies know.
    /// Other clients ignore this.
    async fn offer_channels(&mut self, server: &Server) {
        let needs = server.mods.as_ref().map(|mods| mods.client_needs());
        if let Some(needs) = needs.filter(|needs| !needs.channels.is_empty()) {
            self.send_packet_now(&CPluginMessage::new(CHANNELS, &needs.channel_names()))
                .await;
            self.send_packet_now(&CPluginMessage::new(COMMON_VERSION, COMMON_VERSIONS))
                .await;
        }
    }

    /// Goes on when the client has a version of the common messages that the server knows.
    pub async fn answer_common_version(&mut self, server: &Server, message: &SPluginMessage<'_>) {
        if message.channel != COMMON_VERSION || !knows_common_version(message.data) {
            return;
        }
        if let Some(mods) = &server.mods {
            let message = mods.client_needs().common_channels();
            self.send_packet_now(&CPluginMessage::new(COMMON_CHANNELS, &message))
                .await;
        }
    }

    /// Disconnects the client if it does not have the mods that it needs.
    pub async fn check_mods(&mut self, server: &Server, answer: Option<&[u8]>) -> bool {
        let needs = server.mods.as_ref().map(|mods| mods.client_needs());
        if let Some(Err(reason)) = needs.map(|needs| needs.check(answer)) {
            self.kick(reason).await;
            return false;
        }
        if !std::mem::replace(&mut self.mods_checked, true) && answer.is_some() {
            return self.start_mods(server).await;
        }
        true
    }

    /// Sends what the mods of the client need, and starts what they do before the player joins.
    async fn start_mods(&mut self, server: &Server) -> bool {
        let Some(mods) = server.mods.clone() else {
            return true;
        };
        let needs = mods.client_needs();
        for (channel, message) in &needs.messages {
            self.send_packet_now(&CPluginMessage::new(channel, message))
                .await;
        }
        for message in data_map_messages(&pumpkin_data::data_maps::all(), false) {
            self.send_packet_now(&CPluginMessage::new(DATA_MAPS, &message))
                .await;
        }
        self.mod_deadline = Some(tokio::time::Instant::now() + JOIN_TIME);
        let joining = needs.channels.iter().filter(|(_, joining)| **joining);
        for (channel, _) in joining {
            let step = self.ask_mod_to_join(&mods, channel, None).await;
            if matches!(step, JoinStep::More(_)) {
                self.mod_tasks.push(channel.clone());
            }
            if !self.do_join_step(channel, step).await {
                return false;
            }
        }
        true
    }

    /// Gives the answer of the client to the mod that waits for it.
    pub async fn go_on_with_mod(&mut self, server: &Server, message: &SPluginMessage<'_>) -> bool {
        let Some(mods) = server.mods.clone() else {
            return true;
        };
        let data = Bytes::copy_from_slice(message.data);
        let step = self
            .ask_mod_to_join(&mods, message.channel, Some(data))
            .await;
        if step == JoinStep::Done {
            self.mod_tasks.retain(|name| name != message.channel);
        }
        let goes_on = self.do_join_step(message.channel, step).await;
        if goes_on {
            self.finish_config().await;
        }
        goes_on
    }

    async fn ask_mod_to_join(
        &self,
        mods: &Arc<dyn Mods>,
        channel: &str,
        answer: Option<Bytes>,
    ) -> JoinStep {
        let id = self.gameprofile.as_ref().map(|profile| profile.id);
        let call = Call::new("join")
            .with(&id.unwrap_or_default())
            .with(&answer);
        let (mods, channel) = (mods.clone(), channel.to_owned());
        // The code of a mod can take a while.
        let reply = tokio::task::spawn_blocking(move || mods.run_hook(&channel, call.data()));
        JoinStep::read(reply.await.unwrap_or_default())
    }

    async fn do_join_step(&mut self, channel: &str, step: JoinStep) -> bool {
        match step {
            JoinStep::Done => true,
            JoinStep::More(message) => {
                self.send_packet_now(&CPluginMessage::new(channel, &message))
                    .await;
                true
            }
            JoinStep::Refused(reason) => {
                self.kick(TextComponent::text(reason)).await;
                false
            }
        }
    }

    pub async fn send_known_packs(&mut self, server: &Server) {
        let features = server.get_enabled_features();
        let features: Vec<_> = features.iter().map(String::as_str).collect();
        self.send_packet_now(&CFeatureFlags::new(&features)).await;
        let version_str = CURRENT_MC_VERSION.to_string();
        let loaded_packs = server.datapack_manager.get_loaded_packs();
        let known_packs = server.get_known_packs(&version_str, &loaded_packs);
        self.awaiting_known_packs = true;
        self.send_packet_now(&CKnownPacks::new(&known_packs)).await;
    }
}
