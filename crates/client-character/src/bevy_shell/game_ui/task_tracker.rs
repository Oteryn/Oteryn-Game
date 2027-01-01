//! Nonmodal task progress beside the map; the session remains the sole data owner.
use super::{
    super::{owner::HostOwner, ui::Skins},
    Sidebar,
    hud_panes::tracker::{self, Tool},
    modal::ModalGuard,
};
use crate::bevy_shell::ui::sheet;
use bevy::{
    picking::{events::PointerClick, pointer::PointerButton},
    prelude::*,
    ui_widgets::{Activate, Button},
};
use oteryn_client_ui_bevy as source;
mod rows;
pub use rows::{Bar, Row, TaskRow, Tint, content};
use std::time::{Duration, Instant};
/// The name of the saved visibility of the character.
const REMEMBERED: &str = "task_tracker";
const REFRESH: Duration = Duration::from_secs(5);
/// The same while neither this tracker nor the prey tracker is open to show the answers.
const HIDDEN_REFRESH: Duration = Duration::from_secs(30);
#[derive(Component)]
pub struct Tracker(pub u64);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination {
    Weekly,
    Prey,
    Toggle,
    Close,
}
#[derive(Component)]
pub struct TrackerControl {
    pub generation: u64,
    pub kind: Destination,
}
#[derive(Resource, Default)]
pub struct State {
    pub generation: Option<u64>,
    next_refresh: Duration,
    /// The reads of the tasks and of the prey still to send, each in a gap of its own.
    due: [bool; 2],
    /// Whether this tracker or the prey tracker was open at the last look.
    watched: bool,
    /// Whether the Task Board or the Prey window was open at the last look.
    windowed: bool,
    pub root: Option<Entity>,
    /// The title bar, the list and the buttons; the window itself stays in its place.
    parts: Vec<Entity>,
    /// The list of the rows; a folded tracker has none.
    list: Option<Entity>,
    drawn: Vec<(Entity, Row)>,
    collapsed: bool,
    remembered: Option<bool>,
}
#[cfg(any(test, feature = "test-support"))]
impl State {
    pub fn fold(&mut self, collapsed: bool) {
        self.collapsed = collapsed;
    }
}
/// Whether the open Task Board and Prey windows are read again while the player looks at them.
#[derive(Resource)]
pub struct OpenReads(pub bool);
impl Default for OpenReads {
    fn default() -> Self {
        Self(true)
    }
}
pub fn install(app: &mut App) {
    app.init_resource::<State>()
        .init_resource::<OpenReads>()
        .add_systems(Update, project);
}
fn duration(seconds: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}
fn project(
    #[cfg(feature = "live-ui")] preview: Option<Res<crate::bevy_shell::preview_mode::Preview>>,
    mut commands: Commands,
    mut owner: NonSendMut<HostOwner>,
    sidebar: Res<Sidebar>,
    skins: Res<Skins>,
    (time, reads): (Res<Time>, Res<OpenReads>),
    (prey_tracker, prey_window): (
        Option<Res<super::PreyTracker>>,
        Option<Res<super::prey::State>>,
    ),
    mut state: ResMut<State>,
) {
    #[cfg(feature = "live-ui")]
    if preview.is_some() {
        return;
    }
    let generation = owner.play.as_ref().map(|_| owner.generation());
    if generation != state.generation {
        if let Some(root) = state.root.take() {
            commands.entity(root).despawn();
        }
        *state = State {
            generation,
            ..default()
        };
        if generation.is_some() && owner.recall::<bool>(REMEMBERED) == Some(true) {
            owner.task_tracker = generation;
        }
    }
    let visible = generation.is_some() && owner.task_tracker == generation;
    if generation.is_some() && state.remembered != Some(visible) {
        // The first look at a session only takes note of what it found.
        if state.remembered.is_some() {
            owner.remember(REMEMBERED, &visible);
        }
        state.remembered = Some(visible);
    }
    let Some(play) = &owner.play else {
        return;
    };
    let board = play.link.task_board_panel();
    let prey = play.link.prey_panel();
    let watched = visible || prey_tracker.is_some_and(|tracker| tracker.visible == generation);
    let windowed = reads.0 && (board.open || prey.open);
    if windowed && !state.windowed {
        // The window has just asked by itself.
        state.next_refresh = time.elapsed().saturating_add(REFRESH);
    } else if watched && !state.watched {
        // A tracker just opened shows what the server knows now.
        state.next_refresh = Duration::ZERO;
    }
    state.watched = watched;
    state.windowed = windowed;
    // Before the server admits one of them there is nothing to ask, and no turn to spend on it.
    let admitted = prey.selected || board.selected;
    if admitted && time.elapsed() >= state.next_refresh {
        let refresh = if watched || windowed {
            REFRESH
        } else {
            HIDDEN_REFRESH
        };
        state.next_refresh = time.elapsed().saturating_add(refresh);
        state.due = [true; 2];
    }
    // Read-only queries use the existing capability and pending guards. An answer closes a
    // question of the Prey window, so that window is not read while the player chooses.
    let choosing = prey.confirmation.is_some()
        || prey.offered_slot.is_some()
        || prey_window.is_some_and(|window| window.choosing());
    state.due[0] &= board.selected && (!board.open || reads.0);
    state.due[1] &= prey.selected && (!prey.open || (reads.0 && !choosing));
    // While the player walks, only one answer comes in before the next step is due.
    if state.due[0] && play.link.quiet_read() {
        state.due[0] = false;
        play.link.task_board_poll();
    }
    if state.due[1] && play.link.quiet_read() {
        state.due[1] = false;
        play.link.prey_poll();
    }
    // The queries above also feed the prey tracker, so they go on while this one is hidden.
    if !visible {
        if let Some(root) = state.root.take() {
            commands.entity(root).despawn();
            state.parts.clear();
            state.list = None;
            state.drawn.clear();
        }
        return;
    }
    let state = &mut *state;
    let generation = owner.generation();
    let rows = if state.collapsed {
        Vec::new()
    } else {
        let items: Vec<u32> = (board.weekly.iter())
            .flat_map(|reply| &reply.weekly.deliveries)
            .map(|task| task.item)
            .collect();
        let names = play.link.item_names_in_a_gap(&items);
        let server_time = super::prey::server_time_at(&play.link, Instant::now());
        content(&board, &prey, &names, server_time)
    };
    if state.root.is_some() && state.list.is_none() == state.collapsed {
        if let Some(list) = state.list {
            let place = (list, generation);
            rows::show(&mut commands, &skins, place, &mut state.drawn, rows);
        }
        return;
    }
    for part in state.parts.drain(..) {
        commands.entity(part).try_despawn();
    }
    state.list = None;
    state.drawn.clear();
    let root = if let Some(root) = state.root {
        root
    } else {
        let root = commands
            .spawn((
                Tracker(generation),
                Button,
                tracker::panel(&skins),
                sheet::named("task_tracker"),
            ))
            .observe(open_board)
            .id();
        commands.entity(sidebar.right_widgets).add_child(root);
        state.root = Some(root);
        root
    };
    let bar = title_bar(&mut commands, &skins, root, generation, state.collapsed);
    state.parts.push(bar);
    if state.collapsed {
        return;
    }
    let list = commands
        .spawn((sheet::named("task_tracker.rows"), ChildOf(root)))
        .id();
    let place = (list, generation);
    rows::show(&mut commands, &skins, place, &mut state.drawn, rows);
    state.list = Some(list);
    state.parts.push(list);
    for (kind, caption) in [
        (Destination::Weekly, tr!("Open weekly tasks")),
        (Destination::Prey, tr!("Open Prey")),
    ] {
        let button = commands
            .spawn((
                source::button(skins.buttons.clone(), 160.),
                TrackerControl { generation, kind },
                ChildOf(root),
            ))
            .with_child(source::button_caption(caption, skins.font.clone()))
            .observe(control)
            .id();
        state.parts.push(button);
    }
}
/// The title bar; a click beside its buttons does not open the board.
fn title_bar(
    commands: &mut Commands,
    skins: &Skins,
    root: Entity,
    generation: u64,
    collapsed: bool,
) -> Entity {
    let bar = tracker::bar(
        commands,
        skins,
        root,
        super::parts::LocalPicture::whole(
            "images/skin/classic/icon-currency-elite-bountypoints.png",
            12,
            12,
        ),
        tr!("Task tracker"),
    );
    commands.entity(bar).observe(|mut event: On<PointerClick>| {
        if event.button == PointerButton::Primary {
            event.propagate(false);
        }
    });
    let fold = if collapsed {
        Tool("widget-maximise", "+", tr!("Show task tracker"))
    } else {
        Tool("widget-minimise", "−", tr!("Hide task tracker"))
    };
    let close = Tool("widget-close", "×", tr!("Close task tracker"));
    for (tool, kind) in [(fold, Destination::Toggle), (close, Destination::Close)] {
        let button = tracker::tool(
            commands,
            skins,
            bar,
            tool,
            TrackerControl { generation, kind },
        );
        commands.entity(button).observe(control);
        if kind == Destination::Close {
            commands
                .entity(button)
                .try_insert(super::hud_panes::room::DockClose);
        }
    }
    bar
}
pub fn control(
    event: On<Activate>,
    nodes: Query<&TrackerControl>,
    mut owner: NonSendMut<HostOwner>,
    guard: ModalGuard,
    mut state: ResMut<State>,
) {
    let Ok(control) = nodes.get(event.entity) else {
        return;
    };
    if owner.input_locked()
        || !guard.allows(event.entity)
        || control.generation != owner.generation()
    {
        return;
    }
    if control.kind == Destination::Close {
        owner.task_tracker = None;
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    match control.kind {
        Destination::Close => {}
        Destination::Toggle => {
            state.collapsed = !state.collapsed;
        }
        Destination::Weekly => play.link.open_task_board_tab(true),
        Destination::Prey => play.link.open_prey(),
    }
}
fn open_board(
    event: On<Activate>,
    nodes: Query<&Tracker>,
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
) {
    if owner.input_locked() || !guard.allows(event.entity) {
        return;
    }
    let Ok(tracker) = nodes.get(event.entity) else {
        return;
    };
    if tracker.0 != owner.generation() {
        return;
    }
    if let Some(play) = &owner.play {
        play.link.open_task_board();
    }
}
