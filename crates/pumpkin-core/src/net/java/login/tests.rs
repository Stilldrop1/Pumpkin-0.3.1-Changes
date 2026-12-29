use std::{net::Ipv4Addr, time::Duration};

use bytes::Bytes;
use pumpkin_config::{AdvancedConfiguration, BasicConfiguration, TelemetryConfig};
use pumpkin_protocol::{
    ClientPacket, RawPacket, ServerPacket,
    java::{
        client::login::CSetCompression, packet_decoder::TCPNetworkDecoder,
        server::config::SPluginMessage,
    },
    packet::MultiVersionJavaPacket,
};
use pumpkin_util::version::JavaMinecraftVersion;
use rsa::{Pkcs1v15Encrypt, RsaPublicKey, pkcs8::DecodePublicKey};
use tokio::io::DuplexStream;

use super::*;
use crate::{
    data::VanillaData,
    net::PacketRateLimiter,
    plugin::{
        BoxFuture, EventPriority, EventRwHandler,
        api::events::player::player_pre_login::PlayerPreLoginEvent,
    },
    test_support::TestServer,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const SECRET: [u8; 16] = [7; 16];

/// An offline server that still encrypts, so no session server is involved.
async fn encrypting_server(
    folder: &tempfile::TempDir,
) -> Result<Arc<Server>, Box<dyn std::error::Error>> {
    offline_server(folder, true).await
}

async fn offline_server(
    folder: &tempfile::TempDir,
    encryption: bool,
) -> Result<Arc<Server>, Box<dyn std::error::Error>> {
    let basic = BasicConfiguration {
        default_level_name: folder.path().to_string_lossy().into_owned(),
        allow_nether: false,
        allow_end: false,
        ..Default::default()
    };
    let mut advanced = AdvancedConfiguration::default();
    advanced.networking.java.online_mode = false;
    advanced.networking.java.encryption = encryption;
    advanced.networking.java.compression.enabled = encryption;
    advanced.networking.bedrock.online_mode = false;
    Ok(Server::new(
        basic,
        advanced,
        TelemetryConfig::default(),
        VanillaData::default(),
        Vec::new(),
    )
    .await?)
}

/// A connection of a `version` client in the login state, and what its client receives.
fn login_connection(
    server: &Arc<Server>,
    version: JavaMinecraftVersion,
) -> (PendingConnection, TCPNetworkDecoder<DuplexStream>) {
    let (transport, peer) = tokio::io::duplex(1 << 23);
    let (read, write) = tokio::io::split(transport);
    let connection = PendingConnection::from_transport(
        Box::new(read),
        Box::new(write),
        (Ipv4Addr::LOCALHOST, 0).into(),
        0,
        PacketRateLimiter::new(false, 0.0, 0.0),
        Arc::downgrade(server),
    );
    connection.version.store(version);
    connection.connection_state.store(ConnectionState::Login);
    (connection, TCPNetworkDecoder::new(peer))
}

async fn receive(
    client: &mut TCPNetworkDecoder<DuplexStream>,
) -> Result<RawPacket, Box<dyn std::error::Error>> {
    Ok(tokio::time::timeout(Duration::from_secs(10), client.get_raw_packet()).await??)
}

/// `packet` as it reaches core, in `layout`.
fn serverbound<P: ClientPacket + MultiVersionJavaPacket>(
    packet: &P,
    layout: JavaMinecraftVersion,
) -> Result<RawPacket, Box<dyn std::error::Error>> {
    let mut payload = Vec::new();
    packet.write_packet_data(&mut payload, &layout)?;
    Ok(RawPacket {
        id: P::to_id(layout),
        payload: Bytes::from(payload),
    })
}

/// Clients before 26.4 log in with RSA and a verify token, in the 26.3 layout.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clients_before_26_4_log_in_with_rsa() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = encrypting_server(&folder).await?;
    let (mut connection, mut client) = login_connection(&server, JavaMinecraftVersion::V_26_3);

    let start = SLoginStart {
        name: "Steve".into(),
        uuid: Uuid::from_u128(1),
    };
    let start = serverbound(&start, CURRENT_MC_VERSION)?;
    assert!(connection.handle_packet(&server, &start).await?.is_none());

    let packet = receive(&mut client).await?;
    assert_eq!(packet.id, CEncryptionRequest::to_id(CURRENT_MC_VERSION));
    let mut payload = &packet.payload[..];
    let request = CEncryptionRequest::read(&mut payload, &JavaMinecraftVersion::V_26_3)?;
    assert!(payload.is_empty());
    assert_eq!(request.verify_token.len(), 4);

    let key = RsaPublicKey::from_public_key_der(request.public_key)?;
    let encrypt = |data: &[u8]| key.encrypt(&mut rand::rng(), Pkcs1v15Encrypt, data);
    let response = SEncryptionResponse::Rsa {
        shared_secret: encrypt(&SECRET)?.into_boxed_slice(),
        verify_token: encrypt(request.verify_token)?.into_boxed_slice(),
    };
    let response = serverbound(&response, JavaMinecraftVersion::V_26_3)?;
    assert!(
        connection
            .handle_packet(&server, &response)
            .await?
            .is_none()
    );
    assert!(!connection.is_closed());
    assert!(connection.login_success_sent);

    // What follows is encrypted with the shared secret.
    client.set_encryption(&SECRET, &SECRET)?;
    assert_eq!(
        receive(&mut client).await?.id,
        CSetCompression::to_id(CURRENT_MC_VERSION)
    );

    for world in server.worlds.load().iter() {
        world.level.shutdown().await;
    }
    Ok(())
}

