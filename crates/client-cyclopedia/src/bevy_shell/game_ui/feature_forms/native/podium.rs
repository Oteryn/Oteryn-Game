//! The house podium: what stands on it, which way it looks and which parts show.
use super::super::podium::Stage;
use super::*;
use crate::bevy_shell::local_art::controls::ButtonArt;
use crate::bevy_shell::ui::sheet;
use oteryn_client_ui::house_podium::{Listing, direction_label};

pub(super) static WINDOW: Window = Window {
    width: 754.,
    footer: &[0, 1, 7, 2],
    model,
    build,
    adjust: None,
};
const TURN: [ButtonArt; 2] = [
    ButtonArt::new(
        [
            "images/button-rotate-left-up.png",
            "images/button-rotate-left-down.png",
        ],
        20,
        20,
    ),
    ButtonArt::new(
        [
            "images/button-rotate-right-up.png",
            "images/button-rotate-right-down.png",
        ],
        20,
        20,
    ),
];

// Field numbers of the form.
const ITEM: usize = 0;
const KIND: usize = 1;
const DIRECTION: usize = 2;
const KEY: usize = 3;
const SEX: usize = 4;
const ADDONS: usize = 5;
const LIGHT: usize = 6;
const SECOND_MOUNT: usize = 7;

/// The name of a podium, numbered where more of the same name stand in the house.
fn caption(podiums: &[([u8; 16], String)], index: usize, name: &str) -> String {
    let same = |(_, other): &&([u8; 16], String)| other == name;
    if podiums.iter().filter(same).count() < 2 {
        return name.to_owned();
    }
    let number = podiums.iter().take(index + 1).filter(same).count();
    format!("{name} ({number})")
}

/// The podiums of the house by name, and what stands below the list.
fn podiums(panel: &oteryn_client_ui::house_podium::Panel, picked: &str) -> (Vec<Row>, String) {
    let picked = picked.replace('-', "");
    let only = picked.is_empty() && panel.podiums.len() == 1;
    let rows: Vec<Row> = panel
        .podiums
        .iter()
        .enumerate()
        .map(|(index, (item, name))| {
            let item: String = item.iter().map(|byte| format!("{byte:02x}")).collect();
            Row {
                chosen: only || item == picked,
                values: vec![(ITEM, item.clone())],
                key: item,
                cells: vec![caption(&panel.podiums, index, name)],
                ..default()
            }
        })
        .collect();
    let note = match panel.listing {
        Listing::Done if !panel.list_note.is_empty() => panel.list_note.as_str(),
        Listing::Done if rows.is_empty() => local(
            "No podium stands in this house",
            "W tym domu nie stoi żadne podium",
        ),
        Listing::Reading => tr!("Waiting for the server"),
        _ => "",
    };
    (rows, note.to_owned())
}

/// The bosses and creatures the client knows by key: a boss may stand on a podium from its
/// second stage on, a creature once its Bestiary entry is complete. The Bestiary names the key of
/// a creature only when its page is opened.
fn creatures(link: &PlayLink, picked: &str) -> Vec<Row> {
    let bosses = link.boss_encounter_panel().catalogue;
    let bestiary = link.charm_progression_panel();
    let progress = bestiary.reply.iter().flat_map(|reply| &reply.bestiary);
    let completed = progress
        .filter(|entry| entry.is_complete())
        .filter_map(|entry| {
            let race = u16::try_from(entry.race.get()).ok()?;
            let key = bestiary.catalogue.tracker_keys.get(&race)?;
            Some((key.clone(), bestiary.catalogue.name(race)?.to_owned()))
        });
    let mut known: Vec<(String, String)> = bosses
        .into_iter()
        .flat_map(|page| page.entries)
        .filter(|boss| boss.kills >= boss.thresholds[1])
        .map(|boss| (boss.key, boss.name))
        .chain(completed)
        .collect();
    known.sort_by(|a, b| a.1.cmp(&b.1));
    known
        .into_iter()
        .map(|(key, name)| Row {
            chosen: key == picked,
            values: vec![(KEY, key.clone())],
            picture: Some(Picture::Creature(key.clone())),
            cells: vec![name],
            key,
            ..default()
        })
        .collect()
}

