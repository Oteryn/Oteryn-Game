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
use oteryn_client_ui::{prey, task_board};
use oteryn_client_ui_bevy as source;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
/// The name of the saved visibility of the character.
const REMEMBERED: &str = "task_tracker";
const REFRESH: Duration = Duration::from_secs(5);
/// The same while neither this tracker nor the prey tracker is open to show the answers.
const HIDDEN_REFRESH: Duration = Duration::from_secs(30);
#[derive(Component)]
pub struct Tracker(pub u64);
#[derive(Clone, Copy, PartialEq, Eq)]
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
    pub root: Option<Entity>,
    /// The title bar, the text and the buttons; the window itself stays in its place.
    parts: Vec<Entity>,
    label: Option<Entity>,
    text: String,
    collapsed: bool,
    remembered: Option<bool>,
}
#[cfg(any(test, feature = "test-support"))]
impl State {
    pub fn fold(&mut self, collapsed: bool) {
        self.collapsed = collapsed;
    }
}
pub fn install(app: &mut App) {
    app.init_resource::<State>().add_systems(Update, project);
}
fn duration(seconds: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}
fn progress(name: &str, current: u32, required: u32) -> String {
    format!(
        "{name}: {current}/{required}{}",
        if current >= required {
            tr!(" (complete)")
        } else {
            ""
        }
    )
}
pub fn content(
    board: &task_board::TaskBoardPanel,
    prey: &prey::PreyPanel,
    names: &BTreeMap<u32, String>,
    server_time: Option<Duration>,
) -> String {
    let mut rows = Vec::new();
    if !prey.selected {
        rows.push(tr!("Prey unavailable in this session").into());
    } else if let Some(reply) = &prey.confirmed {
        let mut active = false;
        for slot in &reply.slots {
            if slot.state != 2 || slot.selected.is_empty() {
                continue;
            }
            active = true;
            rows.push(lfmt!("Prey · {}", prey::slot_text(slot)));
            rows.push(lfmt!(
                "Hunting time: {}",
                duration(u64::from(slot.hunting_seconds))
            ));
            if let Some(remaining) = super::prey::reroll_remaining(slot.free_reroll_at, server_time)
                && !remaining.is_zero()
            {
                let seconds = remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0);
                rows.push(lfmt!("Free reroll in {}", duration(seconds)));
            }
        }
        if !active {
            rows.push(tr!("No active Prey").into());
        }
    } else {
        rows.push(tr!("Loading Prey…").into());
    }
    if !board.selected {
        rows.push(tr!("Task Board unavailable in this session").into());
    } else if let Some(reply) = &board.weekly {
        let bounty = &reply.bounty;
        if bounty.selected != 0 {
            if let Some(offer) = bounty
                .active
                .as_ref()
                .or_else(|| bounty.offers.get(usize::from(bounty.selected - 1)))
            {
                rows.push(lfmt!(
                    "Bounty · {}",
                    progress(
                        &task_board::creature_name(&offer.race),
                        bounty.current,
                        offer.required
                    )
                ));
                rows.push(lfmt!(
                    "{} · {} XP · {} points · {} dust",
                    oteryn_client_ui::localization::tr(task_board::rarity_name(offer.grade)),
                    offer.experience,
                    offer.points,
                    offer.dust
                ));
            }
        } else {
            rows.push(tr!("No active Bounty").into());
        }
        let weekly = &reply.weekly;
        if weekly.started {
            rows.push(lfmt!(
                "Weekly · week {} · x{}",
                reply.period,
                weekly.multiplier
            ));
            for task in &weekly.kills {
                let name = if task.race.is_empty() {
                    tr!("Any creature").into()
                } else {
                    task_board::creature_name(&task.race)
                };
                rows.push(progress(&name, task.current, task.required));
            }
            for task in &weekly.deliveries {
                let name = names
                    .get(&task.item)
                    .cloned()
                    .unwrap_or_else(|| lfmt!("Item {}", task.item));
                rows.push(format!(
                    "{}{}",
                    progress(&name, task.current, task.required),
                    if task.delivered {
                        tr!(" (delivered)")
                    } else {
                        ""
                    }
                ));
            }
            rows.push(lfmt!(
                "{} points · {} soulseals",
                weekly.pending_points,
                weekly.pending_soulseals
            ));
            rows.push(lfmt!(
                "Kill XP {} · Delivery XP {}",
                weekly.kill_experience,
                weekly.delivery_experience
            ));
        } else {
            rows.push(tr!("No active Weekly Tasks").into());
        }
    } else {
        rows.push(tr!("Loading tasks…").into());
    }
    // The tracker asks by itself every few seconds; a line for that would move the whole sidebar.
    if let Some(feedback) = board.feedback().filter(|_| !board.pending) {
        rows.push(oteryn_client_ui::localization::tr(feedback).into());
    }
    if let Some(feedback) = prey.feedback {
        rows.push(oteryn_client_ui::localization::tr(feedback).into());
    }
    rows.push(tr!("Click to open Task Board").into());
    rows.join("\n")
}
fn project(
    #[cfg(feature = "live-ui")] preview: Option<Res<crate::bevy_shell::preview_mode::Preview>>,
    mut commands: Commands,
    mut owner: NonSendMut<HostOwner>,
    sidebar: Res<Sidebar>,
    skins: Res<Skins>,
    (time, prey_tracker): (Res<Time>, Option<Res<super::PreyTracker>>),
    mut state: ResMut<State>,
    mut texts: Query<&mut Text>,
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
    if watched && !state.watched {
        // A tracker just opened shows what the server knows now.
        state.next_refresh = Duration::ZERO;
    }
    state.watched = watched;
    // Before the server admits one of them there is nothing to ask, and no turn to spend on it.
    let admitted = prey.selected || board.selected;
    if admitted && time.elapsed() >= state.next_refresh {
        let refresh = if watched { REFRESH } else { HIDDEN_REFRESH };
        state.next_refresh = time.elapsed().saturating_add(refresh);
        state.due = [true; 2];
    }
    // Read-only queries use the existing capability and pending guards. Do not
    // interrupt selections or confirmation flows in either full editor.
    state.due[0] &= board.selected && !board.open;
    state.due[1] &= prey.selected && !prey.open;
    // While the player walks, only one answer comes in before the next step is due.
    if state.due[0] && play.link.quiet_read() {
        state.due[0] = false;
        play.link
            .task_board_full_request(task_board::FullIntent::Refresh);
    }
    if state.due[1] && play.link.quiet_read() {
        state.due[1] = false;
        play.link.prey_request(prey::Intent::Refresh);
    }
    // The queries above also feed the prey tracker, so they go on while this one is hidden.
    if !visible {
        if let Some(root) = state.root.take() {
            commands.entity(root).despawn();
            state.parts.clear();
            state.label = None;
        }
        return;
    }
    let items: Vec<u32> = board
        .weekly
        .iter()
        .flat_map(|reply| &reply.weekly.deliveries)
        .map(|task| task.item)
        .collect();
    let names = play.link.item_names_in_a_gap(&items);
    let server_time = super::prey::server_time_at(&play.link, Instant::now());
    let text = if state.collapsed {
        String::new()
    } else {
        content(&board, &prey, &names, server_time)
    };
    if state.root.is_some() && state.label.is_none() == state.collapsed {
        if state.text == text {
            return;
        }
        if let Some(mut shown) = state.label.and_then(|label| texts.get_mut(label).ok()) {
            shown.0.clone_from(&text);
            state.text = text;
            return;
        }
    }
    for part in state.parts.drain(..) {
        commands.entity(part).try_despawn();
    }
    state.label = None;
    let root = if let Some(root) = state.root {
        root
    } else {
        let root = commands
            .spawn((
                Tracker(owner.generation()),
                Button,
                tracker::panel(&skins),
                sheet::styled(
                    "task_tracker",
                    Node {
                        width: percent(100.),
                        flex_shrink: 0.,
                        flex_direction: FlexDirection::Column,
                        ..default()
                    },
                ),
            ))
            .observe(open_board)
            .id();
        commands.entity(sidebar.right_widgets).add_child(root);
        state.root = Some(root);
        root
    };
    let bar = title_bar(
        &mut commands,
        &skins,
        root,
        owner.generation(),
        state.collapsed,
    );
    state.parts.push(bar);
    if state.collapsed {
        state.text = text;
        return;
    }
    let label = commands
        .spawn(source::text(&text, source::font(skins.font.clone(), false)))
        .try_insert((
            TextLayout::default(),
            // Keep the 11 px face's original 13 px leading, including wrapped
            // lines when the live editor changes the font size.
            bevy::text::LineHeight::RelativeToFont(13. / 11.),
            sheet::styled(
                "task_tracker.text",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(root).add_child(label);
    state.label = Some(label);
    state.parts.push(label);
    for (kind, caption) in [
        (Destination::Weekly, tr!("Open weekly tasks")),
        (Destination::Prey, tr!("Open Prey")),
    ] {
        let button = commands
            .spawn((
                source::button(skins.buttons.clone(), 160.),
                TrackerControl {
                    generation: owner.generation(),
                    kind,
                },
                ChildOf(root),
            ))
            .with_child(source::button_caption(caption, skins.font.clone()))
            .observe(control)
            .id();
        state.parts.push(button);
    }
    state.text = text;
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