/// The client must not learn from the rejection how its data decrypted.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rsa_rejections_look_the_same() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = encrypting_server(&folder).await?;

    let mut rejections = Vec::new();
    for case in ["token size", "token value", "secret size", "secret length"] {
        let (mut connection, mut client) = login_connection(&server, JavaMinecraftVersion::V_26_3);
        let start = SLoginStart {
            name: "Steve".into(),
            uuid: Uuid::from_u128(1),
        };
        let start = serverbound(&start, CURRENT_MC_VERSION)?;
        assert!(connection.handle_packet(&server, &start).await?.is_none());
        let packet = receive(&mut client).await?;
        let request =
            CEncryptionRequest::read(&mut &packet.payload[..], &JavaMinecraftVersion::V_26_3)?;

        let key = RsaPublicKey::from_public_key_der(request.public_key)?;
        let encrypt = |data: &[u8]| key.encrypt(&mut rand::rng(), Pkcs1v15Encrypt, data);
        // Not as long as the key; the RSA crate hides invalid padding itself.
        let invalid = vec![0];
        let token = encrypt(request.verify_token)?;
        let (shared_secret, verify_token) = match case {
            "token size" => (encrypt(&SECRET)?, invalid),
            "token value" => (encrypt(&SECRET)?, encrypt(b"wrong")?),
            "secret size" => (invalid, token),
            _ => (encrypt(&SECRET[1..])?, token),
        };
        let response = SEncryptionResponse::Rsa {
            shared_secret: shared_secret.into_boxed_slice(),
            verify_token: verify_token.into_boxed_slice(),
        };
        let response = serverbound(&response, JavaMinecraftVersion::V_26_3)?;
        assert!(matches!(
            connection.handle_packet(&server, &response).await?,
            Some(PacketHandlerResult::Stop)
        ));
        let rejection = receive(&mut client).await?;
        rejections.push((case, rejection.id, rejection.payload));
    }
    for (case, id, payload) in &rejections {
        assert_eq!(
            (id, payload),
            (&rejections[0].1, &rejections[0].2),
            "{case}"
        );
    }

    for world in server.worlds.load().iter() {
        world.level.shutdown().await;
    }
    Ok(())
}

/// Current clients keep the key exchange and its layout.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn current_clients_get_the_key_exchange() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = encrypting_server(&folder).await?;
    let (mut connection, mut client) = login_connection(&server, CURRENT_MC_VERSION);

    let start = SLoginStart {
        name: "Steve".into(),
        uuid: Uuid::from_u128(1),
    };
    let start = serverbound(&start, CURRENT_MC_VERSION)?;
    assert!(connection.handle_packet(&server, &start).await?.is_none());

    let packet = receive(&mut client).await?;
    let mut payload = &packet.payload[..];
    let request = CEncryptionRequest::read(&mut payload, &CURRENT_MC_VERSION)?;
    assert!(payload.is_empty());
    assert!(request.verify_token.is_empty());
    assert!(connection.session_key_exchange.is_some());

    for world in server.worlds.load().iter() {
        world.level.shutdown().await;
    }
    Ok(())
}

