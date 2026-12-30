//! The Bestiary and Bosstiary trackers of OTClient (`game_cyclopedia`, `BestiaryTracker`): docked
//! windows in the analysers column. The session owns both lists; command replies (383/384) and the
//! domain-98 pushes refresh them, and the row order is a preference of the character.
mod menu;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(super) mod window_cases;
use super::{
    super::{
        owner::{ActivePlay, HostOwner, Phase},
        ui::Skins,
    },
    GameRegions,
    bestiary::{
        bars::kill_bars,
        model::{shorten, title},
    },
    modal::ModalGuard,
    parts::{self, Picture, picture},
};
use crate::{
    bevy_shell::gameplay_dialogs::popup::context_caption as loc,
    play::{TrackerOrder, TrackerSort},
};
use bevy::{picking::hover::Hovered, prelude::*, ui_widgets::Activate};
use oteryn_client_ui::{
    cyclopedia_tracker::{CyclopediaTrackerPanel, tracker_rows},
    task_board::creature_name,
};
use oteryn_client_ui_bevy as source;

// Mirrors the durable Bestiary tracker add limit.
const MAX_BESTIARY_TRACKED: usize = 50;
/// `TrackerButton`: its height, the space below it, its picture and the width of one kill bar.
const ROW_HEIGHT: f32 = 34.;
const ROW_GAP: f32 = 5.;
const PORTRAIT: f32 = 16.;
const BAR: Vec2 = Vec2::new(54., 15.);
const INK: Color = Color::srgb_u8(136, 136, 136);

#[derive(Clone, Debug, PartialEq, Eq)]
enum Action {
    Menu,
    Close,
    Stop(String),
    Sort(TrackerSort),
    Descending(bool),
}
#[derive(Component, Clone, Debug)]
struct Control {
    generation: u64,
    boss: bool,
    action: Action,
}
/// One tracked creature or boss, with its stage goals.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
struct Row {
    boss: bool,
    key: String,
    name: String,
    kills: u32,
    goals: [u32; 3],
}
/// What a window shows; a change of the rows or of the status rebuilds only that part.
#[derive(PartialEq, Eq)]
struct View {
    rows: Vec<Row>,
    status: Vec<String>,
}
/// One open window: the persistent root, and the containers rebuilt when its view changes.
struct Shown {
    view: View,
    root: Entity,
    rows: Entity,
    status: Entity,
}
#[derive(Resource, Default)]
struct State {
    generation: Option<u64>,
    /// The Bestiary window, then the Bosstiary window.
    shown: [Option<Shown>; 2],
    /// The layer of the open menu and whether it belongs to the Bosstiary window.
    menu: Option<(Entity, bool)>,
    /// The session whose saved open tracker windows were reopened.
    restored: Option<u64>,
}
/// The saved-layout panel id of a tracker window.
fn layout_id(boss: bool) -> &'static str {
    if boss {
        "bosstiary-tracker"
    } else {
        "bestiary-tracker"
    }
}
pub(super) fn install(app: &mut App) {
    app.init_resource::<State>()
        .add_systems(Update, (project, hover));
}
/// "Bestiary Tracker" in the footer of the Bestiary, for the session with this generation.
#[derive(Component)]
struct Toggle(u64);

/// `BestiaryTrackerButton` of game_cyclopedia.otui.
pub(super) fn toggle_button(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    generation: u64,
) {
    commands
        .spawn((
            Toggle(generation),
            source::button(skins.buttons.clone(), 90.),
            ChildOf(parent),
        ))
        .with_child(source::button_caption(
            loc("Bestiary Tracker", "Śledzenie"),
            skins.font.clone(),
        ))
        .observe(
            |event: On<Activate>,
             buttons: Query<&Toggle>,
             guard: ModalGuard,
             mut owner: NonSendMut<HostOwner>| {
                if guard.allows(event.entity)
                    && buttons
                        .get(event.entity)
                        .is_ok_and(|button| button.0 == owner.generation())
                    && owner.phase == Phase::Playing
                    && !owner.modal_active()
                {
                    toggle(&mut owner, false);
                }
            },
        );
}

