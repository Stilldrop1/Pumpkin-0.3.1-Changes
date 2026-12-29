//! More events whose changes have to count, and a look for events that never happen.
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;

use bytes::Bytes;
use pumpkin_data::entity::EntityPose;
use pumpkin_data::{dimension::Dimension, entity::EntityType};
use pumpkin_protocol::codec::var_int::VarInt;
use pumpkin_protocol::java::server::play::SRecipeBookChangeSettings;
use pumpkin_util::math::{position::BlockPos, vector3::Vector3};
use pumpkin_world::chunk::ChunkData;

use super::api::events::entity::{
    entity_knockback_by_entity::EntityKnockbackByEntityEvent,
    entity_pose_change::EntityPoseChangeEvent, entity_teleport::EntityTeleportEvent,
};
use super::api::events::player::{
    player_input::PlayerInputEvent, player_kick::PlayerKickEvent,
    player_recipe_book_settings_change::PlayerRecipeBookSettingsChangeEvent,
};
use super::event_change_tests::change;
use crate::entity::r#type::from_type;
use crate::entity::{Entity, ai::test_support};
use crate::net::DisconnectReason;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const PLACE: BlockPos = BlockPos::new(8, 64, 8);

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn changes_to_the_moves_of_entities_count() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let chunks = &world.level.loaded_chunks;
    chunks.insert(PLACE.chunk_position(), ChunkData::empty_sync(0, 0));
    let place = PLACE.to_centered_f64();
    let cow = from_type(&EntityType::COW, place, &world, uuid::Uuid::new_v4());
    let entity = cow.get_entity();
    let other = Entity::new(world.clone(), place, &EntityType::ZOMBIE);

    // Twice the force pushes twice as far.
    let push = Vector3::new(0.5, 0.25, 0.0);
    let pushed = || entity.fire_knockback_events(1.0, push, Some(&other));
    assert_eq!(pushed(), Some(push));
    change(&server, |event: &mut EntityKnockbackByEntityEvent| {
        event.force *= 2.0;
    });
    assert_eq!(pushed(), Some(push * 2.0));

    entity.set_pose(EntityPose::Swimming);
    assert_eq!(entity.pose.load(), EntityPose::Swimming);
    change(&server, |event: &mut EntityPoseChangeEvent| {
        event.pose = (EntityPose::Sleeping as u8).to_string();
    });
    entity.set_pose(EntityPose::Crouching);
    assert_eq!(entity.pose.load(), EntityPose::Sleeping);

    let elsewhere = place.add_raw(3.0, 0.0, 0.0);
    change(&server, move |event: &mut EntityTeleportEvent| {
        event.to_position = elsewhere;
    });
    assert_eq!(entity.fire_teleport_event(place), Some(elsewhere));
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn changes_to_what_clients_say_count() -> TestResult {
    use super::api::events::player::player_custom_payload::PlayerCustomPayloadEvent;
    use pumpkin_data::packet::CURRENT_MC_VERSION;
    use pumpkin_protocol::RawPacket;
    use pumpkin_protocol::java::server::play::SCustomPayload;
    use pumpkin_protocol::packet::MultiVersionJavaPacket;

    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Talker")?;
    let java = player.client.java().ok_or("a Java client")?;

    player.apply_client_input(&server, 1);
    assert_eq!(player.last_input.load(Relaxed), 1);
    change(&server, |event: &mut PlayerInputEvent| {
        assert_eq!(event.input, "10");
        event.input = "100".to_owned();
    });
    player.apply_client_input(&server, 2);
    assert_eq!(player.last_input.load(Relaxed), 4);

    let packet = SRecipeBookChangeSettings {
        book_type: VarInt(0),
        is_open: true,
        is_filtering: true,
    };
    let saved = |name: &str| {
        let mut book = pumpkin_nbt::compound::NbtCompound::new();
        player.recipe_book_settings.load().write_nbt(&mut book);
        book.get_bool(name)
    };
    change(
        &server,
        |event: &mut PlayerRecipeBookSettingsChangeEvent| {
            event.is_open = false;
        },
    );
    java.handle_recipe_book_change_settings(&server, &player, &packet);
    assert_eq!(saved("isGuiOpen"), Some(false));
    assert_eq!(saved("isFilteringCraftable"), Some(true));
    change(
        &server,
        |event: &mut PlayerRecipeBookSettingsChangeEvent| {
            event.is_filtering = false;
            event.cancelled = true;
        },
    );
    java.handle_recipe_book_change_settings(&server, &player, &packet);
    assert_eq!(saved("isFilteringCraftable"), Some(true));

    change(&server, |event: &mut PlayerCustomPayloadEvent| {
        if event.channel == "minecraft:brand" {
            event.data = Bytes::from_static(b"\x05other");
        }
    });
    let mut payload = vec![15];
    payload.extend(b"minecraft:brand\x07vanilla");
    let packet = RawPacket {
        id: SCustomPayload::to_id(CURRENT_MC_VERSION),
        payload: payload.into(),
    };
    java.handle_play_packet(&player, &server, &packet)
        .map_err(|_| "a wrong packet")?;
    assert_eq!(java.brand.load().as_deref(), Some("other"));
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugin_chooses_where_a_player_respawns_and_which_channels_count() -> TestResult {
    use super::api::events::player::{
        player_channel::PlayerChannelEvent, player_register_channel::PlayerRegisterChannelEvent,
        player_respawn::PlayerRespawnEvent,
    };
    use pumpkin_data::packet::CURRENT_MC_VERSION;
    use pumpkin_protocol::RawPacket;
    use pumpkin_protocol::java::server::play::SCustomPayload;
    use pumpkin_protocol::packet::MultiVersionJavaPacket;
    use std::sync::{Arc, Mutex};

    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let chunks = &world.level.loaded_chunks;
    chunks.insert(PLACE.chunk_position(), ChunkData::empty_sync(0, 0));
    let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Again")?;
    let place = PLACE.to_centered_f64();
    change(&server, move |event: &mut PlayerRespawnEvent| {
        event.position = place;
        event.yaw = 45.0;
    });
    world.respawn_player(&player, true).await;
    let entity = &player.living_entity.entity;
    assert_eq!((entity.pos.load(), entity.yaw.load()), (place, 45.0));

    let channels = Arc::new(Mutex::new(Vec::new()));
    let heard = channels.clone();
    change(&server, |event: &mut PlayerRegisterChannelEvent| {
        event.cancelled = event.channel == "kit:no";
        event.channel.push('s');
    });
    change(&server, move |event: &mut PlayerChannelEvent| {
        if let Ok(mut heard) = heard.lock() {
            heard.push(event.channel.clone());
        }
    });
    let mut payload = vec![18];
    payload.extend(b"minecraft:registerkit:no\0kit:yes");
    let packet = RawPacket {
        id: SCustomPayload::to_id(CURRENT_MC_VERSION),
        payload: payload.into(),
    };
    let java = player.client.java().ok_or("a Java client")?;
    java.handle_play_packet(&player, &server, &packet)
        .map_err(|_| "a wrong packet")?;
    assert_eq!(*channels.lock().map_err(|_| "lock")?, ["kit:yess"]);
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugin_says_why_a_player_is_kicked() -> TestResult {
    use tokio::io::AsyncReadExt;

    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, mut peer) = test_support::java_sound_recipient(&server, &world, "Kicked")?;
    change(&server, |event: &mut PlayerKickEvent| {
        assert_eq!(event.reason, "Bye");
        event.reason = "Because of a plugin".to_owned();
    });
    let bye = pumpkin_util::text::TextComponent::text("Bye");
    player.kick(DisconnectReason::Kicked, &bye);
    let text = b"Because of a plugin";
    let mut received = Vec::new();
    let reading = async {
        while !received.windows(text.len()).any(|part| part == text) {
            if peer.read_buf(&mut received).await? == 0 {
                return Err(std::io::ErrorKind::UnexpectedEof.into());
            }
        }
        std::io::Result::Ok(())
    };
    tokio::time::timeout(std::time::Duration::from_secs(5), reading).await??;
    server.shutdown().await;
    Ok(())
}

/// The names of the events in this folder.
fn collect(folder: &Path, files: &mut Vec<(String, String)>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() {
            collect(&path, files)?;
        } else if path.extension().is_some_and(|end| end == "rs") {
            let name = path.to_string_lossy().replace('\\', "/");
            let text = std::fs::read_to_string(&path)?;
            files.push((name, text));
        }
    }
    Ok(())
}

