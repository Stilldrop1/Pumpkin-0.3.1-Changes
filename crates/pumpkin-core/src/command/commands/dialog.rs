use crate::command::argument_builder::{ArgumentBuilder, argument, command, literal};
use crate::command::argument_types::dialog::{DialogArg, DialogArgumentType};
use crate::command::argument_types::entity::EntityArgumentType;
use crate::command::context::command_context::CommandContext;
use crate::command::errors::error_types::LiteralCommandErrorType;
use crate::command::node::dispatcher::CommandDispatcher;
use crate::command::node::{CommandExecutor, CommandExecutorResult};
use crate::plugin::api::events::dialog::{DialogClearEvent, dialog_cancelled_by_plugin};
use pumpkin_protocol::IdOr;
use pumpkin_protocol::java::client::dialog::DialogNBT;
use pumpkin_protocol::java::client::play::{CPlayClearDialog, CPlayShowDialog};
use pumpkin_util::PermissionLvl;
use pumpkin_util::permission::{Permission, PermissionDefault, PermissionRegistry};
use pumpkin_util::text::TextComponent;

const DESCRIPTION: &str = "Manages player dialog screens.";
const PERMISSION: &str = "minecraft:command.dialog";

const ARG_TARGETS: &str = "targets";
const ARG_DIALOG: &str = "dialog";

struct DialogClearExecutor;

impl CommandExecutor for DialogClearExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let targets = EntityArgumentType::get_players(context, ARG_TARGETS)?;

        let count = targets.len();
        let packet = CPlayClearDialog::new();
        for player in &targets {
            if player
                .world()
                .cancelled_by_plugin(|| DialogClearEvent::new(player.clone()))
            {
                continue;
            }
            player.try_send_client_packet(&packet);
        }

        let msg = if count == 1 {
            TextComponent::text(format!(
                "Cleared dialog for {}",
                targets[0].gameprofile.name
            ))
        } else {
            TextComponent::text(format!("Cleared dialogs for {count} players"))
        };
        context.source.send_feedback(msg, true);

        Ok(count as i32)
    }
}

static REGISTRY_ERROR: LiteralCommandErrorType = LiteralCommandErrorType::new(
    "Registry-defined dialogs are not yet supported. Please specify the dialog inline using SNBT.",
);

struct DialogShowExecutor;

impl CommandExecutor for DialogShowExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let targets = EntityArgumentType::get_players(context, ARG_TARGETS)?;
        let dialog_arg = DialogArgumentType::get(context, ARG_DIALOG)?;

        match dialog_arg {
            DialogArg::Nbt(compound) => {
                let count = targets.len();
                let dialog_nbt = DialogNBT::from_nbt(compound);
                let packet = CPlayShowDialog::new(IdOr::Value(dialog_nbt));

                for player in &targets {
                    if dialog_cancelled_by_plugin(player, compound) {
                        continue;
                    }
                    player.try_send_client_packet(&packet);
                }

                let msg = if count == 1 {
                    TextComponent::text(format!("Showed dialog to {}", targets[0].gameprofile.name))
                } else {
                    TextComponent::text(format!("Showed dialog to {count} players"))
                };
                context.source.send_feedback(msg, true);

                Ok(count as i32)
            }
            DialogArg::Id(_id) => Err(REGISTRY_ERROR.create_without_context()),
        }
    }
}

