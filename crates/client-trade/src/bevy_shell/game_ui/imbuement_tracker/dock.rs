use super::super::{
    imbuing::pictures,
    parts::{self, HoverText},
};
use super::*;
use crate::bevy_shell::ui::sheet;
use oteryn_client_ui::imbue::equipment_tracker::Timer;
use oteryn_session::ItemEntry;

#[derive(Clone, PartialEq)]
pub(super) struct Row {
    item: ItemEntry,
    slots: Vec<(usize, Option<Timer>)>,
}

pub(super) fn rows(
    panel: &oteryn_client_ui::imbue::ImbuePanel,
    inventory: &[ItemEntry],
) -> Vec<Row> {
    let limit = panel.tracker_minutes.parse::<u32>().unwrap_or_default();
    let mut rows = Vec::new();
    for gear in &panel.equipment.scope {
        let Some(record) = panel.equipment.records.get(&gear.handle) else {
            continue;
        };
        let group = match record.timers.iter().map(|t| t.minutes).max() {
            Some(0..60) => 0,
            Some(60..180) => 1,
            Some(_) => 2,
            None => 3,
        };
        if panel.tracker_hidden[group] {
            continue;
        }
        let Some(item) = inventory.iter().find(|i| {
            i.handle == gear.handle
                && i.item_definition_ref.get() == gear.definition_ref
                && i.appearance_id != 0
        }) else {
            continue;
        };
        let mut slots = Vec::new();
        for index in 1..=3 {
            let key = format!("Imbuement Slot {index}");
            if let Some(t) = record.timers.iter().find(|t| t.slot == key) {
                if limit == 0 || t.minutes <= limit {
                    slots.push((index, Some(t.clone())));
                }
            } else if record.empty.contains(&key) {
                slots.push((index, None));
            }
        }
        if !slots.is_empty() {
            rows.push(Row { item: *item, slots });
        }
    }
    rows
}

#[derive(Component)]
pub(super) struct Grid;

fn duration(minutes: u32) -> (String, Color) {
    let text = match minutes {
        0 => "<1m".to_owned(),
        1..60 => format!("{minutes}m"),
        60..180 => format!("{}h{:02}", minutes / 60, minutes % 60),
        _ => format!("{:02}h", minutes / 60),
    };
    let color = match minutes {
        0..60 => Color::srgb_u8(255, 111, 91),
        60..180 => Color::srgb_u8(253, 219, 106),
        _ => Color::WHITE,
    };
    (text, color)
}

fn initials(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|s| s.chars().next())
        .take(3)
        .collect::<String>()
        .to_uppercase()
}

pub(super) fn populate(commands: &mut Commands, skins: &Skins, parent: Entity, rows: &[Row]) {
    for row in rows {
        let line = commands
            .spawn(sheet::styled(
                "imbuement_tracker.line",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ))
            .id();
        commands.entity(parent).add_child(line);
        let mut previous = 0;
        for index in 0..=row.slots.len() {
            let position = if index == 0 {
                0
            } else {
                row.slots[index - 1].0
            };
            let gap = position.saturating_sub(previous + 1);
            previous = position;
            let cell = commands
                .spawn((
                    source::frame(skins.inset.clone(), [1.; 4]),
                    sheet::styled(
                        "imbuement_tracker.cell",
                        Node {
                            margin: UiRect::left(px(37. * gap as f32)),
                            flex_direction: FlexDirection::Column,
                            flex_shrink: 0.,
                            justify_content: JustifyContent::Center,
                            align_items: AlignItems::Center,
                            ..default()
                        },
                    ),
                ))
                .id();
            commands.entity(line).add_child(cell);
            commands
                .entity(cell)
                .try_insert((bevy::ui_widgets::Button, Toggle::Details))
                .observe(toggle_panel);
            if index == 0 {
                let icon = commands
                    .spawn((
                        super::super::ItemIcon(row.item),
                        ImageNode {
                            color: Color::NONE,
                            ..default()
                        },
                        sheet::styled("imbuement_tracker.icon", Node::default()),
                        Pickable::IGNORE,
                    ))
                    .id();
                commands.entity(cell).add_child(icon);
            } else if let Some(effect) = &row.slots[index - 1].1 {
                let (label, color) = duration(effect.minutes);
                let timer = commands
                    .spawn(source::text(label, source::font(skins.font.clone(), false)))
                    .try_insert(TextColor(color))
                    .id();
                let mark = commands
                    .spawn(source::text(
                        initials(&effect.description),
                        source::font(skins.font.clone(), true),
                    ))
                    .try_insert(TextColor(Color::srgb_u8(183, 194, 209)))
                    .id();
                commands
                    .entity(cell)
                    .try_insert(HoverText(effect.description.clone()))
                    .add_children(&[timer, mark]);
                // The initials stay while the player's folder has no picture.
                if let Some(picture) = pictures::effect(&effect.description) {
                    parts::over(commands, cell, picture, mark, 18.);
                }
            } else {
                let empty = commands
                    .spawn(source::text("—", source::font(skins.font.clone(), false)))
                    .try_insert(TextColor(source::DISABLED_TEXT_COLOR))
                    .id();
                commands.entity(cell).add_child(empty);
                parts::over(commands, cell, pictures::EMPTY, empty, 30.);
            }
        }
    }
}