/// A server that needs mods, and nothing else.
pub struct NeedsMods(pub crate::mods::clients::ClientNeeds);

impl crate::mods::Mods for NeedsMods {
    fn data_packs(&self) -> Vec<crate::mods::ModPack> {
        Vec::new()
    }
    fn client_needs(&self) -> &crate::mods::clients::ClientNeeds {
        &self.0
    }
    fn connect(&self, _server: std::sync::Weak<Server>) {}
    fn tick(&self, _time: i64) {}
    fn commands(&self) -> Vec<crate::mods::commands::ModCommand> {
        Vec::new()
    }
    fn run_command(&self, _name: &str, _data: &[u8]) -> Option<Vec<u8>> {
        None
    }
    /// Asks for a key, and only takes the right one.
    fn run_hook(&self, _name: &str, data: &[u8]) -> Option<Vec<u8>> {
        Some(if data.ends_with(b"key") {
            Vec::new()
        } else if data.ends_with(b"lie") {
            b"\x01wrong key".to_vec()
        } else {
            vec![0, 5]
        })
    }
    fn listens(&self, _event: &str) -> bool {
        false
    }
    fn notify(&self, _event: &str, _data: &[u8]) {}
    fn ask(
        &self,
        _event: &str,
        data: Vec<u8>,
        _valid: &dyn Fn(&[u8]) -> bool,
    ) -> (crate::mods::Answer, Vec<u8>) {
        (crate::mods::Answer::Usual, data)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clients_with_mods_know_the_features_of_mods() -> TestResult {
    use crate::entity::ai::test_support::server_with_mods;
    use crate::mods::clients::{ClientNeeds, tests::needs};

    for (needs, expected) in [
        (needs(), &["minecraft:vanilla", "test:deep"][..]),
        (ClientNeeds::default(), &["minecraft:vanilla"]),
    ] {
        let folder = tempfile::tempdir()?;
        let server = server_with_mods(&folder, Arc::new(NeedsMods(needs))).await?;
        server.level_info.rcu(|level| {
            let mut level = (**level).clone();
            level.enabled_features = vec!["minecraft:vanilla".into(), "test:deep".into()];
            level
        });
        assert_eq!(server.get_enabled_features(), expected);
        server.shutdown().await;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_player_needs_the_mods_and_their_consent() -> TestResult {
    use crate::mods::clients::{CHANNEL, tests::needs};
    use pumpkin_protocol::java::client::config::{
        CConfigDisconnect, CFinishConfig, CPluginMessage,
    };
    use pumpkin_protocol::java::server::config::SKnownPacks;

    let folder = tempfile::tempdir()?;
    let needs = needs();
    let answer = needs.question();
    let mods = Arc::new(NeedsMods(needs));
    let server = crate::entity::ai::test_support::server_with_mods(&folder, mods).await?;
    let packs = RawPacket {
        id: SKnownPacks::to_id(CURRENT_MC_VERSION),
        payload: Bytes::from_static(&[0]),
    };

    for (has_mods, key) in [(false, ""), (true, "key"), (true, "lie")] {
        let (mut connection, mut client) = login_connection(&server, CURRENT_MC_VERSION);
        connection.connection_state.store(ConnectionState::Config);
        connection.start_known_packs(&server).await;
        let question = receive(&mut client).await?;
        assert_eq!(question.id, CPluginMessage::to_id(CURRENT_MC_VERSION));
        if has_mods {
            let message = |channel, data| {
                let mut packet =
                    serverbound(&CPluginMessage::new(channel, data), CURRENT_MC_VERSION)?;
                packet.id = SPluginMessage::to_id(CURRENT_MC_VERSION);
                Ok::<_, Box<dyn std::error::Error>>(packet)
            };
            let answer = message(CHANNEL, &answer)?;
            assert!(connection.handle_packet(&server, &answer).await?.is_none());
            assert_eq!(connection.mod_tasks, ["lamps:key"]);
            // The player waits until the mod is done.
            assert!(connection.handle_packet(&server, &packs).await?.is_none());
            assert!(connection.registries_sent && !connection.finish_config_sent);
            let key_message = message("lamps:key", key.as_bytes())?;
            let stopped = connection.handle_packet(&server, &key_message).await?;
            assert_eq!(stopped.is_none(), key == "key");
            assert_eq!(connection.finish_config_sent, key == "key");
            if key == "key" {
                // The settings are there before the player may enter the world.
                let mut settings = 0;
                loop {
                    let packet = receive(&mut client).await?;
                    if packet.id == CFinishConfig::to_id(CURRENT_MC_VERSION) {
                        break;
                    }
                    let message = packet.id == CPluginMessage::to_id(CURRENT_MC_VERSION);
                    let channel = b"\x14pumpkin:mod_settings";
                    if message && packet.payload.starts_with(channel) {
                        assert_eq!(packet.payload[channel.len()..], [1]);
                        settings += 1;
                    }
                }
                assert_eq!(settings, 1);
            }
            continue;
        }
        let stopped = connection.handle_packet(&server, &packs).await?;
        assert!(matches!(stopped, Some(PacketHandlerResult::Stop)));
        let refusal = loop {
            let packet = receive(&mut client).await?;
            if packet.id == CConfigDisconnect::to_id(CURRENT_MC_VERSION) {
                break packet;
            }
        };
        let refusal = String::from_utf8_lossy(&refusal.payload).into_owned();
        assert!(refusal.contains("lamps 1.2.0") && refusal.contains("gears 1.2.0"));
    }
    server.shutdown().await;
    Ok(())
}

struct Doorman;

impl EventRwHandler<PlayerPreLoginEvent> for Doorman {
    fn handle<'a>(
        &'a self,
        _: &'a Arc<Server>,
        event: &'a mut PlayerPreLoginEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            event.cancelled = event.player_name == "Banned";
            event.kick_message = TextComponent::text("Not today");
        })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugin_can_refuse_a_login() -> TestResult {
    let server = TestServer::new();
    server
        .plugin_manager
        .register_blocking(Arc::new(Doorman), EventPriority::Normal, None);
    for (name, allowed) in [("Banned", false), ("Friend", true)] {
        let (mut connection, mut client) = login_connection(&server, CURRENT_MC_VERSION);
        let profile = GameProfile {
            id: Uuid::from_u128(1),
            name: name.into(),
            properties: arc_swap::ArcSwap::default(),
            profile_actions: None,
        };
        let result = connection.finish_login(&server, &profile).await;
        assert_eq!(matches!(result, Some(PacketHandlerResult::Stop)), !allowed);
        assert_eq!(connection.login_success_sent, allowed);
        let packet = receive(&mut client).await?;
        let kicked = packet.payload.windows(9).any(|bytes| bytes == b"Not today");
        assert_eq!(kicked, !allowed);
    }
    Ok(())
}

/// A plugin that rewrites the packets of a 1.21 client, which has other numbers for them.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[expect(clippy::too_many_lines)]
async fn an_older_client_logs_in_through_a_plugin() -> TestResult {
    use crate::plugin::api::events::server::packet::{
        JavaConnectionPacketReceivedEvent, JavaConnectionPacketSentEvent,
    };
    use crate::plugin::event_change_tests::change;
    use pumpkin_protocol::java::client::config::{
        CFinishConfig, CKnownPacks, CPluginMessage, CRegistryData, CUpdateTags,
    };
    use pumpkin_protocol::java::client::login::CLoginSuccess;
    use pumpkin_protocol::java::server::{
        config::{SAcknowledgeFinishConfig, SKnownPacks},
        handshake::SHandShake,
        login::SLoginAcknowledged,
    };

    const OLD: JavaMinecraftVersion = JavaMinecraftVersion::V_1_21;
    const NEW: JavaMinecraftVersion = CURRENT_MC_VERSION;

    let folder = tempfile::tempdir()?;
    let server = offline_server(&folder, false).await?;
    server.plugin_manager.java_versions.register("old", [OLD]);
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let heard = seen.clone();
    change(&server, move |event: &mut JavaConnectionPacketSentEvent| {
        assert_eq!(event.version, OLD);
        let ids = if event.state == ConnectionState::Login {
            vec![(CLoginSuccess::to_id(NEW), CLoginSuccess::to_id(OLD))]
        } else {
            vec![
                (CPluginMessage::to_id(NEW), CPluginMessage::to_id(OLD)),
                (CKnownPacks::to_id(NEW), CKnownPacks::to_id(OLD)),
                (CRegistryData::to_id(NEW), CRegistryData::to_id(OLD)),
                (CUpdateTags::to_id(NEW), CUpdateTags::to_id(OLD)),
                (CFinishConfig::to_id(NEW), CFinishConfig::to_id(OLD)),
            ]
        };
        if event.state == ConnectionState::Login {
            // 1.21 has no session and no options at the end, and one more yes or no.
            let mut payload = event.payload[..event.payload.len() - 17].to_vec();
            payload.push(0);
            event.payload = payload.into();
        }
        match ids.iter().find(|(new, _)| *new == event.packet_id) {
            Some((_, old)) => event.packet_id = *old,
            // A client that old does not know the packet.
            None => event.cancelled = true,
        }
    });
    change(
        &server,
        move |event: &mut JavaConnectionPacketReceivedEvent| {
            let mut heard = heard
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            heard.push((event.state, event.packet_id));
            let ids = if event.state == ConnectionState::Login {
                vec![
                    (SLoginStart::to_id(OLD), SLoginStart::to_id(NEW)),
                    (
                        SLoginAcknowledged::to_id(OLD),
                        SLoginAcknowledged::to_id(NEW),
                    ),
                ]
            } else {
                vec![
                    (SKnownPacks::to_id(OLD), SKnownPacks::to_id(NEW)),
                    (
                        SAcknowledgeFinishConfig::to_id(OLD),
                        SAcknowledgeFinishConfig::to_id(NEW),
                    ),
                ]
            };
            let id = ids.iter().find(|(old, _)| *old == event.packet_id);
            event.packet_id = id.map_or(-1, |(_, new)| *new);
        },
    );

    let (mut connection, mut client) = login_connection(&server, NEW);
    connection
        .connection_state
        .store(ConnectionState::HandShake);
    let hello = SHandShake {
        protocol_version: pumpkin_protocol::VarInt(OLD.protocol_version()),
        server_address: "localhost".into(),
        server_port: 25565,
        next_state: ConnectionState::Login,
    };
    let mut payload = Vec::new();
    hello.write_packet_data(&mut payload, &OLD)?;
    let hello = RawPacket {
        id: 0,
        payload: payload.into(),
    };
    assert!(connection.handle_packet(&server, &hello).await?.is_none());
    assert!(!connection.is_closed());
    assert_eq!(connection.version.load(), OLD);

    let start = SLoginStart {
        name: "Steve".into(),
        uuid: Uuid::from_u128(1),
    };
    let start = serverbound(&start, OLD)?;
    assert!(connection.handle_packet(&server, &start).await?.is_none());
    // The client can read the answer in its own format.
    let success = receive(&mut client).await?;
    assert_eq!(success.id, CLoginSuccess::to_id(OLD));
    let mut expected = Vec::new();
    let id = offline_uuid("Steve");
    CLoginSuccess::new(&id, "Steve", &[], false, Uuid::nil(), 0)
        .write_packet_data(&mut expected, &OLD)?;
    assert_eq!(success.payload, expected);

    let packet = serverbound(&SLoginAcknowledged, OLD)?;
    assert!(connection.handle_packet(&server, &packet).await?.is_none());
    let packs = RawPacket {
        id: SKnownPacks::to_id(OLD),
        payload: Bytes::from_static(&[0]),
    };
    assert!(connection.handle_packet(&server, &packs).await?.is_none());
    let mut registries = 0;
    loop {
        let packet = receive(&mut client).await?;
        if packet.id == CFinishConfig::to_id(OLD) {
            break;
        }
        registries += u32::from(packet.id == CRegistryData::to_id(OLD));
    }
    assert!(registries > 0);
    let packet = serverbound(&SAcknowledgeFinishConfig, OLD)?;
    let done = connection.handle_packet(&server, &packet).await?;
    let Some(PacketHandlerResult::ReadyToPlay(profile, _)) = done else {
        return Err("the client did not get in".into());
    };
    assert_eq!((profile.name.as_str(), profile.id), ("Steve", id));
    assert_eq!(connection.connection_state.load(), ConnectionState::Play);
    let seen = seen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .len();
    assert_eq!(seen, 4);
    server.shutdown().await;
    Ok(())
}
