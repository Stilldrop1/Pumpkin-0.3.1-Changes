#[allow(clippy::wildcard_imports)]
use super::*;
use crate::plugin::api::events::server::tab_complete::TabCompleteEvent;
use pumpkin_command::context::string_range::StringRange;
use pumpkin_command::suggestion::Suggestion;

impl JavaClient {
    pub fn handle_command_suggestion(
        &self,
        player: &Arc<Player>,
        packet: &SCommandSuggestion<'_>,
        server: &Arc<Server>,
    ) {
        let cmd = packet.command.strip_prefix('/').unwrap_or(packet.command);
        let offset = packet.command.len() - cmd.len();

        let suggestions = server
            .command_dispatcher
            .load()
            .suggest_with_range(cmd, &player.get_command_source(server));
        let range = suggestions.range;
        let matches = asked_plugins(server, packet.command, suggestions.suggestions)
            .into_iter()
            .map(|suggestion| {
                CommandSuggestion::new(suggestion.text.cached_text().clone(), suggestion.tooltip)
            })
            .collect();

        let response = CCommandSuggestions::new(
            packet.id,
            // Command blocks can omit the slash. Client ranges count UTF-16 units.
            ((cmd[..range.start].encode_utf16().count() + offset) as i32).into(),
            (cmd[range.start..range.end].encode_utf16().count() as i32).into(),
            matches,
        );

        player.try_send_client_packet(&response);
    }
}

/// Lets plugins change what a player can complete, or leave nothing of it.
fn asked_plugins(server: &Arc<Server>, buffer: &str, offered: Vec<Suggestion>) -> Vec<Suggestion> {
    if !server.plugin_manager.has_handlers::<TabCompleteEvent>() {
        return offered;
    }
    let texts = offered.iter().map(Suggestion::text_as_string).collect();
    let event = TabCompleteEvent::new(buffer.to_owned(), texts);
    let event = server.plugin_manager.fire_blocking(server, event);
    if event.cancelled {
        return Vec::new();
    }
    let known = |text: &String| {
        offered
            .iter()
            .find(|known| known.text.cached_text() == text)
    };
    let texts = event.completions.into_iter();
    texts
        .map(|text| {
            known(&text).cloned().unwrap_or_else(|| {
                let range = StringRange::at(0);
                Suggestion::without_tooltip(range, text)
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::ai::test_support;
    use crate::plugin::{EventPriority, EventRwHandler};
    use futures::future::BoxFuture;

    struct Completer;

    impl EventRwHandler<TabCompleteEvent> for Completer {
        fn handle<'a>(
            &'a self,
            _: &'a Arc<Server>,
            event: &'a mut TabCompleteEvent,
        ) -> BoxFuture<'a, ()> {
            event.cancelled = event.buffer == "/secret";
            event.completions.retain(|text| text != "stop");
            event.completions.push("warp".to_owned());
            Box::pin(std::future::ready(()))
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn plugins_change_completions() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let offered = ["stop", "say"];
        let offered = offered.map(|text| Suggestion::without_tooltip(StringRange::at(0), text));
        let after = |buffer| {
            let after = asked_plugins(&server, buffer, offered.to_vec());
            after
                .iter()
                .map(Suggestion::text_as_string)
                .collect::<Vec<_>>()
        };
        assert_eq!(after("/s"), ["stop", "say"]);
        server
            .plugin_manager
            .register_blocking::<TabCompleteEvent, _>(
                Arc::new(Completer),
                EventPriority::Normal,
                None,
            );
        assert_eq!(after("/s"), ["say", "warp"]);
        assert!(after("/secret").is_empty());
        Ok(())
    }
}
