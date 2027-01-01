//! Independent, nonmodal equipped-item tracker, backed by admitted inspection replies.
mod dock;
#[cfg(test)]
mod remembered_tests;
#[cfg(test)]
mod tests;
use super::super::{
    owner::{HostOwner, Phase},
    ui::Skins,
};
use super::modal::ModalGuard;
use crate::bevy_shell::ui::sheet;
use bevy::{
    prelude::*,
    ui_widgets::{Activate, ScrollArea},
};
use oteryn_client_ui::imbue::tracker_text;
use oteryn_client_ui_bevy as source;

#[derive(Clone, Copy)]
enum Kind {
    Close,
    Refresh,
    Filter(&'static str),
    Group(usize),
}
#[derive(Component)]
struct Timers;
#[derive(Component, Clone, Copy)]
struct Control {
    generation: u64,
    serial: u64,
    kind: Kind,
}
#[derive(Resource, Default)]
struct State {
    generation: u64,
    serial: u64,
    root: Option<Entity>,
    pane: Option<Entity>,
    rows: Vec<dock::Row>,
    dirty: bool,
    fold: bool,
    menu: bool,
    details: bool,
    /// The height that the player dragged the window to.
    height: Option<f32>,
    /// A locked window keeps its height.
    locked: bool,
    snapshot: Option<(String, String, [bool; 4])>,
}
pub fn install(app: &mut App) {
    app.init_resource::<State>()
        .add_systems(Update, (remember, project).chain());
}
/// How the window of a character stands: whether it is open, its height and its lock.
type Stood = (bool, Option<f32>, bool);
const WINDOW: &str = "imbuement_tracker_window";

/// The window and the hidden duration groups come back at the character's next login.
fn remember(
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    mut last: Local<Option<(u64, [bool; 4])>>,
    mut stood: Local<Stood>,
) {
    let Some(play) = &owner.play else {
        *last = None;
        return;
    };
    let generation = owner.generation();
    let panel = play.link.imbue_panel();
    let hidden = panel.tracker_hidden;
    if last.is_none_or(|(old, _)| old != generation) {
        let (open, height, locked) = owner.recall::<Stood>(WINDOW).unwrap_or_default();
        state.height = height
            .filter(|height| height.is_finite())
            .map(|height| height.clamp(dock::LEAST, dock::MOST));
        state.locked = locked;
        state.dirty = true;
        if open {
            play.link.open_imbue_tracker();
        }
        *stood = (open || panel.tracker_open, state.height, locked);
        let saved: Option<[bool; 4]> = owner.recall("imbuement_tracker");
        for (group, saved) in saved.unwrap_or(hidden).into_iter().enumerate() {
            if saved != hidden[group] {
                play.link.imbue_tracker_toggle_group(group);
            }
        }
        *last = Some((generation, saved.unwrap_or(hidden)));
        return;
    }
    if *last != Some((generation, hidden)) {
        owner.remember("imbuement_tracker", &hidden);
        *last = Some((generation, hidden));
    }
    let window = (panel.tracker_open, state.height, state.locked);
    if *stood != window {
        owner.remember(WINDOW, &window);
        *stood = window;
    }
}
#[allow(clippy::too_many_arguments)] // Projection owns the retained window, its timers and its dock together.
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    mut timers: Query<&mut Text, With<Timers>>,
    sidebar: Option<Res<super::Sidebar>>,
    nodes: Query<&Node>,
    docked: Query<&Children>,
    grids: Query<Entity, With<dock::Grid>>,
) {
    let play = owner
        .play
        .as_ref()
        .filter(|_| owner.phase == Phase::Playing);
    if let Some(play) = play {
        play.link.imbue_tracker_poll();
    }
    let panel = play
        .map(|play| play.link.imbue_panel())
        .filter(|panel| panel.tracker_open);
    let snapshot = panel.as_ref().map(|panel| {
        (
            compact_text(tracker_text(panel)),
            panel.tracker_minutes.clone(),
            panel.tracker_hidden,
        )
    });
    let pane = sidebar.as_ref().map(|s| {
        if nodes.get(s.extra).is_ok_and(|n| n.display != Display::None) {
            s.extra_widgets
        } else {
            s.right_widgets
        }
    });
    let stable = !state.dirty && state.pane == pane && state.generation == owner.generation();
    if stable && state.snapshot == snapshot {
        return;
    }
    let rows = if let (Some(panel), Some(play)) = (&panel, play) {
        let equipment: Vec<_> = play
            .link
            .equipment_slots()
            .into_iter()
            .filter_map(|s| s.item)
            .collect();
        dock::rows(panel, &equipment)
    } else {
        Vec::new()
    };
    if snapshot.is_none() || state.generation != owner.generation() {
        state.menu = false;
        state.fold = false;
        state.details = false;
    }
    state.dirty = false;
    state.pane = pane;
    // A timer tick only rewrites the text, so the body keeps its scroll position.
    if stable
        && state.rows.is_empty() == rows.is_empty()
        && let (Some((_, filter, hidden)), Some(new)) = (&state.snapshot, &snapshot)
        && *filter == new.1
        && *hidden == new.2
        && let Ok(mut text) = timers.single_mut()
    {
        text.0.clone_from(&new.0);
        if state.rows != rows
            && let Ok(grid) = grids.single()
        {
            commands.entity(grid).despawn_children();
            dock::populate(&mut commands, &skins, grid, &rows);
            state.rows = rows;
        }
        state.snapshot = snapshot;
        return;
    }
    let old = state.root.take();
    // A window drawn again stays where it stands among the sidebar's windows.
    let place = pane
        .and_then(|pane| docked.get(pane).ok())
        .and_then(|windows| windows.iter().position(|window| Some(window) == old))
        .unwrap_or_default();
    if let Some(root) = old {
        commands.entity(root).despawn();
    }
    state.rows = rows;
    state.generation = owner.generation();
    state.serial = state.serial.saturating_add(1);
    state.snapshot = snapshot;
    if let Some((text, filter, hidden)) = &state.snapshot {
        state.root = Some(build(
            &mut commands,
            &skins,
            state.generation,
            state.serial,
            text,
            filter,
            hidden,
            &state,
        ));
        if let (Some(pane), Some(root)) = (pane, state.root) {
            commands.entity(pane).insert_children(place, &[root]);
        }
    }
}
#[allow(clippy::too_many_arguments)] // The builder takes the exact snapshot values that key a rebuild.
fn build(
    commands: &mut Commands,
    skins: &Skins,
    generation: u64,
    serial: u64,
    text: &str,
    filter: &str,
    hidden: &[bool; 4],
    state: &State,
) -> Entity {
    let root = commands
        .spawn((
            Name::new("imbuement_tracker.window"),
            super::hud_panes::tracker::panel(skins),
            Node {
                position_type: if state.pane.is_some() {
                    PositionType::Relative
                } else {
                    PositionType::Absolute
                },
                right: if state.pane.is_some() {
                    Val::Auto
                } else {
                    px(8.)
                },
                top: if state.pane.is_some() {
                    Val::Auto
                } else {
                    px(64.)
                },
                width: if state.pane.is_some() {
                    percent(100.)
                } else {
                    px(176.)
                },
                height: px(if state.fold {
                    19.
                } else {
                    state.height.unwrap_or(dock::HEIGHT)
                }),
                flex_shrink: 0.,
                padding: UiRect::new(px(4.), px(4.), px(0.), px(4.)),
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ))
        .id();
    dock::header(commands, skins, root, generation, serial, state);
    dock::edge(commands, root, state);
    let menu = commands
        .spawn(sheet::styled(
            "imbuement_tracker.menu",
            Node {
                display: if state.menu {
                    Display::Flex
                } else {
                    Display::None
                },
                ..default()
            },
        ))
        .id();
    commands.entity(root).add_child(menu);
    for (label, kind) in [
        ("Under 1 hour", Kind::Group(0)),
        ("1–3 hours", Kind::Group(1)),
        ("3 hours or more", Kind::Group(2)),
        ("No active effects", Kind::Group(3)),
        ("All times", Kind::Filter("0")),
        ("5 minutes or less", Kind::Filter("5")),
        ("60 minutes or less", Kind::Filter("60")),
        ("Refresh equipment", Kind::Refresh),
    ] {
        let label = if polish() {
            match kind {
                Kind::Group(0) => "Poniżej godziny",
                Kind::Group(1) => "1–3 godziny",
                Kind::Group(2) => "Od 3 godzin",
                Kind::Group(_) => "Bez aktywnych efektów",
                Kind::Filter("5") => "Do 5 minut",
                Kind::Filter("60") => "Do 60 minut",
                Kind::Filter(_) => "Wszystkie czasy",
                Kind::Refresh => "Odśwież ekwipunek",
                Kind::Close => "Zamknij",
            }
        } else {
            label
        };
        let selected = matches!(kind, Kind::Group(index) if !hidden[index])
            || matches!(kind, Kind::Filter(value) if value == filter || (value == "0" && filter.is_empty()));
        let button = commands
            .spawn((
                source::button(skins.buttons.clone(), 154.),
                Control {
                    generation,
                    serial,
                    kind,
                },
            ))
            .observe(activate)
            .id();
        if !matches!(kind, Kind::Refresh) {
            commands.entity(button).entry::<Node>().and_modify(|mut n| {
                n.justify_content = JustifyContent::FlexStart;
                n.column_gap = px(5.);
                n.padding = UiRect::left(px(5.));
            });
            let indicator = commands
                .spawn(source::checkbox_indicator(if selected {
                    skins.checked.clone()
                } else {
                    skins.unchecked.clone()
                }))
                .id();
            commands.entity(button).add_child(indicator);
        }
        let caption = commands
            .spawn(source::button_caption(label, skins.font.clone()))
            .id();
        commands.entity(button).add_child(caption);
        commands.entity(menu).add_child(button);
    }
    let body = commands
        .spawn((
            ScrollArea,
            super::dialog::RememberScroll("imbuement_tracker", 0),
            sheet::styled(
                "imbuement_tracker.list",
                Node {
                    display: if state.fold || state.menu {
                        Display::None
                    } else {
                        Display::Flex
                    },
                    ..default()
                },
            ),
        ))
        .id();
    let grid = commands
        .spawn((dock::Grid, sheet::named("imbuement_tracker.grid")))
        .id();
    commands.entity(body).add_child(grid);
    dock::populate(commands, skins, grid, &state.rows);
    let text = commands
        .spawn((
            Timers,
            source::text(text, source::font(skins.font.clone(), true)),
            sheet::styled(
                "imbuement_tracker.timers",
                Node {
                    display: if state.rows.is_empty() || state.details {
                        Display::Flex
                    } else {
                        Display::None
                    },
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(text).try_insert(TextLayout::default());
    commands.entity(body).add_child(text);
    commands.entity(root).add_child(body);
    root
}
fn activate(
    event: On<Activate>,
    controls: Query<&Control>,
    owner: NonSend<HostOwner>,
    state: Res<State>,
    guard: ModalGuard,
) {
    if guard.allows(event.entity)
        && let Ok(control) = controls.get(event.entity)
    {
        perform(&owner, &state, control);
    }
}
fn perform(owner: &HostOwner, state: &State, control: &Control) {
    if control.generation != owner.generation()
        || control.serial != state.serial
        || owner.phase != Phase::Playing
        || owner.input_locked()
    {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    if !play.link.imbue_panel().tracker_open || play.view.gameplay_input_blocked(&play.link) {
        return;
    }
    match control.kind {
        Kind::Close => play.link.imbue_tracker_close(),
        Kind::Refresh => {
            play.link.imbue_tracker_refresh();
        }
        Kind::Group(index) => play.link.imbue_tracker_toggle_group(index),
        Kind::Filter(value) => {
            play.link.imbue_tracker_filter(value);
        }
    }
}

fn polish() -> bool {
    use oteryn_client_ui::localization::{Language, current};
    current() == Language::Pl
}

fn compact_text(text: String) -> String {
    let pl = polish();
    text.lines()
        .map(|line| match line {
            "No reported equipped imbuements match this filter" => {
                if pl {
                    "Brak pasujących wzmocnień"
                } else {
                    "No matching imbuements"
                }
            }
            "Refreshing equipment from the server" => {
                if pl {
                    "Odświeżanie ekwipunku…"
                } else {
                    "Refreshing equipment…"
                }
            }
            "Times are server-reported whole minutes while fighting." => {
                if pl {
                    "Czas walki w minutach."
                } else {
                    "Combat time in minutes."
                }
            }
            _ => line,
        })
        .collect::<Vec<_>>()
        .join("\n")
        .replace(
            "Equipped imbuements",
            if pl { "Wzmocnienia" } else { "Imbuements" },
        )
        .replace("items inspected", if pl { "sprawdzono" } else { "checked" })
        .replace(
            "unused imbuement slot",
            if pl {
                "wolne miejsce"
            } else {
                "unused imbuement slot"
            },
        )
        .replace(
            "less than 1 minute",
            if pl {
                "poniżej minuty"
            } else {
                "less than 1 minute"
            },
        )
        .replace(
            "Imbuement Slot ",
            if pl { "Gniazdo " } else { "Imbuement Slot " },
        )
        .replace("LOW TIME", if pl { "MAŁO CZASU" } else { "LOW TIME" })
        .replace(
            "Invalid imbuement time in equipment inspection",
            if pl {
                "Nieprawidłowy czas wzmocnienia."
            } else {
                "Invalid imbuement time in equipment inspection"
            },
        )
        .replace(" minutes", if pl { " min" } else { " minutes" })
}
