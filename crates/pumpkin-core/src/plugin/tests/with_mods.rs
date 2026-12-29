//! A mod and a plugin on the same server.
use super::*;
use crate::command::argument_builder::{ArgumentBuilder, command};
use crate::command::{CommandContext, CommandExecutor, CommandExecutorResult, CommandSender};
use crate::mods::commands::ModCommand;
use crate::mods::fields::Value;
use crate::mods::operations::{Refusal, change};
use crate::mods::{Answer, ModPack, Mods, clients::ClientNeeds, tests::NO_NEEDS};
use crate::plugin::api::events::block::block_break::BlockBreakEvent;
use pumpkin_data::{Block, dimension::Dimension};
use pumpkin_util::PermissionLvl;
use pumpkin_util::math::{position::BlockPos, vector3::Vector3};
use pumpkin_util::permission::{Permission, PermissionDefault};
use std::sync::Weak;

type Heard = Arc<SyncMutex<Vec<&'static str>>>;

fn note(heard: &Heard, what: &'static str) {
    heard
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(what);
}

fn take(heard: &Heard) -> Vec<&'static str> {
    std::mem::take(&mut *heard.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Has the command `kit:ask`, which runs `/answer` of the plugin.
struct TestMod {
    heard: Heard,
    server: SyncMutex<Weak<Server>>,
}

impl TestMod {
    fn call_plugin(&self, allowed: bool) -> Result<Vec<u8>, Refusal> {
        let server = self.server.lock().unwrap_or_else(PoisonError::into_inner);
        let server = server.upgrade().ok_or(Refusal::Gone)?;
        let mut request = Vec::new();
        Value::write(&"minecraft:overworld".to_owned(), &mut request);
        Value::write(&1u32, &mut request);
        Value::write(&38u8, &mut request);
        Value::write(&"answer".to_owned(), &mut request);
        Value::write(&Vector3::new(0.5f64, 64.0, 0.5), &mut request);
        let allowed = |permission: &str| allowed && permission == "pumpkin:run_commands";
        change(&server, "kit", allowed, 96, &request)
    }
}

impl Mods for TestMod {
    fn data_packs(&self) -> Vec<ModPack> {
        Vec::new()
    }
    fn client_needs(&self) -> &ClientNeeds {
        &NO_NEEDS
    }
    fn connect(&self, server: Weak<Server>) {
        *self.server.lock().unwrap_or_else(PoisonError::into_inner) = server;
    }
    fn tick(&self, _time: i64) {}
    fn commands(&self) -> Vec<ModCommand> {
        vec![ModCommand {
            name: "kit:ask".to_owned(),
            description: String::new(),
            level: PermissionLvl::Two,
            forms: vec![Vec::new()],
        }]
    }
    fn run_command(&self, name: &str, _data: &[u8]) -> Option<Vec<u8>> {
        assert_eq!(name, "kit:ask");
        note(&self.heard, "mod called");
        self.call_plugin(true).ok()
    }
    fn run_hook(&self, _name: &str, _data: &[u8]) -> Option<Vec<u8>> {
        None
    }
    fn listens(&self, event: &str) -> bool {
        event == "pumpkin:block_break"
    }
    fn notify(&self, _event: &str, _data: &[u8]) {}
    fn ask(&self, _: &str, data: Vec<u8>, _: &dyn Fn(&[u8]) -> bool) -> (Answer, Vec<u8>) {
        note(&self.heard, "mod heard");
        (Answer::Usual, data)
    }
}

struct Reply(Heard);

impl CommandExecutor for Reply {
    fn execute(&self, _: &CommandContext) -> CommandExecutorResult {
        note(&self.0, "plugin called");
        Ok(1)
    }
}

struct Break(Heard);

impl EventRwHandler<BlockBreakEvent> for Break {
    fn handle<'a>(
        &'a self,
        _: &'a Arc<Server>,
        event: &'a mut BlockBreakEvent,
    ) -> futures::future::BoxFuture<'a, ()> {
        note(&self.0, "plugin heard");
        event.exp = 7;
        Box::pin(std::future::ready(()))
    }
}

fn load(heard: &Heard) -> Hook {
    let heard = heard.clone();
    hook(move |context| {
        let heard = heard.clone();
        async move {
            note(&heard, "plugin started");
            let allowed = PermissionDefault::Op(PermissionLvl::Two);
            context.register_permission(Permission::new("friend:answer", "", allowed))?;
            let node = command("answer", "").executes(Reply(heard.clone()));
            context.register_command(node, "answer");
            let handler = Arc::new(Break(heard));
            context.register_event_blocking::<BlockBreakEvent, _>(handler, EventPriority::Normal);
            Ok(())
        }
    })
}

/// The plugin calls the mod, the mod calls the plugin, and both hear of a block.
fn talk(server: &Arc<Server>) {
    let source = CommandSender::Dummy.into_source(server);
    let commands = server.command_dispatcher.load_full();
    commands.handle_command(&source, "kit:ask");
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    world.run_mod_requests();
    let position = BlockPos::new(0, 64, 0);
    let event = BlockBreakEvent::new(world, None, &Block::STONE, position, 5, true);
    let event = server.plugin_manager.fire_blocking(server, event);
    assert_eq!(event.exp, 7);
}

#[test]
fn a_mod_and_a_plugin_find_and_call_each_other() {
    let heard = Heard::default();
    let test_mod = Arc::new(TestMod {
        heard: heard.clone(),
        server: SyncMutex::default(),
    });
    let loader = Arc::new(TestLoader::default());
    let path = loader.add("friend", load(&heard), ok());
    let server = test_server_with(loader.clone(), Some(test_mod.clone()));
    let manager = &server.plugin_manager;
    let both = ["mod called", "plugin called", "plugin heard", "mod heard"];
    server.runtime.block_on(async {
        assert!(manager.try_load_plugin(&server, &path).await.is_ok());
        assert_eq!(take(&heard), ["plugin started"]);
        talk(&server);
        assert_eq!(take(&heard), both);

        manager.hot_reload(&server, &path).await;
        eventually(|| manager.is_plugin_active("friend")).await;
        assert_eq!(take(&heard), ["plugin started"]);
        server.reload_datapacks(&server).unwrap();
        talk(&server);
        assert_eq!(take(&heard), both);

        assert_eq!(test_mod.call_plugin(false), Err(Refusal::Denied));
        let unloaded = manager.unload_plugin("friend").await;
        // It is gone, but the code of its commands stays in memory.
        assert!(unloaded.is_err_and(|error| error.is_library_in_use()));
        let source = CommandSender::Dummy.into_source(&server);
        let commands = server.command_dispatcher.load_full();
        commands.handle_command(&source, "kit:ask");
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        world.run_mod_requests();
        assert_eq!(take(&heard), ["mod called"]);

        // The server stops with the mod and another plugin on it.
        let path = loader.add("late", ok(), ok());
        assert!(manager.try_load_plugin(&server, &path).await.is_ok());
        assert!(manager.is_plugin_active("late"));
        let before = loader.unloaded();
        assert!(manager.unload_all_plugins().await.is_ok());
        assert!(!manager.is_plugin_loaded("late"));
        assert_eq!(loader.unloaded(), before + 1);
        server.shutdown().await;
        drop(world);
        assert_eq!(take(&heard), Vec::<&str>::new());
    });
}
