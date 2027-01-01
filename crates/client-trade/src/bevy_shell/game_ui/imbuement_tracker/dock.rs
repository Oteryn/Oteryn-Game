use super::super::{
    hud_panes::tracker::{self, Tool},
    imbuing::pictures,
    parts::{self, HoverText},
};
use super::*;
use crate::bevy_shell::ui::{sheet, window_layout::ResizeCursor};
use bevy::{
    picking::{
        events::{PointerDrag, PointerDragEnd, PointerDragStart},
        hover::Hovered,
        pointer::{PointerButton, PointerId},
    },
    window::SystemCursorIcon,
};
use oteryn_client_ui::imbue::equipment_tracker::Timer;
use oteryn_session::ItemEntry;

#[derive(Clone, PartialEq)]
pub(super) struct Row {
    item: ItemEntry,
    tier: u8,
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
            rows.push(Row {
                item: *item,
                tier: record.tier,
                slots,
            });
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
        let line = commands.spawn(sheet::named("imbuement_tracker.line")).id();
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
                tier(commands, skins, cell, row.tier);
            } else if let Some(effect) = &row.slots[index - 1].1 {
                let (mut label, color) = duration(effect.minutes);
                if let Some(seconds) = effect.final_seconds {
                    label = format!("{seconds}s");
                }
                let timer = commands
                    .spawn(source::text(label, source::font(skins.font.clone(), false)))
                    .try_insert(TextColor(color))
                    .id();
                let mark = commands
                    .spawn(source::text(
                        initials(&effect.description),
                        source::font(skins.font.clone(), true),
                    ))
                    .try_insert(sheet::text_color("imbuement_tracker.mark"))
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

/// The tier at the top right of the item's picture.
fn tier(commands: &mut Commands, skins: &Skins, cell: Entity, tier: u8) {
    if tier > 0 {
        commands
            .spawn(source::text(
                format!("T{tier}"),
                source::font(skins.font.clone(), false),
            ))
            .try_insert((
                sheet::text_color("inspect.tier"),
                sheet::named("inspect.tier"),
                ZIndex(3),
                Pickable::IGNORE,
                ChildOf(cell),
            ));
    }
}

/// The height of a window that the player never resized, as the sheet has it.
pub(super) const HEIGHT: f32 = 204.;
/// How far it can be dragged: `imbuementtracker.lua` keeps 80 px for the content.
pub(super) const LEAST: f32 = 103.;
pub(super) const MOST: f32 = 600.;

/// The bottom edge that the player drags, with the height at the start of the gesture.
#[derive(Component, Default)]
pub(super) struct Grip(Option<(PointerId, f32)>);

/// The edge of an open window; a locked one has a red line round it instead.
pub(super) fn edge(commands: &mut Commands, root: Entity, state: &State) {
    if state.locked {
        // `UIMiniWindow:lock`
        commands.entity(root).try_insert(Outline::new(
            px(1.),
            px(-1.),
            Color::srgb_u8(211, 60, 60),
        ));
    } else if !state.fold {
        commands
            .spawn((
                Grip::default(),
                ResizeCursor(SystemCursorIcon::NsResize),
                Hovered::default(),
                sheet::named("imbuement_tracker.edge"),
                ZIndex(4),
                ChildOf(root),
            ))
            .observe(grab)
            .observe(stretch)
            .observe(let_go);
    }
}
fn grab(
    mut event: On<PointerDragStart>,
    mut grips: Query<&mut Grip>,
    state: Res<State>,
    nodes: Query<&ComputedNode>,
    guard: ModalGuard,
) {
    if event.button == PointerButton::Primary
        && guard.allows(event.entity)
        && let Some(node) = state.root.and_then(|root| nodes.get(root).ok())
        && let Ok(mut grip) = grips.get_mut(event.entity)
    {
        // The height on the screen: the sheet can give an untouched window another one.
        let height = node.size().y * node.inverse_scale_factor();
        grip.0 = Some((event.pointer.id, height));
        event.propagate(false);
    }
}
fn stretch(
    mut event: On<PointerDrag>,
    grips: Query<&Grip>,
    scale: Res<UiScale>,
    mut state: ResMut<State>,
    mut nodes: Query<&mut Node>,
) {
    let Some((_, start)) = grips
        .get(event.entity)
        .ok()
        .and_then(|grip| grip.0)
        .filter(|(pointer, _)| *pointer == event.pointer.id)
    else {
        return;
    };
    let height = start + event.distance.y / scale.0;
    if event.button != PointerButton::Primary || !height.is_finite() {
        return;
    }
    let height = height.clamp(LEAST, MOST).round();
    state.height = Some(height);
    if let Some(mut node) = state.root.and_then(|root| nodes.get_mut(root).ok()) {
        node.height = px(height);
    }
    event.propagate(false);
}
fn let_go(event: On<PointerDragEnd>, mut grips: Query<&mut Grip>, mut state: ResMut<State>) {
    if event.button == PointerButton::Primary
        && let Ok(mut grip) = grips.get_mut(event.entity)
        && grip.0.take().is_some()
    {
        // The rows take the new height again.
        state.dirty = true;
    }
}

#[derive(Component, Clone, Copy)]
pub(super) enum Toggle {
    Menu,
    Fold,
    Details,
    Lock,
}
pub(super) fn header(
    commands: &mut Commands,
    skins: &Skins,
    root: Entity,
    generation: u64,
    serial: u64,
    state: &State,
) {
    let bar = tracker::bar(
        commands,
        skins,
        root,
        parts::LocalPicture::whole(
            "images/skin/classic/icon-imbuementtracker-widget.png",
            12,
            12,
        ),
        if polish() {
            "Wzmocnienia"
        } else {
            "Imbuements"
        },
    );
    let says = |en, pl| if polish() { pl } else { en };
    let lock = if state.locked {
        ("bar-locked", says("Unlock", "Odblokuj"))
    } else {
        ("bar-unlocked", says("Lock", "Zablokuj"))
    };
    let fold = if state.fold {
        ("widget-maximise", "+")
    } else {
        ("widget-minimise", "-")
    };
    for (tool, action) in [
        (
            Tool("widget-float", "i", says("Details", "Szczegóły")),
            Toggle::Details,
        ),
        (
            Tool("widget-menu", "=", says("Filter", "Filtr")),
            Toggle::Menu,
        ),
        (
            Tool(lock.0, super::super::art::fallback(lock.0), lock.1),
            Toggle::Lock,
        ),
        (
            Tool(fold.0, fold.1, says("Minimise", "Zwiń lub rozwiń")),
            Toggle::Fold,
        ),
    ] {
        let button = tracker::tool(commands, skins, bar, tool, action);
        commands.entity(button).observe(toggle_panel);
    }
    let close = Tool("widget-close", "x", says("Close", "Zamknij"));
    let control = Control {
        generation,
        serial,
        kind: Kind::Close,
    };
    let close = tracker::tool(
        commands,
        skins,
        bar,
        close,
        (super::super::hud_panes::room::DockClose, control),
    );
    commands.entity(close).observe(activate);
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
        Toggle::Lock => state.locked = !state.locked,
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
