//! The house podium: what stands on it, which way it looks and which parts show.
use super::super::podium::Stage;
use super::*;
use crate::bevy_shell::local_art::controls::ButtonArt;
use oteryn_client_ui::house_podium::direction_label;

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

fn model(link: &PlayLink, view: &FormView, held: &Held) -> Model {
    let flags = link.house_podium_panel().flags;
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
        _ => Vec::new(),
    };
    let hint = if catalogue.is_none() && matches!(value(KIND), "1" | "2") {
        local(
            "Open the outfit window once to list what you own",
            "Otwórz raz okno stroju, aby zobaczyć swoją listę",
        )
    } else {
        ""
    };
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
        lists: vec![displays, second],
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
    let item = body.row(page, 5.);
    body.label(item, local("Podium item id", "Identyfikator podium"));
    body.field(item, ITEM, px(300.));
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
        Node {
            width: px(320.),
            height: px(192.),
            flex_shrink: 0.,
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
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
    body.label(right, local("Display content key", "Klucz ekspozycji"));
    body.field(right, KEY, percent(100.));
    let rows = |list, icon| Rows {
        list,
        columns: &[0.],
        icon,
    };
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
