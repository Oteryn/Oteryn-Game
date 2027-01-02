//! What the tracker reads: one row per bounty, weekly and prey task, as OTClient's Kill Tracker.
use super::{Destination, duration};
use crate::bevy_shell::{
    game_ui::{
        parts::{self, HoverText, LocalPicture, Picture},
        species::race_name,
    },
    gameplay_dialogs::popup::context_caption as words,
    ui::{Skins, sheet},
};
use bevy::{prelude::*, text::LineHeight};
use oteryn_client_ui::{localization::tr, prey, task_board};
use oteryn_client_ui_bevy as source;
use std::{collections::BTreeMap, time::Duration};

/// The time of a fresh prey, which fills its bar.
const HUNT: u64 = 7200;
const NOBODY: LocalPicture = LocalPicture::whole("images/prey-noprey-small.png", 18, 18);
const ANY_CREATURE: LocalPicture =
    LocalPicture::whole("images/taskboard/icon-arbitrarymonster64x64.png", 64, 64);

/// The colour of a bar; `parts::progress` takes the picture of Tibia's bar that is nearest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tint {
    Active,
    Complete,
    Time,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub value: u64,
    pub max: u64,
    pub text: String,
    pub tint: Tint,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub picture: Picture,
    pub title: String,
    pub bar: Option<Bar>,
    pub hover: String,
    /// What a click opens; the other rows open the Task Board with the whole tracker.
    pub kind: Option<Destination>,
}
impl Row {
    fn line(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            ..default()
        }
    }
}
/// A row of the tracker; it stays while its content changes.
#[derive(Component)]
pub struct TaskRow;

fn count(current: u32, required: u32, done: bool) -> Option<Bar> {
    Some(Bar {
        value: current.into(),
        max: required.into(),
        text: format!("{current}/{required}"),
        tint: if done { Tint::Complete } else { Tint::Active },
    })
}
fn kills(format: &str, name: &str, current: u32, required: u32) -> String {
    format
        .replace("{now}", &current.to_string())
        .replace("{all}", &required.to_string())
        .replace("{name}", name)
}
/// OTClient's words for an empty slot.
fn inactive(hover: &str) -> Row {
    Row {
        picture: Picture::Local(NOBODY, Box::default()),
        title: words("Inactive", "Nieaktywne").into(),
        hover: hover.into(),
        ..default()
    }
}

fn bounty(rows: &mut Vec<Row>, bounty: &task_board::task_board::full::Bounty) {
    let chosen = usize::from(bounty.selected).checked_sub(1);
    let offer = chosen.and_then(|chosen| {
        let offered = bounty.offers.get(chosen);
        bounty.active.as_ref().or(offered)
    });
    let Some(offer) = offer else {
        rows.push(inactive(words(
            "No active Bounty Task.\n\nClick to open the Bounty Task panel.",
            "Brak aktywnego zlecenia.\n\nKliknij, aby otworzyć zlecenia.",
        )));
        return;
    };
    let name = race_name(&offer.race);
    let done = bounty.current >= offer.required;
    let format = if done {
        words(
            "Bounty Task: {name}\nProgress: {now}/{all} kills\nCompleted! Click to claim your reward.",
            "Zlecenie: {name}\nPostęp: {now}/{all} zabitych\nUkończone! Kliknij, aby odebrać nagrodę.",
        )
    } else {
        words(
            "Bounty Task: {name}\nProgress: {now}/{all} kills\n\nClick to open the Bounty Task panel.",
            "Zlecenie: {name}\nPostęp: {now}/{all} zabitych\n\nKliknij, aby otworzyć zlecenia.",
        )
    };
    let reward = lfmt!(
        "{} · {} XP · {} points · {} dust",
        tr(task_board::rarity_name(offer.grade)),
        offer.experience,
        offer.points,
        offer.dust
    );
    let hover = kills(format, &name, bounty.current, offer.required);
    rows.push(Row {
        picture: Picture::Creature(offer.race.clone()),
        title: name,
        bar: count(bounty.current, offer.required, done),
        hover: format!("{hover}\n\n{reward}"),
        kind: None,
    });
}