#[derive(Component, Clone, Copy)]
pub(super) enum Toggle {
    Menu,
    Fold,
    Details,
}
pub(super) fn header(
    commands: &mut Commands,
    skins: &Skins,
    root: Entity,
    generation: u64,
    serial: u64,
    folded: bool,
) {
    let header = commands
        .spawn((
            sheet::background("imbuement_tracker.header"),
            sheet::styled(
                "imbuement_tracker.header",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(root).add_child(header);
    crate::bevy_shell::game_ui::parts::icon(
        commands,
        skins,
        header,
        crate::bevy_shell::game_ui::parts::LocalPicture::whole(
            "images/skin/classic/icon-imbuementtracker-widget.png",
            12,
            12,
        ),
        12.,
    );
    let title = commands
        .spawn((
            source::text(
                if polish() {
                    "Wzmocnienia"
                } else {
                    "Imbuements"
                },
                source::font(skins.font.clone(), true),
            ),
            Node {
                flex_grow: 1.,
                ..default()
            },
        ))
        .id();
    commands.entity(header).add_child(title);
    for (label, action) in [
        ("i", Some(Toggle::Details)),
        ("=", Some(Toggle::Menu)),
        (if folded { "+" } else { "-" }, Some(Toggle::Fold)),
        ("x", None),
    ] {
        let mut button = commands.spawn(source::button(skins.buttons.clone(), 13.));
        button.entry::<Node>().and_modify(|mut n| {
            n.height = px(13.);
        });
        button.with_child(source::button_caption(label, skins.font.clone()));
        if let Some(toggle) = action {
            button.try_insert(toggle).observe(toggle_panel);
        } else {
            button
                .try_insert((
                    super::super::hud_panes::room::DockClose,
                    Control {
                        generation,
                        serial,
                        kind: Kind::Close,
                    },
                ))
                .observe(activate);
        }
        let id = button.id();
        commands.entity(header).add_child(id);
    }
}
fn toggle_panel(
    event: On<Activate>,
    targets: Query<&Toggle>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let Ok(action) = targets.get(event.entity) else {
        return;
    };
    match action {
        Toggle::Menu => {
            state.menu = !state.menu;
            state.fold = false;
        }
        Toggle::Fold => {
            state.fold = !state.fold;
            state.menu = false;
        }
        Toggle::Details => {
            state.details = !state.details;
            state.fold = false;
            state.menu = false;
        }
    }
    state.dirty = true;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timer_uses_whole_minutes_and_duration_bands() {
        assert_eq!(duration(0).0, "<1m");
        assert_eq!(duration(59).0, "59m");
        assert_eq!(duration(60).0, "1h00");
        assert_eq!(duration(179).0, "2h59");
        assert_eq!(duration(225).0, "03h");
        assert_ne!(duration(59).1, duration(60).1);
        assert_ne!(duration(179).1, duration(180).1);
        assert_eq!(initials("Powerful Strike"), "PS");
    }
}