pub fn register(dispatcher: &mut CommandDispatcher, registry: &PermissionRegistry) {
    registry.register_permission_or_panic(Permission::new(
        PERMISSION,
        DESCRIPTION,
        PermissionDefault::Op(PermissionLvl::Two),
    ));

    dispatcher.register(
        command("dialog", DESCRIPTION)
            .requires(PERMISSION)
            .then(literal("clear").then(
                argument(ARG_TARGETS, EntityArgumentType::Players).executes(DialogClearExecutor),
            ))
            .then(
                literal("show").then(
                    argument(ARG_TARGETS, EntityArgumentType::Players).then(
                        argument(ARG_DIALOG, DialogArgumentType).executes(DialogShowExecutor),
                    ),
                ),
            ),
    );
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    };

    use pumpkin_data::{dimension::Dimension, packet::CURRENT_MC_VERSION};
    use pumpkin_protocol::java::client::dialog::{DialogAction, DialogBody, DialogInput};
    use pumpkin_protocol::{
        java::{client::play::CKeepAlive, packet_decoder::TCPNetworkDecoder},
        packet::MultiVersionJavaPacket,
    };
    use tokio::io::{BufReader, DuplexStream};

    use super::*;
    use crate::{
        command::CommandSender,
        entity::{
            ai::test_support::{java_sound_recipient, read_java_packets_through_marker},
            player::Player,
        },
        plugin::{BoxFuture, EventPriority, EventRwHandler, api::events::dialog::DialogShowEvent},
        server::Server,
        test_support::TestServer,
    };

    type TestResult<T> = Result<T, Box<dyn std::error::Error>>;

    struct Cancel(AtomicBool);

    impl EventRwHandler<DialogClearEvent> for Cancel {
        fn handle<'a>(
            &'a self,
            _: &'a Arc<Server>,
            event: &'a mut DialogClearEvent,
        ) -> BoxFuture<'a, ()> {
            Box::pin(async move { event.cancelled = self.0.load(Relaxed) })
        }
    }

    impl EventRwHandler<DialogShowEvent> for Cancel {
        fn handle<'a>(
            &'a self,
            _: &'a Arc<Server>,
            event: &'a mut DialogShowEvent,
        ) -> BoxFuture<'a, ()> {
            Box::pin(async move {
                event.cancelled = self.0.load(Relaxed);
                let dialog = &event.dialog;
                assert_eq!(dialog.r#type, "minecraft:confirmation");
                assert_eq!(dialog.title.clone().get_text(), "Rules");
                assert!(!dialog.can_close_with_escape);
                assert!(matches!(
                    dialog.body.as_slice(),
                    [DialogBody::PlainMessage { contents }] if contents.clone().get_text() == "Read"
                ));
                assert!(matches!(
                    dialog.inputs.as_slice(),
                    [DialogInput::SingleOption { options, initial_index: 1, .. }]
                        if options.len() == 2
                ));
                let [yes, no] = dialog.buttons.as_slice() else {
                    panic!("expected two buttons");
                };
                assert!(matches!(&yes.action, DialogAction::Custom { id, .. } if id == "a:yes"));
                assert!(
                    matches!(&no.action, DialogAction::OpenUrl { url } if url == "https://a.b")
                );
            })
        }
    }

    /// Runs the command and returns how many packets with this id the player got.
    async fn packets_after(
        server: &Arc<Server>,
        player: &Player,
        decoder: &mut TCPNetworkDecoder<BufReader<DuplexStream>>,
        command: &str,
        id: i32,
    ) -> TestResult<usize> {
        server
            .command_dispatcher
            .load()
            .handle_command(&CommandSender::Console.into_source(server), command);
        player.try_send_client_packet(&CKeepAlive::new(1));
        let packets = read_java_packets_through_marker(decoder, CURRENT_MC_VERSION, 1).await?;
        Ok(packets.iter().filter(|packet| packet.id == id).count())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_plugin_can_stop_dialog_clear() -> TestResult<()> {
        let server = TestServer::new();
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, peer) = java_sound_recipient(&server, &world, "Reader")?;
        let mut decoder = TCPNetworkDecoder::new(BufReader::new(peer));
        let cancel = Arc::new(Cancel(AtomicBool::new(true)));
        server
            .plugin_manager
            .register_blocking::<DialogClearEvent, _>(cancel.clone(), EventPriority::Normal, None);
        let id = CPlayClearDialog::to_id(CURRENT_MC_VERSION);
        for (cancelled, cleared) in [(true, 0), (false, 1)] {
            cancel.0.store(cancelled, Relaxed);
            let command = "dialog clear Reader";
            let packets = packets_after(&server, &player, &mut decoder, command, id).await?;
            assert_eq!(packets, cleared);
        }
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_plugin_sees_and_can_stop_dialog_show() -> TestResult<()> {
        let server = TestServer::new();
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, peer) = java_sound_recipient(&server, &world, "Reader")?;
        let mut decoder = TCPNetworkDecoder::new(BufReader::new(peer));
        let cancel = Arc::new(Cancel(AtomicBool::new(true)));
        server
            .plugin_manager
            .register_blocking::<DialogShowEvent, _>(cancel.clone(), EventPriority::Normal, None);
        let id = CPlayShowDialog::<'static>::to_id(CURRENT_MC_VERSION);
        let command = r#"dialog show Reader {type:"minecraft:confirmation",title:"Rules",can_close_with_escape:false,body:{type:"minecraft:plain_message",contents:"Read"},inputs:[{type:"minecraft:single_option",key:"k",label:"Pick",options:["a",{id:"b",initial:true}]}],yes:{label:"Yes",action:{type:"minecraft:custom",id:"a:yes"}},no:{label:"No",action:{type:"open_url",url:"https://a.b"}}}"#;
        for (cancelled, shown) in [(true, 0), (false, 1)] {
            cancel.0.store(cancelled, Relaxed);
            let packets = packets_after(&server, &player, &mut decoder, command, id).await?;
            assert_eq!(packets, shown);
        }
        Ok(())
    }
}
