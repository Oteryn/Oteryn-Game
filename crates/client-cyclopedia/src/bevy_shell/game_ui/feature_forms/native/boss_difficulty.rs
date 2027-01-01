//! The difficulty of the next fight against one boss.
use super::*;
use crate::bevy_shell::local_art::{Art, skin::ButtonColor};
use crate::bevy_shell::ui::sheet;
use oteryn_client_runtime::boss_difficulty::{MAX_DIFFICULTY, Reply, boss_maximum};
use oteryn_client_ui::{boss_difficulty::panel_text, boss_encounter::boss_label};

pub(super) static WINDOW: Window = Window {
    width: 840.,
    footer: &[3],
    model,
    build,
    adjust: None,
};
const PODIUM: Art = Art::new("images/boostedbosspodestal.png", 69, 72);
const START: Art = Art::new(
    "images/bossdifficultysel/bds_start_fight_button_frame.png",
    206,
    87,
);

/// The bosses that have a difficulty; the rule for each is `boss_maximum`.
const BOSSES: [&str; 3] = [
    "oteryn:boss.maior_domus",
    "oteryn:boss.mimar_haffar",
    "oteryn:boss.phosphorus",
];

fn model(link: &PlayLink, _: &FormView, _: &Held) -> Model {
    let panel = link.boss_difficulty_panel();
    let known = link.boss_encounter_panel();
    let bosses = BOSSES.into_iter().filter_map(|key| {
        let maximum = boss_maximum(key)?;
        Some(Row {
            key: key.into(),
            values: vec![(0, key.into())],
            picture: Some(Picture::Creature(key.replace(":boss.", ":creature."))),
            cells: vec![boss_label(&known, key).into_owned(), format!("0–{maximum}")],
            chosen: panel.boss_key == key,
            ..default()
        })
    });
    let mut texts = vec![String::new(); 5];
    let mut pictures = vec![Picture::None];
    let mut highest = i32::from(MAX_DIFFICULTY);
    if let Some(Reply::Window {
        boss_key,
        boss_creature_key,
        personal_highest,
        unlocked_max,
        maximum_difficulty,
        ..
    }) = &panel.reply
    {
        texts[0] = boss_label(&known, boss_key).into_owned();
        texts[1] = format!("0–{maximum_difficulty}");
        // A window without progress carries zeros in these places.
        if *unlocked_max != 0 {
            texts[2] = personal_highest.to_string();
            texts[3] = unlocked_max.to_string();
        }
        pictures = vec![Picture::Creature(boss_creature_key.clone())];
        highest = i32::from(*maximum_difficulty);
    }
    if let Some(pity) = panel.pity.filter(|pity| pity.tracker_active) {
        texts[4] = oteryn_client_ui::boss_difficulty_pity::bonus_percent(pity.bonus_permille);
    }
    // The content revision says nothing to a player.
    let revision = matches!(panel.reply, Some(Reply::Window { .. }));
    let status: Vec<String> = panel_text(&panel)
        .lines()
        .enumerate()
        .filter(|(line, _)| !revision || *line != 1)
        .map(|(_, line)| line.to_owned())
        .collect();
    Model {
        status: status.join("\n"),
        texts,
        pictures,
        lists: vec![bosses.collect()],
        limits: [0, highest],
        ..default()
    }
}

fn build(body: &mut Body, page: Entity) {
    let columns = body.row(page, 5.);
    body.commands
        .entity(columns)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.align_items = AlignItems::Stretch;
            node.flex_wrap = FlexWrap::NoWrap;
        });
    let left = body.panel(columns, 302., "");
    body.live(left, 0);
    body.rule(left);
    let stage = body.node(
        left,
        sheet::styled(
            "boss_difficulty.stage",
            Node {
                flex_shrink: 0.,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ),
    );
    body.commands.spawn((
        sheet::styled(
            "boss_difficulty.podium",
            Node {
                position_type: PositionType::Absolute,
                bottom: px(0.),
                left: percent(50.),
                ..default()
            },
        ),
        Dress::Back(PODIUM),
        Pickable::IGNORE,
        ChildOf(stage),
    ));
    body.picture(stage, 0, 112.);
    let level = body.row(left, 5.);
    body.label(level, local("Difficulty", "Trudność"));
    body.field(level, 2, px(50.));
    body.steps(level, 2);
    body.live(level, 1);
    body.button(level, Some(1));
    body.rule(left);
    for (label, text) in [
        (local("Personal highest", "Twoja najwyższa"), 2),
        (local("Highest unlocked", "Najwyższa odblokowana"), 3),
        (local("Bad luck bonus", "Premia za pecha"), 4),
    ] {
        let line = body.row(left, 10.);
        body.commands
            .entity(line)
            .entry::<Node>()
            .and_modify(|mut node| node.justify_content = JustifyContent::SpaceBetween);
        body.label(line, label);
        body.live(line, text);
    }

    let right = body.column(columns, 0., 0.);
    let boss = body.row(right, 5.);
    body.label(boss, local("Boss", "Boss"));
    body.button(boss, Some(0));
    let rows = Rows {
        list: 0,
        columns: &[0., 60.],
        icon: 32.,
    };
    body.list(right, 106., Cells::Rows(34.), rows);
    let answer = body.panel(right, 0., "");
    body.status(answer, 100.);
    let fight = body.node(
        right,
        sheet::styled(
            "boss_difficulty.fight",
            Node {
                align_self: AlignSelf::Center,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                flex_shrink: 0.,
                ..default()
            },
        ),
    );
    body.commands.entity(fight).try_insert(Dress::Back(START));
    if let Some(start) = body.button(fight, Some(2)) {
        body.commands
            .entity(start)
            .try_insert(ButtonColor::Green)
            .entry::<Node>()
            .and_modify(|mut node| node.min_width = px(110.));
    }
}