fn model(link: &PlayLink, view: &FormView, held: &Held) -> Model {
    let panel = link.house_podium_panel();
    let flags = panel.flags;
    let catalogue = link.appearance_panel().catalogue;
    let value = |field| held.value(view, field).trim();
    let direction = value(DIRECTION).parse::<u8>().unwrap_or(0) % 4;
    let addons = value(ADDONS).parse::<u8>().unwrap_or(0) & 3;
    let lit = value(LIGHT) == "1";
    let key = value(KEY);
    let mounts = |field: usize| {
        let picked = value(field);
        let owned = catalogue.iter().flat_map(|catalogue| &catalogue.mounts);
        owned
            .map(|mount| Row {
                key: mount.clone(),
                values: vec![(field, mount.clone())],
                cells: vec![named(mount)],
                chosen: mount == picked,
                ..default()
            })
            .collect::<Vec<_>>()
    };
    let displays: Vec<Row> = match value(KIND) {
        "1" => catalogue
            .iter()
            .flat_map(|catalogue| &catalogue.outfits)
            .map(|outfit| Row {
                key: outfit.key.clone(),
                values: vec![(KEY, outfit.key.clone())],
                picture: Some(Picture::Look(outfit.look_type)),
                cells: vec![named(&outfit.key)],
                chosen: outfit.key == key,
                ..default()
            })
            .collect(),
        "2" => mounts(KEY),
        "3" => creatures(link, key),
        _ => Vec::new(),
    };
    let shown_key = held
        .row(0, &displays)
        .map_or(key, |(_, row)| row.key.as_str());
    let hint = if catalogue.is_none() && matches!(value(KIND), "1" | "2") {
        local(
            "Open the outfit window once to list what you own",
            "Otwórz raz okno stroju, aby zobaczyć swoją listę",
        )
    } else if displays.is_empty() && value(KIND) == "3" {
        local(
            "Open the Bosstiary, or a creature in the Bestiary, to choose it here",
            "Otwórz Bosstiary albo stworzenie w Bestiariuszu, aby wybrać je tutaj",
        )
    } else {
        ""
    };
    let (podiums, note) = podiums(&panel, value(ITEM));
    // A podium that is not in the list read here is not asked about; the chosen row fills this.
    let listed = matches!(panel.listing, Listing::Done) && panel.list_note.is_empty();
    let values = listed.then(|| (ITEM, String::new()));
    let chosen = format!(
        "{}: {}",
        local("Chosen display", "Wybrana ekspozycja"),
        named(shown_key)
    );
    let mut second = vec![Row {
        key: String::new(),
        values: vec![(SECOND_MOUNT, String::new())],
        cells: vec![local("No mount", "Bez wierzchowca").into()],
        chosen: value(SECOND_MOUNT).is_empty(),
        ..default()
    }];
    second.extend(mounts(SECOND_MOUNT));
    let facing = direction_label(&direction.to_string()).unwrap_or_default();
    Model {
        status: view.text.clone(),
        texts: vec![
            format!("{}: {facing}", local("Facing", "Kierunek")),
            hint.into(),
            note,
            chosen,
        ],
        marks: vec![
            flags.show_platform,
            flags.show_outfit,
            flags.show_mount,
            value(KIND) == "1",
            value(KIND) == "2",
            value(KIND) == "3",
            lit,
            value(SEX) == "1",
            value(SEX) == "2",
            addons & 1 != 0,
            addons & 2 != 0,
        ],
        lists: vec![displays, second, podiums],
        values: values.into_iter().collect(),
        choices: vec![
            (DIRECTION, ((direction + 3) % 4).to_string()),
            (LIGHT, u8::from(!lit).to_string()),
            (SEX, "1".into()),
            (SEX, "2".into()),
            (ADDONS, (addons ^ 1).to_string()),
            (ADDONS, (addons ^ 2).to_string()),
        ],
        ..default()
    }
}

fn build(body: &mut Body, page: Entity) {
    let full = body.layout.labels.len() > SECOND_MOUNT;
    let rows = |list, icon| Rows {
        list,
        columns: &[0.],
        icon,
    };
    body.label(page, local("Podiums in this house", "Podia w tym domu"));
    body.list(page, 50., Cells::Rows(16.), rows(2, 0.));
    body.live(page, 2);
    let columns = body.row(page, 5.);
    body.commands
        .entity(columns)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.align_items = AlignItems::Stretch;
            node.flex_wrap = FlexWrap::NoWrap;
        });

    let left = body.panel(columns, 160., local("Show", "Pokaż"));
    for (action, mark) in [(8, 0), (9, 1), (10, 2)] {
        body.check(left, action, mark, false);
    }
    if full {
        body.check_choice(left, local("Illuminated", "Podświetlone"), 1, 6, false);
        body.rule(left);
        body.check_choice(left, local("Female", "Kobieta"), 2, 7, true);
        body.check_choice(left, local("Male", "Mężczyzna"), 3, 8, true);
        body.check_choice(left, local("First addon", "Pierwszy dodatek"), 4, 9, false);
        body.check_choice(left, local("Second addon", "Drugi dodatek"), 5, 10, false);
    }

    let middle = body.panel(
        columns,
        332.,
        local("Podium artwork preview", "Podgląd podium"),
    );
    let stage = body.node(
        middle,
        sheet::styled(
            "podium.stage",
            Node {
                flex_shrink: 0.,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
        ),
    );
    body.commands
        .entity(stage)
        .try_insert((Stage, source::frame(body.skin.inset.clone(), [1.; 4])));
    let turn = body.row(middle, 5.);
    body.commands
        .entity(turn)
        .entry::<Node>()
        .and_modify(|mut node| node.justify_content = JustifyContent::SpaceBetween);
    let turn_left = body.choice(turn, "<", 0);
    body.commands.entity(turn_left).try_insert(TURN[0]);
    body.hover(turn_left, local("Turn counter-clockwise", "Obróć w lewo"));
    body.live(turn, 0);
    if let Some(turn_right) = body.button(turn, Some(6)) {
        body.commands.entity(turn_right).try_insert(TURN[1]);
    }

    let right = body.column(columns, 0., 0.);
    let kinds = body.row(right, 10.);
    for (action, mark) in [(3, 3), (4, 4), (5, 5)] {
        body.check(kinds, action, mark, true);
    }
    body.live(right, 3);
    let height = if full { 110. } else { 190. };
    body.list(right, height, Cells::Rows(34.), rows(0, 32.));
    body.live(right, 1);
    if full {
        body.label(
            right,
            local("Mount beside the outfit", "Wierzchowiec do stroju"),
        );
        body.list(right, 66., Cells::Rows(16.), rows(1, 0.));
    }
    body.status(page, 78.);
}

#[test]
fn podiums_of_one_name_are_told_apart() {
    let podium = |id: u8, name: &str| ([id; 16], name.to_owned());
    let panel = oteryn_client_ui::house_podium::Panel {
        podiums: vec![podium(1, "Podium"), podium(2, "Podium"), podium(3, "Own")],
        ..default()
    };
    let (rows, _) = podiums(&panel, "");
    let names: Vec<_> = rows.iter().flat_map(|row| &row.cells).collect();
    assert_eq!(names, ["Podium (1)", "Podium (2)", "Own"]);
}
