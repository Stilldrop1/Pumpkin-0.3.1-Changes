//! Mods hear once that the server starts, runs and stops, and can still save when it stops.
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use pumpkin_config::{AdvancedConfiguration, BasicConfiguration, TelemetryConfig};
use pumpkin_data::dimension::Dimension;

use super::fields::Value;
use super::tests::NO_NEEDS;
use super::{
    Answer, ModPack, Mods, SERVER_STARTED, SERVER_STARTING, SERVER_STOPPING, clients::ClientNeeds,
    commands::ModCommand, data,
};
use crate::PumpkinServer;
use crate::data::VanillaData;
use crate::server::Server;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const MOMENTS: [&str; 3] = [SERVER_STARTING, SERVER_STARTED, SERVER_STOPPING];

/// Keeps the moments, and saves one more run when the server stops.
#[derive(Default)]
struct Keeper {
    server: OnceLock<Weak<Server>>,
    heard: Mutex<Vec<String>>,
}

impl Keeper {
    fn heard(&self) -> Vec<String> {
        let heard = self.heard.lock().unwrap_or_else(PoisonError::into_inner);
        heard.clone()
    }
}

/// How often the mod saved in this world.
fn runs(server: &Server, new: Option<u8>) -> Option<u8> {
    let mut request = vec![0];
    Value::write(&"minecraft:overworld".to_owned(), &mut request);
    Value::write(&"runs".to_owned(), &mut request);
    let operation = new.map_or(data::READ, |new| {
        request.extend([1, new]);
        data::WRITE
    });
    let answer = data::call(server, "kit", |_, _| Some(1), operation, &request);
    answer.ok()?.get(5).copied()
}

impl Mods for Keeper {
    fn data_packs(&self) -> Vec<ModPack> {
        Vec::new()
    }
    fn client_needs(&self) -> &ClientNeeds {
        &NO_NEEDS
    }
    fn connect(&self, server: Weak<Server>) {
        let _ = self.server.set(server);
    }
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
        MOMENTS.contains(&event)
    }
    fn notify(&self, event: &str, _data: &[u8]) {
        if !self.listens(event) {
            return;
        }
        let server = self.server.get().and_then(Weak::upgrade);
        let server = server.expect("the server is there at each moment");
        // The worlds are open at each of them.
        let before = runs(&server, None).unwrap_or(0);
        if event == SERVER_STOPPING {
            runs(&server, Some(before + 1));
        }
        let mut heard = self.heard.lock().unwrap_or_else(PoisonError::into_inner);
        heard.push(event.to_owned());
    }
    fn ask(&self, _: &str, data: Vec<u8>, _: &dyn Fn(&[u8]) -> bool) -> (Answer, Vec<u8>) {
        (Answer::Usual, data)
    }
}

/// Opens the world in `folder`, stops at once, and returns how many runs were saved before.
async fn run(
    folder: &tempfile::TempDir,
    mods: Option<Arc<Keeper>>,
) -> Result<Option<u8>, Box<dyn std::error::Error>> {
    let basic = BasicConfiguration {
        default_level_name: folder.path().to_string_lossy().into_owned(),
        allow_nether: false,
        allow_end: false,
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
    let mods_of_server = mods.clone().map(|mods| mods as Arc<dyn Mods>);
    let data = VanillaData::default();
    let server =
        Server::with_mods(basic, advanced, telemetry, data, Vec::new(), mods_of_server).await?;
    if let Some(mods) = &mods {
        assert_eq!(mods.heard(), [SERVER_STARTING]);
    }
    assert_eq!(server.get_all_players().len(), 0);
    let saved = runs(&server, None);
    let running = PumpkinServer {
        server: server.clone(),
        tcp_listener: None,
        nethernet_listener: None,
        standalone: false,
    };
    server.stop();
    running.start().await;
    if let Some(mods) = &mods {
        assert_eq!(mods.heard(), MOMENTS);
    }
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    assert!(world.players.load().is_empty());
    Ok(saved)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mods_hear_once_of_each_moment_and_save_at_the_end() -> TestResult {
    let folder = tempfile::tempdir()?;
    // Without mods the server starts and stops all the same.
    assert_eq!(run(&folder, None).await?, None);
    assert_eq!(run(&folder, Some(Arc::default())).await?, None);
    assert_eq!(run(&folder, Some(Arc::default())).await?, Some(1));
    // What was saved last is there, also when the mod is gone.
    assert_eq!(run(&folder, None).await?, Some(2));
    Ok(())
}
