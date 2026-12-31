//! What works on the character now: conditions, rest, Battle Instinct, party bonuses and potions.
//! Each window is one table; the server's names and values stay as the session reads them.
use super::*;
use crate::bevy_shell::game_ui::condition_icon::condition_art;
use oteryn_client_ui::{
    battle_instinct_status, condition_status, mechanics_status, party_effects, potion_durations,
    rest_status,
};
use std::time::Instant;

pub(super) static CONDITIONS: Window = Window {
    width: 320.,
    footer: &[0],
    model: |link, _, _| conditions(&link.condition_status_panel()),
    build: |body, page| {
        let rows = Rows {
            list: 0,
            columns: &[0., 90.],
            icon: 9.,
        };
        table_body(body, page, [180., 18.], rows);
    },
    adjust: None,
};

pub(super) static REST: Window = Window {
    width: 380.,
    footer: &[0],
    model: |link, _, _| {
        let panel = link.rest_status_panel();
        let ready = panel.selected && panel.error.is_none() && panel.snapshot.is_some();
        table(ready, &rest_status::panel_text(&panel))
    },
    build: |body, page| table_body(body, page, [130., 18.], plain(&[0., 90.])),
    adjust: None,
};

pub(super) static BATTLE_INSTINCT: Window = Window {
    width: 320.,
    footer: &[0],
    model: |link, _, _| {
        let panel = link.battle_instinct_status_panel();
        let ready = panel.selected && panel.error.is_none() && panel.snapshot.is_some();
        table(ready, &battle_instinct_status::panel_text(&panel))
    },
    build: |body, page| table_body(body, page, [58., 18.], plain(&[0., 110.])),
    adjust: None,
};

pub(super) static PARTY: Window = Window {
    width: 460.,
    footer: &[0],
    model: |link, _, _| {
        let panel = link.party_effects_panel();
        let ready = panel.selected && panel.error.is_none() && panel.snapshot.is_some();
        table(ready, &party_effects::panel_text(&panel))
    },
    build: |body, page| table_body(body, page, [220., 18.], plain(&[0., 220.])),
    adjust: None,
};

pub(super) static POTIONS: Window = Window {
    width: 360.,
    footer: &[0],
    model: |link, _, _| potions(link.potion_durations_panel(), Instant::now()),
    build: |body, page| {
        let rows = Rows {
            list: 0,
            columns: &[0., 70.],
            icon: 32.,
        };
        table_body(body, page, [182., 36.], rows);
    },
    adjust: None,
};

pub(super) static CHARACTER: Window = Window {
    width: 480.,
    footer: &[0],
    model: |link, _, _| {
        let mut panel = link.mechanics_status_panel();
        let error = panel.error.take();
        let ready = panel.selected && panel.snapshot.is_some();
        let text = mechanics_status::panel_text(&panel);
        // The first line only says that the server confirmed the rest.
        let text = with_death_ages(text, &panel);
        let shown = if ready { rest_of(&text) } else { &text };
        let mut model = table(ready, shown);
        if let Some(error) = error {
            model.status = if ready {
                lfmt!(
                    "{error}\r\nShowing last confirmed observation.\r\n",
                    error = error
                )
            } else {
                error.into()
            };
        }
        model
    },
    build: |body, page| table_body(body, page, [330., 18.], plain(&[0., 160.])),
    adjust: None,
};

/// The colour of a line that names the lines below it or stands alone.
const HEADING: Color = Color::srgb_u8(247, 215, 110);

fn rest_of(text: &str) -> &str {
    text.split_once('\n').map_or("", |(_, rest)| rest)
}

/// The deaths of the session's text with their age in words instead of seconds.
fn with_death_ages(mut text: String, panel: &mechanics_status::MechanicsStatusPanel) -> String {
    let deaths = panel
        .snapshot
        .iter()
        .flat_map(|status| status.deaths.iter().map(move |death| (status, death)));
    for (index, (status, death)) in deaths.enumerate() {
        let seconds = (status.observed_unix_ms - death.at_unix_ms) / 1000;
        let line = lfmt!("Death {} ({}s before observation)\r\n", index + 1, seconds);
        let words = format!(
            "{} {} ({})\r\n",
            local("Death", "Śmierć"),
            index + 1,
            age(seconds)
        );
        text = text.replacen(&line, &words, 1);
    }
    text
}

/// How long ago something was, in its largest whole unit.
fn age(seconds: i64) -> String {
    let (count, one, more) = match seconds {
        ..60 => return local("just now", "przed chwilą").into(),
        60..3_600 => (
            seconds / 60,
            local("minute ago", "minutę temu"),
            local("minutes ago", "min temu"),
        ),
        3_600..86_400 => (
            seconds / 3_600,
            local("hour ago", "godzinę temu"),
            local("hours ago", "godz. temu"),
        ),
        _ => (
            seconds / 86_400,
            local("day ago", "dzień temu"),
            local("days ago", "dni temu"),
        ),
    };
    format!("{count} {}", if count == 1 { one } else { more })
}

