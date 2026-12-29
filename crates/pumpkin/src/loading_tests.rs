//! Real mods and plugins in a server that no one can join.
use pumpkin_config::{AdvancedConfiguration, BasicConfiguration, TelemetryConfig};
use pumpkin_core::command::{CapturedOutput, CommandSender};
use pumpkin_core::data::VanillaData;
use pumpkin_core::mods::Mods;
use pumpkin_core::plugin::loader::PluginLoader;
use pumpkin_core::plugin::server::server_broadcast::ServerBroadcastEvent;
use pumpkin_core::server::Server;
use pumpkin_data::{Block, dimension::Dimension};
use pumpkin_util::math::vector2::Vector2;
use pumpkin_util::text::TextComponent;
use pumpkin_wasm_host::WasmPluginLoader;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

async fn server(
    folder: &Path,
    loaders: Vec<Arc<dyn PluginLoader>>,
    mods: Option<Arc<dyn Mods>>,
) -> Result<Arc<Server>, Box<dyn Error>> {
    let basic = BasicConfiguration {
        default_level_name: folder.join("world").to_string_lossy().into_owned(),
        allow_nether: false,
        allow_end: false,
        allow_chat_reports: false,
        ..Default::default()
    };
    let mut advanced = AdvancedConfiguration::default();
    advanced.update_checker.enabled = false;
    advanced.networking.java.online_mode = false;
    advanced.networking.bedrock.enabled = false;
    advanced.networking.bedrock.authentication.enabled = false;
    let telemetry = TelemetryConfig {
        enabled: false,
        ..Default::default()
    };
    let data = VanillaData::default();
    Ok(Server::with_mods(basic, advanced, telemetry, data, loaders, mods).await?)
}

/// Does what the guide tells authors: copy the template, build it, pack it and start a server.
///
/// The first run needs `rustup target add wasm32-wasip2`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mod_made_from_the_template_loads() -> Result<(), Box<dyn Error>> {
    let sdk = Path::new(env!("CARGO_MANIFEST_DIR")).join("../pumpkin-mod-sdk");
    let sdk = std::path::absolute(sdk)?;
    let folder = tempfile::tempdir()?;
    let own = folder.path().join("my_mod");
    std::fs::create_dir_all(own.join("src"))?;
    for file in ["mod.toml", "src/lib.rs"] {
        std::fs::copy(sdk.join("template").join(file), own.join(file))?;
    }
    let manifest = std::fs::read_to_string(sdk.join("template/Cargo.toml"))?;
    let sdk = sdk.to_string_lossy().replace('\\', "/");
    let there = manifest.replace("path = \"..\"", &format!("path = \"{sdk}\""));
    assert_ne!(there, manifest);
    std::fs::write(own.join("Cargo.toml"), there)?;

    let run = |arguments: &[&str], folder: &Path, target: Option<PathBuf>| {
        let mut cargo = Command::new(env!("CARGO"));
        cargo.args(arguments).current_dir(folder);
        if let Some(target) = target {
            cargo.env("CARGO_TARGET_DIR", target);
        }
        let done = cargo.output()?;
        let said = String::from_utf8_lossy(&done.stderr).into_owned();
        done.status.success().then_some(()).ok_or(said)?;
        Ok::<_, Box<dyn Error>>(())
    };
    let build = ["build", "--release", "--target", "wasm32-wasip2"];
    run(&build, &own, Some(own.join("target")))?;
    let mods = folder.path().join("mods");
    std::fs::create_dir(&mods)?;
    let package = mods.join("my_mod.zip");
    let (own, package) = (own.to_string_lossy(), package.to_string_lossy());
    let tool = ["run", "--locked", "-p", "pumpkin-mod-tools", "--", "pack"];
    let pack = [&tool[..], &[&own, &package]].concat();
    run(&pack, Path::new(env!("CARGO_MANIFEST_DIR")), None)?;

    let world = folder.path().join("world");
    std::fs::create_dir(&world)?;
    let config = pumpkin_config::ModsConfig::default();
    let mods = crate::mods::load(folder.path(), &world, &config)?.ok_or("no mods")?;
    let server = server(folder.path(), Vec::new(), Some(mods)).await?;
    let output = CapturedOutput::new(CommandSender::Console, true);
    let source = CommandSender::Captured(output.clone()).into_source(&server);
    let dispatcher = server.command_dispatcher.load_full();
    dispatcher.handle_command(&source, "my_mod:hello");
    let said = output.take_messages();
    let said: Vec<_> = said.into_iter().map(TextComponent::get_text).collect();
    assert_eq!(said, ["Hello!"]);
    server.shutdown().await;
    Ok(())
}

/// The folder has `old.wasm`, made with the interface of Pumpkin 0.3.0, `public.wasm`, made with
/// that of Pumpkin 0.3.1, and `ours.wasm`, which asks for things only this server has. They put
/// their name behind each broadcast. `flat.wasm` keeps texts it made while it had a chunk.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs plugins in the folder PUMPKIN_TEST_PLUGINS"]
async fn plugins_of_all_versions_load_together() -> Result<(), Box<dyn Error>> {
    let plugins = PathBuf::from(std::env::var("PUMPKIN_TEST_PLUGINS")?);
    let folder = tempfile::tempdir()?;
    let loader = Arc::new(WasmPluginLoader::new(false));
    let server = server(folder.path(), vec![loader], None).await?;
    let manager = &server.plugin_manager;
    let names = ["old", "public", "ours", "flat"];
    for name in names {
        let path = plugins.join(format!("{name}.wasm"));
        manager.try_load_plugin(&server, &path).await?;
    }
    assert!(names.iter().all(|name| manager.is_plugin_active(name)));
    let event = ServerBroadcastEvent::new(TextComponent::text("Hi"), TextComponent::text("Me"));
    let text = manager.fire(&server, event).await.message.get_text();
    for name in ["Hi", " old", " public", " ours(true, true)", " flat"] {
        assert!(text.contains(name), "{text}");
    }
    // Each chunk is one more object that the plugin frees and whose number is used again.
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    for x in 100..108 {
        let chunk = Vector2::new(x, 100);
        let floor = world
            .level
            .get_or_fetch_chunk(chunk, |chunk| chunk.section.get_block_absolute_y(0, -64, 0));
        // A plugin that fails never gives the chunk back.
        let floor = tokio::time::timeout(Duration::from_secs(60), floor).await?;
        assert_eq!(floor, Some(Block::STONE.default_state.id));
    }
    let event = ServerBroadcastEvent::new(TextComponent::text("Hi"), TextComponent::text("Me"));
    let text = manager.fire(&server, event).await.message.get_text();
    assert!(text.contains(" flat"), "{text}");
    server.shutdown().await;
    Ok(())
}
