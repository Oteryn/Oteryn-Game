//! The difficulty of the next fight against one boss.
use super::*;
use crate::bevy_shell::local_art::{Art, skin::ButtonColor};
use oteryn_client_runtime::boss_difficulty::{MAX_DIFFICULTY, Reply};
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

fn model(link: &PlayLink, _: &FormView, _: &Held) -> Model {
    let panel = link.boss_difficulty_panel();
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
        texts[0] = boss_label(&link.boss_encounter_panel(), boss_key).into_owned();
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
        Node {
            height: px(150.),
            flex_shrink: 0.,
            justify_content: JustifyContent::Center,
            ..default()
        },
    );
    body.commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            bottom: px(0.),
            left: percent(50.),
            margin: UiRect::left(px(-69.)),
            width: px(138.),
            height: px(144.),
            ..default()
        },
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
    body.label(boss, local("Boss id", "Identyfikator bossa"));
    body.field(boss, 0, px(300.));
    body.button(boss, Some(0));
    let answer = body.panel(right, 0., "");
    body.status(answer, 130.);
    let fight = body.node(
        right,
        Node {
            width: px(206.),
            height: px(87.),
            align_self: AlignSelf::Center,
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            flex_shrink: 0.,
            ..default()
        },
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