/// Each line of the session's text as a row; a value after the colon has its own column.
fn table(ready: bool, text: &str) -> Model {
    if !ready {
        return Model {
            status: text.into(),
            lists: vec![Vec::new()],
            ..default()
        };
    }
    let rows = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .enumerate()
        .map(|(at, line)| {
            let (cells, ink) = match line.split_once(": ") {
                Some((name, value)) => (vec![name.into(), value.into()], None),
                None => (vec![line.into()], Some(HEADING)),
            };
            Row {
                key: at.to_string(),
                cells,
                ink,
                ..default()
            }
        })
        .collect();
    Model {
        lists: vec![rows],
        ..default()
    }
}

fn conditions(panel: &condition_status::ConditionStatusPanel) -> Model {
    let snapshot = panel.snapshot.as_ref();
    let Some(status) = snapshot.filter(|_| panel.selected && panel.error.is_none()) else {
        return table(false, &condition_status::panel_text(panel));
    };
    if status.conditions.is_empty() {
        return table(false, tr!("No active conditions"));
    }
    let mut shown: Vec<_> = status
        .conditions
        .iter()
        .filter(|condition| !panel.hidden.contains(&condition.icon))
        .collect();
    if !panel.order.is_empty() {
        shown.sort_by_key(|condition| {
            panel
                .order
                .iter()
                .position(|icon| *icon == condition.icon)
                .unwrap_or(panel.order.len() + usize::from(condition.icon))
        });
    }
    let rows = shown.into_iter().map(|condition| {
        let (_, name) = condition_status::icon_label(condition.icon);
        Row {
            key: format!("{}.{}", condition.icon, condition.sub_id),
            picture: Some(Picture::Art(
                condition_art(condition.icon),
                name.get(..2).unwrap_or(name),
            )),
            cells: vec![name.into(), remaining(condition.remaining_ms)],
            ..default()
        }
    });
    Model {
        lists: vec![rows.collect()],
        ..default()
    }
}

/// Seconds below a minute, else minutes and seconds, and hours before them when there are any.
fn remaining(milliseconds: i64) -> String {
    if milliseconds == -1 {
        return tr!("Permanent").into();
    }
    let seconds = u64::try_from(milliseconds).unwrap_or(0).div_ceil(1000);
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    if seconds < 60 {
        format!("{seconds}s")
    } else if hours == 0 {
        format!("{minutes:02}:{:02}", seconds % 60)
    } else {
        format!("{hours}:{minutes:02}:{:02}", seconds % 60)
    }
}

fn potions(mut panel: potion_durations::PotionDurationsPanel, now: Instant) -> Model {
    let error = panel.error.take();
    let text = potion_durations::panel_text_at(&panel, now);
    let elapsed = panel.received_at.map_or(0, |at| {
        u64::try_from(now.saturating_duration_since(at).as_millis()).unwrap_or(u64::MAX)
    });
    // The text has one line for each effect that still runs, in the order of the server.
    let rows: Vec<Row> = panel
        .snapshot
        .iter()
        .filter(|_| panel.selected)
        .flat_map(|snapshot| &snapshot.active)
        .filter(|effect| effect.remaining_ms > elapsed)
        .zip(text.lines())
        .map(|(effect, line)| {
            let (name, left) = line.split_once(": ").unwrap_or((line, ""));
            Row {
                key: format!("{}.{}", effect.source, effect.item_id),
                // An experience boost is no item.
                picture: Some(if effect.item_id == 0 {
                    Picture::None
                } else {
                    Picture::item_key(&format!("oteryn:item.tibia.i{}", effect.item_id), 1)
                }),
                cells: vec![name.into(), left.into()],
                ..default()
            }
        })
        .collect();
    let mut status: Vec<&str> = error.into_iter().collect();
    if rows.is_empty() && (panel.snapshot.is_some() || error.is_none()) {
        status.push(&text);
    }
    Model {
        status: status.join("\n"),
        lists: vec![rows],
        ..default()
    }
}

fn plain(columns: &'static [f32]) -> Rows {
    Rows {
        list: 0,
        columns,
        icon: 0.,
    }
}

/// The table in a box of this height with rows of this height, and the session's answer.
fn table_body(body: &mut Body, page: Entity, [height, row]: [f32; 2], rows: Rows) {
    body.list(page, height, Cells::Rows(row), rows);
    body.status(page, 28.);
}

#[cfg(test)]
#[test]
fn a_condition_counts_in_seconds_minutes_and_hours() {
    for (milliseconds, text) in [
        (-1, "Permanent"),
        (4_001, "5s"),
        (60_000, "01:00"),
        (3_661_000, "1:01:01"),
    ] {
        assert_eq!(remaining(milliseconds), text);
    }
}

#[cfg(test)]
#[test]
fn a_line_with_a_value_has_two_columns_and_a_title_one() {
    let model = table(true, "Friend\r\nHaste: 4s\r\n\r\nMantra: +50\r\n");
    let cells: Vec<_> = model.lists[0].iter().map(|row| row.cells.clone()).collect();
    assert_eq!(
        cells,
        [vec!["Friend"], vec!["Haste", "4s"], vec!["Mantra", "+50"]]
    );
    assert!(model.status.is_empty());
}
