use std::{
    io::{self, Write},
    ops::Range,
};

use pumpkin_config::logging::LoggingConfig;
use pumpkin_core::BUILD_MARK;
use pumpkin_core::{FILE_ONLY_TARGET, GIT_HASH, GIT_HASH_FULL};
use pumpkin_data::packet::CURRENT_MC_VERSION;
use pumpkin_util::text::{
    TextComponent,
    click::ClickEvent,
    color::{Color, NamedColor, RGBColor},
};
use pumpkin_world::{CURRENT_BEDROCK_MC_PROTOCOL, CURRENT_BEDROCK_MC_VERSION};
use terminal_size::{Width, terminal_size};
use tracing::{Level, enabled, info, warn};

use crate::dedicated_server::{
    CARGO_PKG_VERSION, DEVELOPMENT_NOTICE, DISCORD_URL, DONATE_URL, ISSUES_URL,
};

/// Truecolor half-block art, every line padded to the same width.
const ART: &str = include_str!("banner.ans");
/// Columns the art takes up, including the space in front of it.
const ART_WIDTH: usize = 31;
/// Columns of the longest info line, the issues link.
const INFO_WIDTH: usize = "Issues   ".len() + ISSUES_URL.len();
/// Narrowest column the info is wrapped into before it moves below the art.
const MIN_INFO_WIDTH: usize = 24;
const MIN_GAP: usize = 2;
const MAX_GAP: usize = 6;
const ORANGE: RGBColor = RGBColor::new(255, 135, 20);

/// A piece of an info line with one style. The text is ASCII, so bytes are columns.
struct Span {
    text: String,
    color: Option<Color>,
    url: Option<String>,
    underlined: bool,
}

impl Span {
    fn plain(text: &str) -> Self {
        Self {
            text: text.to_string(),
            color: None,
            url: None,
            underlined: false,
        }
    }

    fn colored(text: &str, color: NamedColor) -> Self {
        Self {
            color: Some(Color::Named(color)),
            ..Self::plain(text)
        }
    }

    fn link(text: &str, url: &str) -> Self {
        Self {
            url: Some(url.to_string()),
            ..Self::plain(text)
        }
    }
}

/// Prints the banner if the console can show it, and returns whether it did.
pub fn try_print(config: &LoggingConfig) -> bool {
    let width = terminal_size().map_or(INFO_WIDTH + 1, |(Width(width), _)| width.into());
    let show = is_wanted(config, width)
        && enabled!(Level::INFO)
        && colored::control::SHOULD_COLORIZE.should_colorize();
    if show {
        print(&mut io::stdout().lock(), width);
        for spans in info_lines().iter().filter(|spans| !spans.is_empty()) {
            let text = plain_text(spans);
            if text == DEVELOPMENT_NOTICE {
                warn!(target: FILE_ONLY_TARGET, "{text}");
            } else {
                info!(target: FILE_ONLY_TARGET, "{text}");
            }
        }
    }
    show
}

/// The art is unreadable without colors or when its lines wrap.
const fn is_wanted(config: &LoggingConfig, width: usize) -> bool {
    config.enabled && config.banner && config.color && width >= ART_WIDTH
}

fn print(stdout: &mut impl Write, width: usize) {
    let _ = writeln!(stdout);
    if width >= ART_WIDTH + MIN_GAP + MIN_INFO_WIDTH {
        let gap = width
            .saturating_sub(ART_WIDTH + INFO_WIDTH)
            .clamp(MIN_GAP, MAX_GAP);
        let info = wrapped_info(width - ART_WIDTH - gap);
        let art: Vec<&str> = ART.lines().collect();
        let first_row = art.len().saturating_sub(info.len()) / 2;
        for row in 0..art.len().max(info.len()) {
            let text = row
                .checked_sub(first_row)
                .and_then(|row| info.get(row))
                .map_or("", String::as_str);
            let _ = match art.get(row) {
                Some(art) => writeln!(stdout, " {art}{:gap$}{text}", ""),
                None => writeln!(stdout, "{:indent$}{text}", "", indent = ART_WIDTH + gap),
            };
        }
    } else {
        for art in ART.lines() {
            let _ = writeln!(stdout, " {art}");
        }
        let _ = writeln!(stdout);
        for text in wrapped_info(width - 1) {
            let _ = writeln!(stdout, " {text}");
        }
    }
    let _ = writeln!(stdout);
}

fn wrapped_info(width: usize) -> Vec<String> {
    info_lines()
        .iter()
        .flat_map(|spans| {
            let text = plain_text(spans);
            wrap(&text, width)
                .into_iter()
                .map(|range| render(spans, &range))
        })
        .collect()
}

fn plain_text(spans: &[Span]) -> String {
    spans.iter().map(|span| span.text.as_str()).collect()
}

/// Splits a line at spaces, or after a slash when a link is too long on its own.
fn wrap(text: &str, width: usize) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    let mut start = 0;
    while text.len() - start > width {
        let rest = &text[start..];
        let end = start
            + rest[..=width]
                .rfind(' ')
                .or_else(|| rest[..width].rfind('/').map(|slash| slash + 1))
                .unwrap_or(width);
        lines.push(start..start + text[start..end].trim_end().len());
        start = text.len() - text[end..].trim_start().len();
    }
    lines.push(start..text.len());
    lines
}

