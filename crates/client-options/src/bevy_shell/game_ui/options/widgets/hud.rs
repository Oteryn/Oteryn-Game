//! Compact HUD groups share the same preference controls as the other pages.
use super::*;
use crate::bevy_shell::ui::sheet;
use crate::play::ReferencePreferences;

const OWN: &[&str] = &[
    "hud.player_enabled",
    "hud.player_bars",
    "hud.own_name",
    "hud.health",
    "hud.mana",
    "hud.harmony_left",
    "hud.own_marks",
];
const OTHER: &[&str] = &[
    "hud.other_enabled",
    "hud.player_names",
    "hud.creature_names",
    "hud.other_health",
    "hud.other_marks",
    "hud.npc_icons",
];
const ARCS: &[&str] = &[
    "hud.health_circle",
    "hud.health_arc",
    "hud.mana_arc",
    "hud.experience_arc",
    "hud.skill_arc",
];
const ARC_LOOK: &[&str] = &[
    "hud.arc_preset",
    "hud.arc_distance",
    "hud.arc_opacity",
    "hud.arc_size",
    "hud.arc_width",
    "hud.arc_height",
];
/// These two follow the conditions, before the rows that only this page has.
const STATUS_BARS: &[&str] = &["hud.status_bars", "hud.classic_status_bars"];
const HEADERS: &[&str] = &["hud.conditions_hud_all", "hud.conditions_bar_all"];

fn compact_check(
    commands: &mut Commands,
    skins: &Skins,
    checks: &CheckSkins,
    draft: &ReferencePreferences,
    row: Row,
    indent: bool,
) -> Entity {
    let label = match row.id {
        "hud.player_enabled" => super::localized("Show HUD for Own Character"),
        "hud.other_enabled" => super::localized("Show HUD for Other Creatures"),
        "hud.conditions_hud_all" => super::localized("Show in HUD"),
        "hud.conditions_bar_all" => super::localized("Show in Bar"),
        "hud.player_bars" => super::localized("Show Bars"),
        "hud.own_name" => super::localized("Show Name"),
        "hud.own_marks" | "hud.other_marks" => super::localized("Show Marks"),
        "hud.other_health" => super::localized("Show Health"),
        _ => super::localized(row.label),
    };
    let entity = checkbox(
        commands,
        skins,
        checks,
        (label, row.id),
        Control::Check(row.id),
        false,
        row.value(draft) == Value::Check(true),
    );
    let mut node = source::checkbox_row(false);
    node.padding.left = px(if indent { 17. } else { 0. });
    node.width = percent(100.);
    node.min_height = px(19.);
    commands.entity(entity).try_insert(node);
    if !row.enabled(draft) {
        commands
            .entity(entity)
            .try_insert(bevy::ui::InteractionDisabled);
    }
    entity
}

pub(super) fn build(
    commands: &mut Commands,
    parent: Entity,
    skins: &Skins,
    checks: &CheckSkins,
    draft: &ReferencePreferences,
) {
    for groups in [[OWN, OTHER], [ARCS, ARC_LOOK]] {
        let pair = commands
            .spawn((
                source::frame(skins.inset.clone(), [1.; 4]),
                sheet::styled(
                    "options.hud.pair",
                    Node {
                        display: Display::Grid,
                        width: percent(100.),
                        flex_shrink: 0.,
                        grid_template_columns: vec![
                            GridTrack::flex(1.),
                            GridTrack::px(1.),
                            GridTrack::flex(1.),
                        ],
                        ..default()
                    },
                ),
            ))
            .id();
        commands.entity(parent).add_child(pair);
        for (i, group) in groups.into_iter().enumerate() {
            if i == 1 {
                let separator = commands
                    .spawn((
                        Node::default(),
                        BackgroundColor(Color::srgba(0., 0., 0., 0.4)),
                    ))
                    .id();
                commands.entity(pair).add_child(separator);
            }
            let column = commands
                .spawn(sheet::styled(
                    "options.hud.column",
                    Node {
                        flex_direction: FlexDirection::Column,
                        ..default()
                    },
                ))
                .id();
            commands.entity(pair).add_child(column);
            for (index, id) in group.iter().enumerate() {
                let Some(row) = metadata::find(Page::Hud, id) else {
                    continue;
                };
                let entity = if matches!(row.editor, Editor::Check { .. }) {
                    compact_check(commands, skins, checks, draft, row, index > 0)
                } else {
                    let look = rows::Look {
                        choice: 128.,
                        ..default()
                    };
                    spawn_row(commands, skins, checks, &row, draft, look)
                };
                commands.entity(column).add_child(entity);
            }
        }
    }
    let headers = HEADERS
        .iter()
        .filter_map(|id| metadata::find(Page::Hud, id))
        .map(|row| compact_check(commands, skins, checks, draft, row, false))
        .collect::<Vec<_>>();
    conditions::build(commands, parent, skins, checks, draft, &headers);
    let bars = STATUS_BARS
        .iter()
        .filter_map(|id| metadata::find(Page::Hud, id));
    let others = metadata::rows(Page::Hud).iter().copied().filter(|row| {
        ![OWN, OTHER, ARCS, ARC_LOOK, HEADERS, STATUS_BARS]
            .iter()
            .any(|ids| ids.contains(&row.id))
    });
    for row in bars.chain(others) {
        let list = matches!(row.editor, Editor::Choice { .. });
        let look = rows::Look {
            height: if list { 20. } else { 22. },
            ..default()
        };
        let entity = spawn_row(commands, skins, checks, &row, draft, look);
        let place = if list {
            parent
        } else {
            block(commands, parent, skins, true)
        };
        commands.entity(place).add_child(entity);
    }
    order::build(commands, parent, skins, draft);
}