/// The tests of a file are at its end. Some files only name theirs near the start.
fn without_tests(text: &str) -> String {
    let text = text.replace('\r', "");
    let mut tests = text
        .match_indices("#[cfg(test)]\nmod ")
        .filter(|(start, _)| {
            let name = text[*start..].lines().nth(1);
            name.is_some_and(|name| name.ends_with('{'))
        });
    let end = tests.next().map_or(text.len(), |(start, _)| start);
    text[..end].to_owned()
}

/// The connection chooses the version of a packet. Only the code of the network knows about it.
#[test]
#[cfg_attr(target_os = "android", ignore = "the emulator has no source tree")]
fn no_packet_asks_for_a_version() -> TestResult {
    let mut files = Vec::new();
    collect(
        concat!(env!("CARGO_MANIFEST_DIR"), "/src").as_ref(),
        &mut files,
    )?;
    let mut wrong = Vec::new();
    for (name, text) in &files {
        if name.contains("test") || name.contains("/entity/ai/mod.rs") {
            continue;
        }
        let text = without_tests(text);
        if !name.contains("/src/net/java/") {
            let by_hand = [
                "write_packet_for_version(",
                "send_packet_now_as(",
                "packet_encoder::serialize_packet",
                "write_packet_data(",
            ];
            wrong.extend(
                by_hand
                    .iter()
                    .filter(|call| text.contains(**call))
                    .map(|call| format!("{call} in {name}")),
            );
        }
        // A packet that is made for a version, such as `CLogin::new(version, ..)`.
        for (start, _) in text.match_indices("::new(") {
            let word = |c: char| c.is_alphanumeric() || c == '_';
            let packet = text[..start]
                .rsplit(|c| !word(c))
                .next()
                .unwrap_or_default();
            let mut letters = packet.chars();
            let is_packet = matches!(letters.next(), Some('C'))
                && letters.next().is_some_and(char::is_uppercase)
                && letters.next().is_some_and(char::is_lowercase);
            let end = text[start..]
                .find(';')
                .map_or(text.len(), |end| start + end);
            if is_packet && text[start..end].contains("version.load()") {
                wrong.push(format!("{packet} in {name}"));
            }
        }
    }
    assert!(files.len() > 1000, "{}", files.len());
    assert_eq!(wrong, Vec::<String>::new());
    Ok(())
}