fn weekly(
    rows: &mut Vec<Row>,
    reply: &task_board::task_board::full::Reply,
    names: &BTreeMap<u32, String>,
) {
    let weekly = &reply.weekly;
    if !weekly.started {
        return;
    }
    let week = lfmt!("Weekly · week {} · x{}", reply.period, weekly.multiplier);
    let points = lfmt!(
        "{} points · {} soulseals",
        weekly.pending_points,
        weekly.pending_soulseals
    );
    let experience = lfmt!(
        "Kill XP {} · Delivery XP {}",
        weekly.kill_experience,
        weekly.delivery_experience
    );
    rows.push(Row {
        hover: format!("{week}\n{points}\n{experience}"),
        kind: Some(Destination::Weekly),
        ..Row::line(words("Weekly Tasks", "Zadania tygodniowe"))
    });
    let running = words(
        "Weekly Task: {name}\nProgress: {now}/{all} kills",
        "Zadanie tygodniowe: {name}\nPostęp: {now}/{all} zabitych",
    );
    let completed = words("Completed!", "Ukończone!");
    for task in &weekly.kills {
        let (name, picture) = if task.race.is_empty() {
            let any = Picture::Local(ANY_CREATURE, Box::new(Picture::Unknown));
            (words("Any Creature", "Dowolny potwór").to_owned(), any)
        } else {
            let picture = Picture::Creature(task.race.clone());
            (race_name(&task.race), picture)
        };
        let done = task.current >= task.required;
        let mut hover = kills(running, &name, task.current, task.required);
        if done {
            hover = format!("{hover}\n{completed}");
        }
        rows.push(Row {
            picture,
            title: name,
            bar: count(task.current, task.required, done),
            hover,
            kind: Some(Destination::Weekly),
        });
    }
    let carried = words(
        "Weekly Task: {name}\nProgress: {now}/{all} items",
        "Zadanie tygodniowe: {name}\nPostęp: {now}/{all} przedmiotów",
    );
    for task in &weekly.deliveries {
        let name = (names.get(&task.item).cloned()).unwrap_or_else(|| lfmt!("Item {}", task.item));
        let appearance = crate::play::PlayLink::definition_appearance(task.item);
        let mut hover = kills(carried, &name, task.current, task.required);
        if task.delivered {
            hover = format!("{hover}\n{completed}");
        }
        rows.push(Row {
            picture: appearance.map_or(Picture::Unknown, |appearance| Picture::Item {
                appearance,
                count: 1,
            }),
            title: name,
            bar: count(task.current, task.required, task.delivered),
            hover,
            kind: Some(Destination::Weekly),
        });
    }
}

fn hunted(rows: &mut Vec<Row>, reply: &prey::prey::Reply, server_time: Option<Duration>) {
    rows.push(Row {
        kind: Some(Destination::Prey),
        ..Row::line(words("Prey", "Ofiary"))
    });
    let before = rows.len();
    for slot in &reply.slots {
        if slot.state != 2 || slot.selected.is_empty() {
            continue;
        }
        let seconds = u64::from(slot.hunting_seconds);
        let time = format!("{:02}:{:02}", seconds / 3600, seconds / 60 % 60);
        let name = race_name(&slot.selected);
        let bonus = super::super::prey::bonus_name(slot.bonus);
        let mut hover = format!(
            "{}\n{bonus} +{}%",
            words(
                "Creature: {name}\nDuration: {time}",
                "Potwór: {name}\nCzas: {time}"
            )
            .replace("{name}", &name)
            .replace("{time}", &time),
            slot.percent
        );
        if let Some(remaining) =
            super::super::prey::reroll_remaining(slot.free_reroll_at, server_time)
            && !remaining.is_zero()
        {
            let seconds = remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0);
            hover = format!("{hover}\n{}", lfmt!("Free reroll in {}", duration(seconds)));
        }
        rows.push(Row {
            picture: Picture::Creature(slot.selected.clone()),
            title: name,
            bar: Some(Bar {
                value: seconds,
                max: HUNT,
                text: time,
                tint: Tint::Time,
            }),
            hover: format!(
                "{hover}\n\n{}",
                words(
                    "Click in this window to open the prey dialog.",
                    "Kliknij, aby otworzyć ofiary."
                )
            ),
            kind: Some(Destination::Prey),
        });
    }
    if rows.len() == before {
        rows.push(Row {
            kind: Some(Destination::Prey),
            ..inactive(tr!("No active Prey"))
        });
    }
}

