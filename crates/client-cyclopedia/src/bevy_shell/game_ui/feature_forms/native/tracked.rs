//! The creatures and bosses whose kills the character follows. The followed ones come first with
//! their kills; every other one can be picked to be followed too.
use super::*;
use crate::bevy_shell::game_ui::{bestiary::model::title, species};
use oteryn_client_ui::{cyclopedia_tracker::tracker_rows, task_board::creature_name};
use std::collections::BTreeSet;

pub(super) static WINDOW: Window = Window {
    width: 380.,
    footer: &[2],
    model,
    build,
    adjust: None,
};

fn model(link: &PlayLink, view: &FormView, held: &Held) -> Model {
    let panel = link.cyclopedia_tracker_panel();
    let boss = held.value(view, 1) == "1";
    let names: BTreeMap<String, String> = if boss {
        link.boss_encounter_panel().boss_names
    } else {
        species::species_names()
            .map(|(key, name)| (key.to_owned(), name.to_owned()))
            .collect()
    };
    let tracked = tracker_rows(&panel, boss);
    let followed: BTreeSet<&str> = tracked
        .iter()
        .map(|entry| entry.creature_key.as_str())
        .collect();
    let row = |key: &str, name: String, kills: String, ink: Option<Color>| Row {
        key: key.into(),
        values: vec![(0, key.into())],
        picture: Some(Picture::Creature(key.into())),
        cells: vec![name, kills],
        ink,
        chosen: panel.boss == boss && panel.creature_key == key,
    };
    let mut rows: Vec<Row> = tracked
        .iter()
        .map(|entry| {
            let key = entry.creature_key.as_str();
            let name = names
                .get(key)
                .cloned()
                .unwrap_or_else(|| title(&creature_name(key)));
            let kills = format!("{} / {}", entry.kill_count, entry.thresholds[2]);
            row(key, name, kills, Some(GOLD))
        })
        .collect();
    let mut others: Vec<Row> = names
        .iter()
        .filter(|(key, _)| !followed.contains(key.as_str()))
        .map(|(key, name)| row(key, name.clone(), String::new(), None))
        .collect();
    for rows in [&mut rows, &mut others] {
        rows.sort_by(|a, b| a.cells.cmp(&b.cells));
    }
    rows.append(&mut others);
    let loaded = if boss {
        panel.bosstiary_snapshot.is_some()
    } else {
        panel.bestiary_snapshot.is_some()
    };
    let mut status = Vec::new();
    if !loaded {
        status.push(local(
            "Refresh to load what you follow",
            "Odśwież, aby wczytać śledzone",
        ));
    }
    if panel.pending {
        status.push(tr!("Waiting for the server"));
    }
    status.extend(panel.feedback);
    Model {
        status: status.join("\n"),
        marks: vec![!boss, boss],
        choices: vec![(1, "0".into()), (1, "1".into())],
        lists: vec![rows],
        ..default()
    }
}

fn build(body: &mut Body, page: Entity) {
    let line = body.row(page, 12.);
    for (at, name) in [tr!("Bestiary"), tr!("Bosstiary")].into_iter().enumerate() {
        body.check_choice(line, name, at, at, true);
    }
    let rows = Rows {
        list: 0,
        columns: &[0., 100.],
        icon: 32.,
    };
    body.list(page, 290., Cells::Rows(36.), rows);
    let line = body.row(page, 5.);
    for action in [0, 1] {
        body.button(line, Some(action));
    }
    body.status(page, 28.);
}