#[test]
#[cfg_attr(target_os = "android", ignore = "the emulator has no source tree")]
fn every_event_happens_somewhere() -> TestResult {
    let mut files = Vec::new();
    collect(
        concat!(env!("CARGO_MANIFEST_DIR"), "/src").as_ref(),
        &mut files,
    )?;
    let (events, others): (Vec<_>, Vec<_>) = files
        .into_iter()
        .partition(|(name, _)| name.contains("/plugin/api/events/"));
    let is_test = |name: &str| name.contains("test") || name.contains("/plugin/loader/");
    let others: Vec<String> = others
        .iter()
        .filter(|(name, _)| !is_test(name))
        .map(|(_, text)| without_tests(text))
        .collect();
    let mut count = 0;
    let mut unused = Vec::new();
    for (_, text) in &events {
        let mut lines = text.lines();
        while let Some(line) = lines.next() {
            if !(line.starts_with("#[derive(") && line.contains("Event")) {
                continue;
            }
            let found = lines.find_map(|line| line.strip_prefix("pub struct "));
            let name = found.ok_or("an event without a name")?;
            let name = name
                .split([' ', '<', '(', ';', '{'])
                .next()
                .ok_or("a name")?;
            count += 1;
            // It is made by its name, or by a function next to it.
            let makes = |text: &String| {
                let mut uses = text.match_indices(name);
                uses.any(|(start, _)| {
                    let before = text[..start].chars().next_back();
                    let after = &text[start + name.len()..];
                    before.is_none_or(|before| !before.is_alphanumeric())
                        && (after.starts_with("::") || after.starts_with(" {"))
                })
            };
            let helper = match name {
                "DialogShowEvent" => Some("dialog_cancelled_by_plugin("),
                "EntityDyeEvent" => Some("ask_dye("),
                _ => None,
            };
            let helper = helper.is_some_and(|call| others.iter().any(|text| text.contains(call)));
            if !others.iter().any(makes) && !helper {
                unused.push(name.to_owned());
            }
        }
    }
    assert!(count > 250, "{count}");
    assert_eq!(unused, Vec::<String>::new());
    Ok(())
}
