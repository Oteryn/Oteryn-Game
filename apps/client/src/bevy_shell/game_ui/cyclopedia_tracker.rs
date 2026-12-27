//! Nonmodal Bestiary and Bosstiary tracker windows in the analysers column. The session owns
//! both trackers; command replies (383/384) and the domain-98 pushes refresh them.
#[cfg(test)]
mod tests;
use super::{
    super::{
        owner::{HostOwner, Phase},
        ui::Skins,
    },
    GameRegions,
    modal::ModalGuard,
};
use crate::bevy_shell::gameplay_dialogs::popup::context_caption as loc;
use bevy::{
    input_focus::InputFocus,
    prelude::*,
    text::{EditableText, TextCursorStyle},
    ui::InteractionDisabled,
    ui_widgets::{Activate, TextInput},
};
use oteryn_client_ui::{
    cyclopedia_tracker::{CyclopediaTrackerPanel, Intent, TrackerSort, tracker_rows},
    task_board::creature_name,
};
use oteryn_client_ui_bevy as source;

// Mirrors the durable Bestiary tracker add limit.
const MAX_BESTIARY_TRACKED: usize = 50;

#[derive(Clone, PartialEq, Eq)]
enum Action {
    Menu,
    Track,
    Stop(String),
    Open(String),
    Refresh,
    Sort(TrackerSort),
    Reverse,
    HideCompleted(bool),
    Close,
}
#[derive(Component, Clone)]
struct Control {
    generation: u64,
    boss: bool,
    action: Action,
}
#[derive(Component)]
struct KeyField(bool);
/// What a window's rows and buttons were made from; a change rebuilds only those.
#[derive(PartialEq, Eq)]
struct View {
    rows: Vec<(String, String)>,
    status: Option<&'static str>,
    busy: bool,
    full: bool,
    sort: TrackerSort,
    reversed: bool,
    hide_completed: bool,
}
/// One open window: the persistent root, and the containers rebuilt when its view changes.
struct Shown {
    view: View,
    root: Entity,
    rows: Entity,
    footer: Entity,
    menu: Entity,
}
#[derive(Resource, Default)]
struct State {
    generation: Option<u64>,
    /// The Bestiary window, then the Bosstiary window.
    shown: [Option<Shown>; 2],
    /// A pressed button, sent once the creature key editor settled this frame.
    request: Option<(bool, Action)>,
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
        .init_resource::<bevy::picking::events::PointerState>()
        .add_message::<bevy::picking::events::PointerRelease>()
        .add_systems(Update, project)
        .add_systems(PostUpdate, finish.after(bevy::text::EditableTextSystems));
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
fn bestiary_full(panel: &CyclopediaTrackerPanel) -> bool {
    panel
        .bestiary_snapshot
        .as_ref()
        .is_some_and(|snapshot| snapshot.entries.len() >= MAX_BESTIARY_TRACKED)
}

fn view(panel: &CyclopediaTrackerPanel, boss: bool) -> View {
    let rows = tracker_rows(panel, boss)
        .into_iter()
        .map(|entry| {
            (
                entry.creature_key.clone(),
                format!(
                    "{}: {}/{} {}{}",
                    creature_name(&entry.creature_key),
                    entry.kill_count,
                    entry.thresholds[2],
                    loc("kills", "zab."),
                    if entry.completed {
                        loc(" (complete)", " (ukończono)")
                    } else {
                        ""
                    }
                ),
            )
        })
        .collect();
    let busy = panel.tracker_busy(boss);
    View {
        rows,
        status: if !panel.selected {
            Some(loc(
                "Feature unavailable in this session",
                "Funkcja niedostępna",
            ))
        } else if busy {
            Some(loc("Waiting for the server", "Oczekiwanie na serwer"))
        } else {
            panel.widget_feedback[usize::from(boss)]
        },
        busy: busy || !panel.selected,
        full: !boss && bestiary_full(panel),
        reversed: panel.reversed[usize::from(boss)],
        sort: if boss { panel.boss_sort } else { panel.sort },
        hide_completed: if boss {
            panel.boss_hide_completed
        } else {
            panel.hide_completed
        },
    }
}
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    regions: Res<GameRegions>,
    skins: Res<Skins>,
    mut focus: ResMut<InputFocus>,
    fields: Query<(Entity, &KeyField)>,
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
    if stale {
        state.generation = generation;
        state.request = None;
    }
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
        let shown = panel
            .as_ref()
            .filter(|panel| {
                if boss {
                    panel.bosstiary_widget_open
                } else {
                    panel.bestiary_widget_open
                }
            })
            .map(|panel| view(panel, boss));
        let slot = &mut state.shown[usize::from(boss)];
        let (Some(shown), Some(generation)) = (shown, generation) else {
            if let Some(window) = slot.take() {
                clear_focus(&mut focus, &fields, boss);
                commands.entity(window.root).despawn();
            }
            continue;
        };
        if stale && let Some(window) = slot.take() {
            clear_focus(&mut focus, &fields, boss);
            commands.entity(window.root).despawn();
        }
        match slot {
            Some(window) if window.view == shown => {}
            Some(window) => {
                // Rows and buttons only: the key editor keeps its focus and pending keystrokes.
                commands.entity(window.rows).despawn_children();
                commands.entity(window.footer).despawn_children();
                fill(&mut commands, &skins, generation, boss, &shown, window);
                window.view = shown;
            }
            None => {
                let window = build(&mut commands, &skins, boss, shown, generation);
                fill(
                    &mut commands,
                    &skins,
                    generation,
                    boss,
                    &window.view,
                    &window,
                );
                commands.entity(regions.analyzers).add_child(window.root);
                *slot = Some(window);
            }
        }
    }
}
fn clear_focus(focus: &mut InputFocus, fields: &Query<(Entity, &KeyField)>, boss: bool) {
    if let Some((entity, _)) = fields.iter().find(|(_, field)| field.0 == boss)
        && focus.get() == Some(entity)
    {
        focus.clear();
    }
}
/// The window frame, its rows and footer containers, and (Bestiary only) the creature key editor.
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
                padding: UiRect {
                    top: px(3.),
                    bottom: px(3.),
                    left: px(3.),
                    right: px(3.),
                },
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
    text(
        commands,
        skins,
        header,
        if boss {
            loc("Bosstiary Tracker", "Śledzenie bossów")
        } else {
            loc("Bestiary Tracker", "Śledzenie stworzeń")
        },
    );
    for (action, label) in [(Action::Menu, "..."), (Action::Close, "×")] {
        button(
            commands,
            skins,
            header,
            Control {
                generation,
                boss,
                action,
            },
            label,
            false,
        );
    }
    let rows = commands
        .spawn((
            ChildOf(root),
            bevy::ui_widgets::ScrollArea,
            Node {
                width: percent(100.),
                max_height: px(144.),
                overflow: Overflow::scroll_y(),
                flex_direction: FlexDirection::Column,
                row_gap: px(2.),
                ..default()
            },
        ))
        .id();
    let menu = commands
        .spawn((
            ChildOf(root),
            Node {
                display: Display::None,
                width: percent(100.),
                flex_direction: FlexDirection::Column,
                row_gap: px(2.),
                ..default()
            },
        ))
        .id();
    // Bestiary entries also expose the Track Kills control in their detail view.
    if !boss {
        text(
            commands,
            skins,
            menu,
            loc("Creature key", "Identyfikator stworzenia"),
        );
        let mut editable = EditableText::new("");
        editable.max_characters = Some(128);
        editable.visible_lines = Some(1.);
        let field = commands
            .spawn((
                KeyField(boss),
                TextInput,
                BackgroundColor(Color::srgb_u8(26, 26, 26)),
                bevy::input_focus::tab_navigation::TabIndex(0),
                editable,
                source::font(skins.font.clone(), false),
                TextColor(source::TEXT_COLOR),
                TextLayout::default(),
                TextCursorStyle::default(),
                Node {
                    width: percent(100.),
                    min_height: px(24.),
                    padding: px(4.).all(),
                    ..default()
                },
            ))
            .id();
        commands.entity(menu).add_child(field);
    }
    let footer = commands
        .spawn(Node {
            flex_wrap: FlexWrap::Wrap,
            column_gap: px(4.),
            row_gap: px(4.),
            ..default()
        })
        .id();
    commands.entity(menu).add_child(footer);
    Shown {
        view,
        root,
        rows,
        footer,
        menu,
    }
}
/// The tracked rows, the status line and the footer buttons of one window.
fn fill(
    commands: &mut Commands,
    skins: &Skins,
    generation: u64,
    boss: bool,
    view: &View,
    window: &Shown,
) {
    let control = |action| Control {
        generation,
        boss,
        action,
    };
    if view.rows.is_empty() {
        text(
            commands,
            skins,
            window.rows,
            if boss {
                loc("No tracked creatures", "Nie śledzisz bossów")
            } else {
                loc("No tracked creatures", "Nie śledzisz stworzeń")
            },
        );
    }
    for (key, label) in &view.rows {
        let row = commands
            .spawn(Node {
                width: percent(100.),
                flex_shrink: 0.,
                column_gap: px(2.),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::SpaceBetween,
                ..default()
            })
            .id();
        commands.entity(window.rows).add_child(row);
        text(commands, skins, row, label);
        if boss {
            button(
                commands,
                skins,
                row,
                control(Action::Open(key.clone())),
                loc("Open boss", "Otwórz"),
                view.busy,
            );
        }

        button(
            commands,
            skins,
            row,
            control(Action::Stop(key.clone())),
            "−",
            view.busy,
        );
    }
    if let Some(status) = view.status {
        text(commands, skins, window.rows, status);
    }
    if view.full {
        text(
            commands,
            skins,
            window.rows,
            &format!(
                "{} ({MAX_BESTIARY_TRACKED} {})",
                loc("Bestiary Tracker is full", "Lista jest pełna"),
                loc("creatures", "stworzeń")
            ),
        );
    }
    let next_sort = match view.sort {
        TrackerSort::Name => TrackerSort::Kills,
        TrackerSort::Kills => TrackerSort::Remaining,
        TrackerSort::Remaining | TrackerSort::Completion => TrackerSort::Name,
    };
    let sort_label = match view.sort {
        TrackerSort::Completion => loc("Sort: completion", "Sortuj: postęp"),
        TrackerSort::Name => loc("Sort: name", "Sortuj: nazwa"),
        TrackerSort::Kills => loc("Sort: kills", "Sortuj: zabicia"),
        TrackerSort::Remaining => loc("Sort: remaining", "Sortuj: pozostało"),
    };
    let mut actions = Vec::new();
    if !boss {
        actions.push((Action::Track, loc("Track", "Śledź"), view.busy || view.full));
    }
    actions.extend([
        (Action::Refresh, loc("Refresh", "Odśwież"), view.busy),
        (Action::Sort(next_sort), sort_label, false),
        (
            Action::HideCompleted(!view.hide_completed),
            if view.hide_completed {
                loc("Show completed", "Pokaż ukończone")
            } else {
                loc("Hide completed", "Ukryj ukończone")
            },
            false,
        ),
        (
            Action::Sort(TrackerSort::Completion),
            loc("Sort by completion", "Według postępu"),
            false,
        ),
        (
            Action::Reverse,
            if view.reversed {
                loc("Restore sort direction", "Przywróć kolejność")
            } else {
                loc("Reverse sort direction", "Odwróć kolejność")
            },
            false,
        ),
    ]);
    for (action, label, disabled) in actions {
        button(
            commands,
            skins,
            window.footer,
            control(action),
            label,
            disabled,
        );
    }
}
fn text(commands: &mut Commands, skins: &Skins, parent: Entity, value: &str) {
    let row = commands
        .spawn((
            Text::new(value),
            TextFont {
                font: skins.font.clone().into(),
                font_size: 10.0.into(),
                ..default()
            },
            TextColor(source::TEXT_COLOR),
            Node {
                min_width: px(0.),
                flex_grow: 1.,
                flex_shrink: 1.,
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(row);
}
fn button(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    control: Control,
    label: &str,
    disabled: bool,
) {
    let width = match &control.action {
        Action::Menu | Action::Close | Action::Stop(_) => px(18.),
        Action::Open(_) => px(49.),
        _ => percent(100.),
    };
    let button = commands
        .spawn((source::button(skins.buttons.clone(), 100.), control))
        .observe(activate)
        .id();
    commands.entity(button).try_insert(Node {
        width,
        min_height: px(18.),
        align_items: AlignItems::Center,
        justify_content: JustifyContent::Center,
        flex_shrink: 0.,
        ..default()
    });
    if disabled {
        commands.entity(button).try_insert(InteractionDisabled);
    }
    let caption = commands
        .spawn((
            Text::new(label),
            TextFont {
                font: skins.font.clone().into(),
                font_size: 10.0.into(),
                ..default()
            },
            Pickable::IGNORE,
        ))
        .id();
    commands.entity(button).add_child(caption);
    commands.entity(parent).add_child(button);
}
fn activate(
    event: On<Activate>,
    controls: Query<&Control>,
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
    mut state: ResMut<State>,
) {
    let Ok(control) = controls.get(event.entity) else {
        return;
    };
    if !guard.allows(event.entity)
        || control.generation != owner.generation()
        || owner.modal_active()
    {
        return;
    }
    state.request = Some((control.boss, control.action.clone()));
}
fn finish(
    mut commands: Commands,
    mut focus: ResMut<InputFocus>,
    editors: Query<(Entity, &KeyField)>,
    guard: ModalGuard,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<State>,
    fields: Query<(&KeyField, &EditableText)>,
) {
    if state.request.is_none()
        || fields.iter().any(|(_, text)| {
            text.pending_paste.is_some()
                || text
                    .pending_edits
                    .iter()
                    .any(bevy::text::TextEdit::is_destructive)
        })
    {
        return;
    }
    let Some((boss, action)) = state.request.take() else {
        return;
    };
    let Some(root) = state.shown[usize::from(boss)]
        .as_ref()
        .map(|window| window.root)
    else {
        return;
    };
    if state.generation != Some(owner.generation())
        || owner.phase != Phase::Playing
        || owner.modal_active()
        || !guard.allows(root)
    {
        return;
    }
    if action == Action::Menu {
        if let Some(window) = state.shown[usize::from(boss)].as_ref() {
            let menu = window.menu;
            clear_focus(&mut focus, &editors, boss);
            commands
                .entity(menu)
                .entry::<Node>()
                .and_modify(|mut node| {
                    node.display = if node.display == Display::None {
                        Display::Flex
                    } else {
                        Display::None
                    };
                });
        }
        return;
    }
    if action == Action::Close {
        toggle(&mut owner, boss);
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    if play.view.gameplay_input_blocked(&play.link) {
        return;
    }
    let panel = || play.link.cyclopedia_tracker_panel();
    match action {
        Action::Close | Action::Menu => {}
        Action::Open(key) => {
            if !boss
                || !view(&panel(), true).rows.iter().any(|(id, _)| id == &key)
                || !play.link.tracked_boss_open(&key)
            {
                return;
            }
            if !owner.settings.preferences.panel_visible("bosstiary") {
                let mut preferences = owner.settings.preferences.clone();
                preferences.visible_panels.push("bosstiary".into());
                owner.settings.apply(preferences);
            }
        }
        Action::Reverse => play.link.cyclopedia_tracker_reverse(boss),
        Action::Sort(sort) => {
            let hide = if boss {
                panel().boss_hide_completed
            } else {
                panel().hide_completed
            };
            play.link.cyclopedia_tracker_configure(boss, sort, hide);
        }
        Action::HideCompleted(hide) => {
            let sort = if boss {
                panel().boss_sort
            } else {
                panel().sort
            };
            play.link.cyclopedia_tracker_configure(boss, sort, hide);
        }
        Action::Refresh => play.link.cyclopedia_tracker_change(boss, Intent::Read, ""),
        Action::Stop(key) => play
            .link
            .cyclopedia_tracker_change(boss, Intent::Remove, &key),
        Action::Track => {
            if !boss && bestiary_full(&panel()) {
                return;
            }
            let key = fields
                .iter()
                .find(|(field, _)| field.0 == boss)
                .map_or_else(String::new, |(_, text)| text.value().to_string());
            play.link
                .cyclopedia_tracker_change(boss, Intent::Add, key.trim());
        }
    }
}
