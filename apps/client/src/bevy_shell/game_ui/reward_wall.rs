//! Daily reward catalogue and durable history over the retained capability-182 owner.
#[cfg(test)]
mod tests;
mod widgets;
use super::{
    super::{
        owner::{HostOwner, Phase},
        ui::Skins,
    },
    GameModal,
    modal::ModalGuard,
};
use bevy::{input_focus::InputFocus, prelude::*, ui_widgets::Activate};
use oteryn_client_ui::daily_reward::{DailyRewardPanel, Intent};
#[derive(Component)]
struct DayCell;
#[derive(Component)]
struct ResetClock;

fn update_clock(
    owner: NonSend<HostOwner>,
    mut clocks: Query<&mut Text, With<ResetClock>>,
    time: Res<Time<Real>>,
    mut running: Local<Option<(u64, std::time::Instant)>>,
) {
    if clocks.is_empty() {
        *running = None;
        return;
    }
    let Some(play) = &owner.play else {
        *running = None;
        return;
    };
    let deadline = play.link.reward_reset_deadline();
    let now = time.last_update().unwrap_or_else(std::time::Instant::now);
    if let Some(time) = deadline {
        if time > now {
            *running = Some((owner.generation(), time));
        } else if *running == Some((owner.generation(), time)) {
            let panel = play.link.daily_reward_panel();
            if play
                .link
                .daily_reward_request_bound(&panel, Intent::Refresh)
            {
                *running = None;
            }
        }
    } else {
        *running = None;
    }
    for mut clock in &mut clocks {
        let label = deadline
            .and_then(|deadline| deadline.checked_duration_since(now))
            .map(|duration| {
                let minutes = duration.as_millis().div_ceil(60_000);
                format!("Reward resets in about {minutes} min")
            })
            .unwrap_or_default();
        if clock.0 != label {
            clock.0 = label;
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Close,
    Collect,
    CollectRemotely,
    History,
    Help(Help),
    Offers(&'static str),
    Refresh,
    Wall,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Help {
    RewardRules,
    Jokers,
    Access,
}
#[derive(Clone, Copy, Component)]
struct Control {
    generation: u64,
    revision: u64,
    kind: Kind,
}
#[derive(Resource, Default)]
struct State {
    generation: u64,
    revision: u64,
    snapshot: Option<DailyRewardPanel>,
    root: Option<Entity>,
    history: bool,
    rendered_history: bool,
    help: Option<Help>,
    rendered_help: Option<Help>,
}
pub(super) fn install(app: &mut App) {
    app.init_resource::<State>()
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .add_systems(Update, (keyboard, project, update_clock).chain());
}
fn collectable(panel: &DailyRewardPanel) -> bool {
    panel.selected
        && !panel.pending
        && panel
            .wall
            .is_some_and(|wall| wall.claim_enabled && !wall.claimed)
}
fn inside(mut entity: Option<Entity>, root: Entity, parents: &Query<&ChildOf>) -> bool {
    while let Some(current) = entity {
        if current == root {
            return true;
        }
        entity = parents.get(current).ok().map(ChildOf::parent);
    }
    false
}
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    mut focus: ResMut<InputFocus>,
    parents: Query<&ChildOf>,
) {
    let panel = owner
        .play
        .as_ref()
        .filter(|_| owner.phase == Phase::Playing)
        .map(|play| {
            let panel = play.link.daily_reward_panel();
            if panel.open && panel.wall.is_some() && !panel.details_attempted && !panel.pending {
                play.link.daily_reward_details_request();
                play.link.daily_reward_panel()
            } else {
                panel
            }
        })
        .filter(|panel| panel.open);
    if state.generation == owner.generation()
        && state.snapshot == panel
        && state.history == state.rendered_history
        && state.help == state.rendered_help
    {
        return;
    }
    if let Some(root) = state.root.take() {
        if inside(focus.get(), root, &parents) {
            focus.clear();
        }
        commands.entity(root).despawn();
    }
    if state.generation != owner.generation() || panel.is_none() {
        state.history = false;
        state.help = None;
    }
    state.generation = owner.generation();
    let Some(revision) = state.revision.checked_add(1) else {
        return;
    };
    state.revision = revision;
    state.snapshot = panel;
    state.rendered_history = state.history;
    state.rendered_help = state.help;
    if let Some(panel) = &state.snapshot {
        state.root = Some(widgets::build(
            &mut commands,
            &skins,
            panel,
            state.history,
            state.help,
            Control {
                generation: state.generation,
                revision,
                kind: Kind::Close,
            },
        ));
    }
}
fn perform(owner: &HostOwner, state: &mut State, control: Control) {
    if control.generation != owner.generation()
        || control.revision != state.revision
        || owner.phase != Phase::Playing
        || owner.modal_active()
    {
        return;
    }
    let (Some(play), Some(expected)) = (&owner.play, &state.snapshot) else {
        return;
    };
    if play.link.daily_reward_panel() != *expected {
        return;
    }
    match control.kind {
        Kind::Close => play.link.daily_reward_close(),
        Kind::History | Kind::Wall => {
            state.history = control.kind == Kind::History;
            state.help = None;
        }
        Kind::Help(help) => {
            state.history = false;
            state.help = (state.help != Some(help)).then_some(help);
        }
        Kind::Offers(search) => {
            if play.link.open_reward_store_offers(search) {
                play.link.daily_reward_close();
            }
        }
        Kind::Refresh | Kind::Collect | Kind::CollectRemotely => {
            if play.view.gameplay_input_blocked(&play.link) {
                return;
            }
            let intent = match control.kind {
                Kind::Collect if collectable(expected) => Intent::Claim,
                Kind::CollectRemotely if expected.remote_claim_available() => Intent::RemoteClaim,
                Kind::Refresh => Intent::Refresh,
                _ => return,
            };
            play.link.daily_reward_request_bound(expected, intent);
        }
    }
}
fn activate(
    event: On<Activate>,
    controls: Query<&Control>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
) {
    if guard.allows(event.entity)
        && let Ok(control) = controls.get(event.entity)
    {
        perform(&owner, &mut state, *control);
    }
}
fn keyboard(
    mut events: MessageReader<bevy::input::keyboard::KeyboardInput>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
) {
    let Some(root) = state.root else {
        events.clear();
        return;
    };
    if !guard.allows(root) {
        events.clear();
        return;
    }
    if events.read().any(|event| {
        event.key_code == KeyCode::Escape
            && event.state == bevy::input::ButtonState::Pressed
            && !event.repeat
    }) {
        let control = Control {
            generation: state.generation,
            revision: state.revision,
            kind: Kind::Close,
        };
        perform(&owner, &mut state, control);
    }
}
