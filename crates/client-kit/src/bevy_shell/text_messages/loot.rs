//! Per-item loot values use the same confirmed catalogue and chosen prices as the analyser.
use super::*;

#[derive(Default)]
pub struct Display {
    scope: Option<(u64, u64)>,
    receipt: u64,
    last_query: Option<Duration>,
    dismissals: u64,
    fallback_after: Duration,
    expires: Duration,
    report: String,
    heading: String,
    rendered: Vec<(String, u64)>,
}

/// The words of an item name without number and count: "3 gold coins" and "3 × gold coin" are one.
fn stem(name: &str) -> String {
    name.split_whitespace()
        .filter(|word| *word != "×" && !matches!(*word, "a" | "an") && word.parse::<u32>().is_err())
        .map(|word| {
            word.trim_end_matches('.')
                .trim_end_matches('s')
                .to_lowercase()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The report of the server cut into its items, each at its value. `None` leaves the line plain:
/// no item of it has a known value worth a colour.
fn priced(report: &str, values: &[(String, u64)]) -> Option<(String, Vec<(String, u64)>)> {
    let (source, items) = report.split_once(": ")?;
    let parts: Vec<_> = items
        .split(", ")
        .map(|item| {
            let worth = values
                .iter()
                .find(|(name, _)| stem(name) == stem(item))
                .map_or(0, |(_, worth)| *worth);
            (item.to_owned(), worth)
        })
        .collect();
    parts
        .iter()
        .any(|(_, worth)| colour(*worth) != colour(0))
        .then(|| (format!("{source}: "), parts))
}

/// The colour of a value (`getColorForValue`).
pub fn colour(value: u64) -> Color {
    let rgb = match value {
        1_000_000.. => [255, 255, 0],
        100_000.. => [170, 85, 255],
        10_000.. => [159, 157, 253],
        1_000.. => [0, 235, 0],
        50.. => [170; 3],
        _ => [255; 3],
    };
    Color::srgb_u8(rgb[0], rgb[1], rgb[2])
}

pub fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    clock: Res<Time<Real>>,
    messages: Res<ScreenMessages>,
    mut state: Local<Display>,
    mut areas: Query<(Entity, &ScreenArea, &mut Text, &TextFont)>,
) {
    let mut values = Vec::new();
    let mut reported = false;
    let mut report = String::new();
    let mut heading = format!("{}: ", oteryn_client_ui::localization::tr("Loot"));
    if let Some(play) = &owner.play {
        let (_, _, dismissals, namespace) = play.view.screen_message_controls();
        let scope = Some((owner.generation(), namespace));
        let receipt = play.link.loot_receipt();
        if state.scope != scope {
            state.dismissals = dismissals;
            state.expires = Duration::ZERO;
            state.receipt = if state
                .scope
                .is_some_and(|(generation, _)| generation == owner.generation())
            {
                receipt
            } else {
                0
            };
            state.scope = scope;
        }
        if receipt != state.receipt {
            state.receipt = receipt;
            state.last_query = None;
            // Inventory facts and the named report may arrive on separate ticks.
            // Start the lookup now, but give the report priority before painting.
            state.fallback_after = clock.elapsed().saturating_add(Duration::from_millis(350));
            let message = play.link.loot_values();
            let length = message
                .iter()
                .map(|(text, _)| text.len() + 2)
                .sum::<usize>();
            state.expires = clock
                .elapsed()
                .saturating_add(Duration::from_millis((length as u64 * 50).max(4000)));
        }
        if state.dismissals != dismissals {
            state.dismissals = dismissals;
            state.expires = Duration::ZERO;
        }
        let enabled = owner.settings.preferences.game_window.messages
            && owner.settings.preferences.game_window.loot_messages;
        if let Some(message) = messages.visible(Area::Loot, clock.elapsed()) {
            // The catalogue can resolve later than the report. Never let a delayed
            // value query replace the confirmed line or resurrect it after expiry.
            state.expires = Duration::ZERO;
            if enabled {
                reported = true;
                match priced(&message.text, &play.link.loot_values()) {
                    Some((source, parts)) => (heading, values) = (source, parts),
                    None => report.clone_from(&message.text),
                }
            }
        }
        let show_loot = enabled && clock.elapsed() < state.expires;
        if state
            .last_query
            .is_none_or(|last| clock.elapsed().saturating_sub(last) >= Duration::from_millis(500))
        {
            // Tracked drops still need their values with the analyser closed and loot text off.
            if show_loot || reported {
                play.link.analyser_resolve_items();
            } else {
                play.link.analyser_resolve_pending_drops();
            }
            state.last_query = Some(clock.elapsed());
        }
        if show_loot && clock.elapsed() >= state.fallback_after {
            values = play.link.loot_values();
        }
    } else {
        state.scope = None;
        state.expires = Duration::ZERO;
    }
    if report == state.report && values == state.rendered && heading == state.heading {
        return;
    }
    for (entity, area, mut text, font) in &mut areas {
        if area.0 != Area::Loot {
            continue;
        }
        commands.entity(entity).despawn_children();
        text.0 = if values.is_empty() {
            report.clone()
        } else {
            heading.clone()
        };
        for (index, (name, price)) in values.iter().enumerate() {
            let prefix = if index == 0 { "" } else { ", " };
            let span = commands
                .spawn((
                    TextSpan::new(format!("{prefix}{name}")),
                    font.clone(),
                    TextColor(colour(*price)),
                ))
                .id();
            commands.entity(entity).add_child(span);
        }
    }
    state.report = report;
    state.heading = heading;
    state.rendered = values;
}