/// Styles the part of a line inside `range`.
fn render(spans: &[Span], range: &Range<usize>) -> String {
    let mut line = String::new();
    let mut offset = 0;
    for span in spans {
        let start = range.start.max(offset) - offset;
        let end = range.end.saturating_sub(offset).min(span.text.len());
        offset += span.text.len();
        if start >= end {
            continue;
        }
        let mut text = TextComponent::text(span.text[start..end].to_string());
        if let Some(color) = span.color {
            text = text.color(color);
        }
        if span.underlined {
            text = text.underlined();
        }
        if let Some(url) = &span.url {
            text = text.click_event(ClickEvent::OpenUrl {
                url: url.clone().into(),
            });
        }
        line.push_str(&text.to_pretty_console());
    }
    line
}

fn info_lines() -> [Vec<Span>; 10] {
    let version = |name, color, version: &str, protocol: String| {
        vec![
            Span::colored(name, color),
            Span::colored(version, NamedColor::Green),
            Span::plain(" (Protocol "),
            Span::colored(&protocol, NamedColor::DarkBlue),
            Span::plain(")"),
        ]
    };
    let link = |name, color, url| vec![Span::colored(name, color), Span::link(url, url)];

    [
        vec![
            Span {
                color: Some(Color::Rgb(ORANGE)),
                ..Span::plain("Pumpkin")
            },
            Span::plain(" v"),
            Span::colored(
                &format!("{CARGO_PKG_VERSION} {BUILD_MARK}"),
                NamedColor::Green,
            ),
            Span::plain(" ("),
            Span {
                color: Some(Color::Named(NamedColor::Blue)),
                underlined: true,
                ..Span::link(
                    GIT_HASH,
                    &format!("https://github.com/Pumpkin-MC/Pumpkin/commit/{GIT_HASH_FULL}"),
                )
            },
            Span::plain(")"),
        ],
        Vec::new(),
        version(
            "Java    ",
            NamedColor::Yellow,
            &CURRENT_MC_VERSION.to_string(),
            CURRENT_MC_VERSION.protocol_version().to_string(),
        ),
        version(
            "Bedrock ",
            NamedColor::Gold,
            CURRENT_BEDROCK_MC_VERSION,
            CURRENT_BEDROCK_MC_PROTOCOL.to_string(),
        ),
        Vec::new(),
        vec![Span::colored(DEVELOPMENT_NOTICE, NamedColor::DarkRed)],
        Vec::new(),
        link("Issues   ", NamedColor::DarkAqua, ISSUES_URL),
        link("Discord  ", NamedColor::DarkBlue, DISCORD_URL),
        link("Donate   ", NamedColor::DarkPurple, DONATE_URL),
    ]
}

#[cfg(test)]
mod tests {
    use super::{
        ART, ART_WIDTH, INFO_WIDTH, MIN_GAP, MIN_INFO_WIDTH, info_lines, is_wanted, plain_text,
        print, wrap,
    };
    use pumpkin_config::logging::LoggingConfig;

    /// What someone sees: the text without colors and links.
    fn visible(text: &str) -> String {
        let mut seen = String::new();
        let mut rest = text;
        while let Some((before, code)) = rest.split_once('\u{1b}') {
            seen.push_str(before);
            // A color ends with a letter, and a link with a bell or a backslash.
            let end = if code.starts_with(']') {
                code.find(['\u{7}', '\\'])
            } else {
                code.find(|letter: char| letter.is_ascii_alphabetic())
            };
            rest = end.map_or("", |end| &code[end + 1..]);
        }
        seen + rest
    }

    #[test]
    fn the_banner_fits_wide_and_narrow_windows() -> Result<(), Box<dyn std::error::Error>> {
        let side_by_side = ART_WIDTH + MIN_GAP + MIN_INFO_WIDTH;
        for width in ART_WIDTH..=200 {
            let mut out = Vec::new();
            print(&mut out, width);
            let text = visible(&String::from_utf8(out)?);
            let lines: Vec<&str> = text.lines().collect();
            for line in &lines {
                assert!(line.chars().count() <= width, "{width}: {line}");
            }
            let first = lines.iter().position(|line| line.contains("Pumpkin"));
            let first = first.ok_or("no info")?;
            // Next to the art, or below it.
            let art = ART.lines().count();
            assert_eq!(first > art, width < side_by_side, "{width}: {first}");
            for word in ["Java", "Bedrock", "Issues", "Discord", "Donate"] {
                assert!(text.contains(word), "{width}: {word}");
            }
        }
        Ok(())
    }

    #[test]
    fn the_banner_can_be_switched_off() {
        let on = LoggingConfig::default();
        assert!(is_wanted(&on, 120) && is_wanted(&on, ART_WIDTH));
        assert!(!is_wanted(&on, ART_WIDTH - 1));
        let off = |change: fn(&mut LoggingConfig)| {
            let mut config = LoggingConfig::default();
            change(&mut config);
            !is_wanted(&config, 120)
        };
        assert!(off(|config| config.banner = false));
        assert!(off(|config| config.color = false));
        assert!(off(|config| config.enabled = false));
    }

    #[test]
    fn wrapped_info_fits_and_keeps_all_text() {
        for width in MIN_INFO_WIDTH..=INFO_WIDTH {
            for spans in info_lines() {
                let text = plain_text(&spans);
                let lines: Vec<&str> = wrap(&text, width).into_iter().map(|r| &text[r]).collect();
                assert!(lines.iter().all(|line| line.len() <= width), "{lines:?}");
                assert_eq!(lines.concat().replace(' ', ""), text.replace(' ', ""));
            }
        }
    }
}