/// Every row in the order of the tracker.
pub fn content(
    board: &task_board::TaskBoardPanel,
    prey: &prey::PreyPanel,
    names: &BTreeMap<u32, String>,
    server_time: Option<Duration>,
) -> Vec<Row> {
    let mut rows = Vec::new();
    if !board.selected {
        rows.push(Row::line(tr!("Task Board unavailable in this session")));
    } else if let Some(reply) = &board.weekly {
        bounty(&mut rows, &reply.bounty);
        weekly(&mut rows, reply, names);
    } else {
        rows.push(Row::line(tr!("Loading tasks…")));
    }
    if !prey.selected {
        rows.push(Row::line(tr!("Prey unavailable in this session")));
    } else if let Some(reply) = &prey.confirmed {
        hunted(&mut rows, reply, server_time);
    } else {
        rows.push(Row::line(tr!("Loading Prey…")));
    }
    // The tracker asks by itself every few seconds; a line for that would move the whole sidebar.
    if let Some(feedback) = board.feedback().filter(|_| !board.pending || board.quiet) {
        rows.push(Row::line(tr(feedback)));
    }
    if let Some(feedback) = prey.feedback {
        rows.push(Row::line(tr(feedback)));
    }
    rows
}

/// Draws the parts of a row: the picture at the left, the name and the bar beside it.
pub(super) fn fill(commands: &mut Commands, skins: &Skins, entity: Entity, row: &Row) {
    commands.entity(entity).despawn_children();
    if row.picture != Picture::None {
        let place = commands
            .spawn((
                sheet::named("task_tracker.row.picture"),
                Pickable::IGNORE,
                ChildOf(entity),
            ))
            .id();
        let size = if matches!(&row.picture, Picture::Local(picture, _) if *picture == NOBODY) {
            18.
        } else {
            26.
        };
        parts::picture(commands, skins, place, &row.picture, size);
    }
    let column = commands
        .spawn((
            sheet::named("task_tracker.row.texts"),
            Pickable::IGNORE,
            ChildOf(entity),
        ))
        .id();
    commands
        .spawn(source::text(
            &row.title,
            source::font(skins.font.clone(), false),
        ))
        .try_insert((
            TextLayout::default(),
            // Keep the 11 px face's original 13 px leading, including wrapped
            // lines when the live editor changes the font size.
            LineHeight::RelativeToFont(13. / 11.),
            sheet::named("task_tracker.text"),
            ChildOf(column),
        ));
    if let Some(bar) = &row.bar {
        let color = match bar.tint {
            Tint::Active => Color::srgb(1., 0.5, 0.1),
            Tint::Complete => Color::srgb(0.1, 1., 0.1),
            Tint::Time => Color::srgb_u8(212, 164, 58),
        };
        parts::progress(
            commands,
            skins,
            column,
            (bar.value, bar.max),
            &bar.text,
            color,
        );
    }
}

/// Brings the rows under `parent` to what they shall read; one that reads the same stays as it is.
pub(super) fn show(
    commands: &mut Commands,
    skins: &Skins,
    (parent, generation): (Entity, u64),
    drawn: &mut Vec<(Entity, Row)>,
    rows: Vec<Row>,
) {
    for (entity, _) in drawn.drain(rows.len().min(drawn.len())..) {
        commands.entity(entity).try_despawn();
    }
    for (index, row) in rows.into_iter().enumerate() {
        let Some((entity, before)) = drawn.get_mut(index) else {
            let entity = commands
                .spawn((TaskRow, sheet::named("task_tracker.row"), ChildOf(parent)))
                .observe(super::control)
                .id();
            fill(commands, skins, entity, &row);
            describe(commands, entity, generation, &row);
            drawn.push((entity, row));
            continue;
        };
        if *before == row {
            continue;
        }
        if (&before.picture, &before.title, &before.bar) != (&row.picture, &row.title, &row.bar) {
            fill(commands, skins, *entity, &row);
        }
        describe(commands, *entity, generation, &row);
        *before = row;
    }
}
/// The hover text of a row and what a click on it opens.
fn describe(commands: &mut Commands, entity: Entity, generation: u64, row: &Row) {
    let mut entity = commands.entity(entity);
    if row.hover.is_empty() {
        entity.try_remove::<HoverText>();
    } else {
        entity.try_insert(HoverText(row.hover.clone()));
    }
    if let Some(kind) = row.kind {
        entity.try_insert((
            super::TrackerControl { generation, kind },
            bevy::ui_widgets::Button,
        ));
    } else {
        entity.try_remove::<(super::TrackerControl, bevy::ui_widgets::Button)>();
    }
}