/// Opens or closes a tracker window and records it in the saved layout, so the next session
/// reopens it.
pub(in crate::bevy_shell) fn toggle(owner: &mut HostOwner, boss: bool) {
    let Some(play) = &owner.play else {
        return;
    };
    play.link.cyclopedia_tracker_widget_toggle(boss);
    let panel = play.link.cyclopedia_tracker_panel();
    let open = if boss {
        panel.bosstiary_widget_open
    } else {
        panel.bestiary_widget_open
    };
    if owner.settings.preferences.panel_visible(layout_id(boss)) == open {
        return;
    }
    let mut preferences = owner.settings.preferences.clone();
    if open {
        preferences.visible_panels.push(layout_id(boss).into());
    } else {
        preferences
            .visible_panels
            .retain(|id| id != layout_id(boss));
    }
    owner.settings.apply(preferences);
}

/// `Cyclopedia.sortTrackerData`; rows that compare equal keep the order of their keys.
fn sort(rows: &mut [Row], order: TrackerOrder) {
    let share = |row: &Row| match row.goals[2] {
        0 => (0, 1),
        goal => (u64::from(row.kills), u64::from(goal)),
    };
    let remaining = |row: &Row| i64::from(row.goals[2]) - i64::from(row.kills);
    rows.sort_by(|a, b| {
        let ascending = match order.by {
            TrackerSort::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            TrackerSort::Completion => {
                let ((left, left_goal), (right, right_goal)) = (share(a), share(b));
                (left * right_goal).cmp(&(right * left_goal))
            }
            TrackerSort::Remaining => remaining(a).cmp(&remaining(b)),
        };
        let order = if order.descending {
            ascending.reverse()
        } else {
            ascending
        };
        order.then_with(|| a.key.cmp(&b.key))
    });
}

fn view(
    play: &ActivePlay,
    panel: &CyclopediaTrackerPanel,
    boss: bool,
    order: TrackerOrder,
) -> View {
    // The name as the Bosstiary spells it; before that arrives, the words of the key.
    let mut listed = if boss {
        play.link.boss_encounter_panel().boss_names
    } else {
        Default::default()
    };
    let mut name = |key: &str| {
        listed
            .remove(key)
            .or_else(|| super::prey::species_name(key).map(str::to_owned))
            .unwrap_or_else(|| title(&creature_name(key)))
    };
    let mut rows: Vec<Row> = tracker_rows(panel, boss)
        .into_iter()
        .map(|entry| Row {
            boss,
            key: entry.creature_key.clone(),
            name: name(&entry.creature_key),
            kills: entry.kill_count,
            goals: entry.thresholds,
        })
        .collect();
    sort(&mut rows, order);
    let notice = if !panel.selected {
        Some(loc(
            "Feature unavailable in this session",
            "Funkcja niedostępna",
        ))
    } else if panel.tracker_busy(boss) {
        Some(loc("Waiting for the server", "Oczekiwanie na serwer"))
    } else {
        panel.widget_feedback[usize::from(boss)]
    };
    let mut status: Vec<String> = notice.into_iter().map(str::to_owned).collect();
    if !boss && rows.len() >= MAX_BESTIARY_TRACKED {
        status.push(format!(
            "{} ({MAX_BESTIARY_TRACKED} {})",
            loc("Bestiary Tracker is full", "Lista jest pełna"),
            loc("creatures", "stworzeń")
        ));
    }
    View { rows, status }
}

fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    regions: Res<GameRegions>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
) {
    let generation = owner.play.as_ref().map(|_| owner.generation());
    let play = owner
        .play
        .as_ref()
        .filter(|_| owner.phase == Phase::Playing);
    if let Some(play) = play {
        play.link.cyclopedia_tracker_flush();
        if owner.settings.preferences.panel_visible("bosstiary") {
            play.link.tracked_boss_continue();
        }
    }
    let mut panel = play.map(|play| play.link.cyclopedia_tracker_panel());
    let stale = generation != state.generation;
    state.generation = generation;
    if let (Some(play), Some(current)) = (play, &panel)
        && current.selected
        && state.restored != generation
    {
        state.restored = generation;
        for (boss, open) in [
            (false, current.bestiary_widget_open),
            (true, current.bosstiary_widget_open),
        ] {
            if !open && owner.settings.preferences.panel_visible(layout_id(boss)) {
                play.link.cyclopedia_tracker_widget_toggle(boss);
            }
        }
        panel = Some(play.link.cyclopedia_tracker_panel());
    }
    for boss in [false, true] {
        let index = usize::from(boss);
        let order = owner.settings.preferences.tracker_orders[index];
        let shown = play.zip(panel.as_ref()).and_then(|(play, panel)| {
            let open = if boss {
                panel.bosstiary_widget_open
            } else {
                panel.bestiary_widget_open
            };
            open.then(|| view(play, panel, boss, order))
        });
        if stale || shown.is_none() {
            if let Some(window) = state.shown[index].take() {
                commands.entity(window.root).despawn();
            }
            // The menu goes with its window.
            if let Some((layer, _)) = state.menu.take_if(|(_, owner)| *owner == boss) {
                commands.entity(layer).try_despawn();
            }
        }
        let (Some(shown), Some(generation)) = (shown, generation) else {
            continue;
        };
        if let Some(window) = &mut state.shown[index] {
            if window.view.rows != shown.rows {
                commands.entity(window.rows).despawn_children();
                fill_rows(&mut commands, &skins, window.rows, &shown.rows);
            }
            if window.view.status != shown.status {
                commands.entity(window.status).despawn_children();
                fill_status(&mut commands, &skins, window.status, &shown.status);
            }
            window.view = shown;
        } else {
            let window = build(&mut commands, &skins, boss, shown, generation);
            commands.entity(regions.analyzers).add_child(window.root);
            state.shown[index] = Some(window);
        }
    }
}

