use std::num::NonZero;
use std::sync::atomic::Ordering::Relaxed;

use pumpkin_config::MAX_VIEW_DISTANCE;
use pumpkin_util::{
    PermissionLvl,
    permission::{Permission, PermissionDefault, PermissionRegistry},
    text::TextComponent,
};

use super::whitelist::kick_non_whitelisted_players;
use crate::command::{
    argument_builder::{ArgumentBuilder, argument, command, literal},
    argument_types::core::{
        bool::BoolArgumentType, integer::IntegerArgumentType, string::StringArgumentType,
    },
    context::command_context::CommandContext,
    node::{CommandExecutor, CommandExecutorResult, dispatcher::CommandDispatcher},
};
use crate::server::Server;

const DESCRIPTION: &str = "Shows or changes a server setting until the next restart.";
const PERMISSION: &str = "pumpkin:command.serversettings";

const ARG_VALUE: &str = "value";

/// The settings that operators can change. Those with a command of their own are not here, such as
/// the difficulty, and neither are those that are about safety, such as the online mode.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Setting {
    Motd,
    MaxPlayers,
    ViewDistance,
    SimulationDistance,
    SpawnProtection,
    AllowFlight,
    AcceptsTransfers,
    EnforceWhitelist,
}

impl Setting {
    const ALL: [Self; 8] = [
        Self::Motd,
        Self::MaxPlayers,
        Self::ViewDistance,
        Self::SimulationDistance,
        Self::SpawnProtection,
        Self::AllowFlight,
        Self::AcceptsTransfers,
        Self::EnforceWhitelist,
    ];

    /// As in the configuration file.
    const fn name(self) -> &'static str {
        match self {
            Self::Motd => "motd",
            Self::MaxPlayers => "max_players",
            Self::ViewDistance => "view_distance",
            Self::SimulationDistance => "simulation_distance",
            Self::SpawnProtection => "spawn_protection",
            Self::AllowFlight => "allow_flight",
            Self::AcceptsTransfers => "accepts_transfers",
            Self::EnforceWhitelist => "enforce_whitelist",
        }
    }

    fn value(self, server: &Server) -> String {
        let settings = &server.management_hub.settings;
        match self {
            Self::Motd => server.motd().to_string(),
            Self::MaxPlayers => server.max_players().to_string(),
            Self::ViewDistance => server.view_distance().to_string(),
            Self::SimulationDistance => server.simulation_distance().to_string(),
            Self::SpawnProtection => server.spawn_protection().to_string(),
            Self::AllowFlight => settings.allow_flight.load(Relaxed).to_string(),
            Self::AcceptsTransfers => server.accepts_transfers().to_string(),
            Self::EnforceWhitelist => server.enforces_whitelist().to_string(),
        }
    }
}

struct QueryExecutor(Setting);

impl CommandExecutor for QueryExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let value = self.0.value(context.server());
        let answer = TextComponent::text(format!("{} is {value}", self.0.name()));
        context.source.send_feedback(answer, false);
        Ok(1)
    }
}

struct SetExecutor(Setting);

impl CommandExecutor for SetExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let server = context.server();
        let settings = &server.management_hub.settings;
        let number = || IntegerArgumentType::get(context, ARG_VALUE).map(i32::cast_unsigned);
        let distance = || {
            let chunks = u8::try_from(number()?).unwrap_or(MAX_VIEW_DISTANCE);
            Ok(NonZero::new(chunks).unwrap_or(NonZero::<u8>::MIN))
        };
        let on = || BoolArgumentType::get(context, ARG_VALUE);
        match self.0 {
            Setting::Motd => server.set_motd(StringArgumentType::get(context, ARG_VALUE)?),
            Setting::MaxPlayers => server.set_max_players(number()?),
            Setting::ViewDistance => server.set_view_distance(distance()?),
            Setting::SimulationDistance => server.set_simulation_distance(distance()?),
            Setting::SpawnProtection => settings.spawn_protection_radius.store(number()?, Relaxed),
            Setting::AllowFlight => settings.allow_flight.store(on()?, Relaxed),
            Setting::AcceptsTransfers => settings.accept_transfers.store(on()?, Relaxed),
            Setting::EnforceWhitelist => {
                settings.enforce_allowlist.store(on()?, Relaxed);
                kick_non_whitelisted_players(server);
            }
        }
        let (name, value) = (self.0.name(), self.0.value(server));
        let answer = format!("{name} is now {value}, until the server restarts");
        let answer = TextComponent::text(answer);
        context.source.send_feedback(answer, true);
        Ok(1)
    }
}

pub fn register(dispatcher: &mut CommandDispatcher, registry: &PermissionRegistry) {
    registry.register_permission_or_panic(Permission::new(
        PERMISSION,
        DESCRIPTION,
        PermissionDefault::Op(PermissionLvl::Four),
    ));

    let mut settings = command("serversettings", DESCRIPTION).requires(PERMISSION);
    for setting in Setting::ALL {
        let name = literal(setting.name()).executes(QueryExecutor(setting));
        let set = SetExecutor(setting);
        settings = settings.then(match setting {
            Setting::Motd => {
                name.then(argument(ARG_VALUE, StringArgumentType::GreedyPhrase).executes(set))
            }
            Setting::MaxPlayers | Setting::SpawnProtection => {
                name.then(argument(ARG_VALUE, IntegerArgumentType::with_min(0)).executes(set))
            }
            Setting::ViewDistance | Setting::SimulationDistance => {
                let chunks = IntegerArgumentType::new(2, MAX_VIEW_DISTANCE.into());
                name.then(argument(ARG_VALUE, chunks).executes(set))
            }
            Setting::AllowFlight | Setting::AcceptsTransfers | Setting::EnforceWhitelist => {
                name.then(argument(ARG_VALUE, BoolArgumentType).executes(set))
            }
        });
    }
    dispatcher.register(settings);
}

#[cfg(test)]
mod tests {
    use crate::command::CommandSender;
    use crate::entity::ai::test_support::{java_sound_recipient, server};
    use pumpkin_data::dimension::Dimension;
    use pumpkin_util::PermissionLvl;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn only_full_operators_change_settings() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "Owner")?;
        let run = |level, line: &str| {
            player.permission_lvl.store(level);
            let source = CommandSender::Player(player.clone()).into_source(&server);
            let commands = server.command_dispatcher.load();
            commands.execute_input(line, &source).is_ok()
        };
        let before = server.max_players();
        assert!(!run(PermissionLvl::Zero, "serversettings max_players 5"));
        assert!(!run(PermissionLvl::Three, "serversettings max_players 5"));
        assert_eq!(server.max_players(), before);

        for line in [
            "motd Hello to all",
            "max_players 5",
            "view_distance 6",
            "simulation_distance 4",
            "spawn_protection 3",
            "allow_flight true",
            "accepts_transfers true",
            "enforce_whitelist true",
            "motd",
        ] {
            let line = format!("serversettings {line}");
            assert!(run(PermissionLvl::Four, &line), "{line}");
        }
        assert_eq!(server.motd().as_str(), "Hello to all");
        assert_eq!(server.max_players(), 5);
        assert_eq!(server.view_distance().get(), 6);
        assert_eq!(server.simulation_distance().get(), 4);
        assert_eq!(server.spawn_protection(), 3);
        assert!(server.accepts_transfers() && server.enforces_whitelist());

        for wrong in ["view_distance 1", "max_players -1", "online_mode false"] {
            let line = format!("serversettings {wrong}");
            assert!(!run(PermissionLvl::Four, &line), "{line}");
        }
        server.shutdown().await;
        Ok(())
    }
}