/// The window frame, its header, its list and the line for answers of the server.
fn build(commands: &mut Commands, skins: &Skins, boss: bool, view: View, generation: u64) -> Shown {
    let root = commands
        .spawn((
            Name::new(if boss {
                "bosstiary_tracker.window"
            } else {
                "bestiary_tracker.window"
            }),
            source::frame(skins.frame.clone(), [3.; 4]),
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                padding: px(3.).all(),
                flex_direction: FlexDirection::Column,
                row_gap: px(4.),
                ..default()
            },
        ))
        .id();
    let header = commands
        .spawn((
            ChildOf(root),
            BackgroundColor(Color::srgb_u8(36, 36, 36)),
            Node {
                align_items: AlignItems::Center,
                column_gap: px(2.),
                padding: UiRect::left(px(4.)),
                ..default()
            },
        ))
        .id();
    parts::icon(
        commands,
        skins,
        header,
        parts::LocalPicture::whole(
            if boss {
                "images/skin/classic/icon-bosstiarytracker-widget.png"
            } else {
                "images/skin/classic/icon-bestiarytracker-widget.png"
            },
            12,
            12,
        ),
        12.,
    );
    text(
        commands,
        skins,
        header,
        if boss {
            loc("Bosstiary Tracker", "Śledzenie bossów")
        } else {
            loc("Bestiary Tracker", "Śledzenie stworzeń")
        },
        source::TEXT_COLOR,
        1.,
    );
    for (action, label) in [(Action::Menu, "..."), (Action::Close, "×")] {
        let control = Control {
            generation,
            boss,
            action,
        };
        button(commands, skins, header, control, label);
    }
    let rows = commands
        .spawn((
            ChildOf(root),
            bevy::ui_widgets::ScrollArea,
            // A right click on a row opens the row's menu, not the menu of the window.
            crate::bevy_shell::ui::window_layout::ContentMenu,
            Node {
                width: percent(100.),
                max_height: px(4. * (ROW_HEIGHT + ROW_GAP)),
                overflow: Overflow::scroll_y(),
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ))
        .id();
    let status = commands
        .spawn((
            ChildOf(root),
            Node {
                width: percent(100.),
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ))
        .id();
    fill_rows(commands, skins, rows, &view.rows);
    fill_status(commands, skins, status, &view.status);
    Shown {
        view,
        root,
        rows,
        status,
    }
}

/// `TrackerButton`: the portrait, the name, the kills and the three bars.
fn fill_rows(commands: &mut Commands, skins: &Skins, list: Entity, rows: &[Row]) {
    for row in rows {
        let button = commands
            .spawn((
                ChildOf(list),
                row.clone(),
                crate::bevy_shell::ui::window_layout::ContentMenu,
                Hovered::default(),
                BorderColor::all(Color::NONE),
                Node {
                    width: percent(100.),
                    height: px(ROW_HEIGHT),
                    margin: UiRect::bottom(px(ROW_GAP)),
                    border: px(1.).all(),
                    padding: px(1.).all(),
                    row_gap: px(1.),
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    overflow: Overflow::clip(),
                    ..default()
                },
            ))
            .observe(menu::click_row)
            .id();
        let line = commands
            .spawn((
                ChildOf(button),
                Pickable::IGNORE,
                Node {
                    width: percent(100.),
                    height: px(PORTRAIT),
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ))
            .id();
        picture(
            commands,
            skins,
            line,
            &Picture::Creature(row.key.clone()),
            PORTRAIT,
        );
        commands.spawn((
            ChildOf(line),
            Pickable::IGNORE,
            Node {
                width: px(5.),
                flex_shrink: 0.,
                ..default()
            },
        ));
        let kills = format!("{}/{}", row.kills, row.goals[2]);
        let length = 18_usize.saturating_sub(kills.len()).max(11);
        text(commands, skins, line, &shorten(&row.name, length), INK, 1.);
        text(commands, skins, line, &kills, INK, 0.);
        kill_bars(commands, skins, button, BAR, (row.kills, row.goals), None);
    }
}

fn fill_status(commands: &mut Commands, skins: &Skins, parent: Entity, lines: &[String]) {
    for line in lines {
        text(commands, skins, parent, line, source::TEXT_COLOR, 0.);
    }
}

/// The rows the mouse has just entered or left.
type Crossed = (With<Row>, Changed<Hovered>);

fn hover(mut rows: Query<(&Hovered, &mut BorderColor), Crossed>) {
    for (hovered, mut border) in &mut rows {
        *border = BorderColor::all(if hovered.get() {
            Color::WHITE
        } else {
            Color::NONE
        });
    }
}

fn text(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    value: &str,
    ink: Color,
    grow: f32,
) {
    commands.spawn((
        ChildOf(parent),
        Pickable::IGNORE,
        Text::new(value),
        TextFont {
            font: skins.font.clone().into(),
            font_size: 10.0.into(),
            ..default()
        },
        TextColor(ink),
        Node {
            min_width: px(0.),
            flex_grow: grow,
            flex_shrink: grow,
            ..default()
        },
    ));
}

fn button(commands: &mut Commands, skins: &Skins, parent: Entity, control: Control, label: &str) {
    let close = matches!(control.action, Action::Close);
    let button = commands
        .spawn((source::button(skins.buttons.clone(), 18.), control))
        .observe(menu::activate)
        .id();
    if close {
        commands
            .entity(button)
            .try_insert(super::hud_panes::room::DockClose);
    }
    commands.entity(button).try_insert(Node {
        width: px(18.),
        min_height: px(18.),
        align_items: AlignItems::Center,
        justify_content: JustifyContent::Center,
        flex_shrink: 0.,
        ..default()
    });
    text(commands, skins, button, label, Color::WHITE, 0.);
    commands.entity(parent).add_child(button);
}
