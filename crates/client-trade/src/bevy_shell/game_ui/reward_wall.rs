//! Daily reward catalogue and durable history over the retained capability-182 owner.
pub mod pictures;
mod widgets;
use super::{
    super::{
        owner::{HostOwner, Phase},
        ui::Skins,
    },
    GameModal,
    dialog::{Controls, clear_frame, hold},
    modal::ModalGuard,
    parts::Progress,
};
use bevy::{input_focus::InputFocus, prelude::*, ui_widgets::Activate};
use oteryn_client_ui::daily_reward::{DailyRewardPanel, Intent};
#[derive(Component)]
pub struct DayCell;
#[derive(Component)]
struct ResetClock;
/// A bar with the time to the next daily reward; it is hidden until the server says it.
#[derive(Component)]
pub struct ResetBar;
/// The minutes between two daily rewards.
const CYCLE: u64 = 24 * 60;

fn update_clock(
    owner: NonSend<HostOwner>,
    mut clocks: Query<&mut Text, With<ResetClock>>,
    mut bars: Query<(&mut Progress, &mut Node), With<ResetBar>>,
    time: Res<Time<Real>>,
    mut refreshed: Local<Option<(u64, u64)>>,
) {
    if clocks.is_empty() {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    let countdown = play.link.reward_reset_countdown();
    let now = time.last_update().unwrap_or_else(std::time::Instant::now);
    if let Some((epoch, deadline)) = countdown {
        let reset = (owner.generation(), epoch);
        if now >= deadline && *refreshed != Some(reset) {
            let panel = play.link.daily_reward_panel();
            if play
                .link
                .daily_reward_request_bound(&panel, Intent::Refresh)
            {
                *refreshed = Some(reset);
            }
        }
    }
    let left = countdown.and_then(|(_, deadline)| deadline.checked_duration_since(now));
    for (mut bar, mut node) in &mut bars {
        let display = if left.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
        let (value, text) = left.map_or((0, String::new()), |left| {
            let minutes = left.as_secs().div_ceil(60);
            (minutes.min(CYCLE), hours_minutes(left.as_secs()))
        });
        if bar.value != value || bar.text != text {
            bar.value = value;
            bar.text = text;
        }
    }
    for mut clock in &mut clocks {
        let label = left
            .map(|duration| {
                let minutes = duration.as_millis().div_ceil(60_000);
                let left = time_left(minutes);
                if oteryn_client_ui::localization::current()
                    == oteryn_client_ui::localization::Language::Pl
                {
                    format!("Kolejna nagroda za ok. {left}")
                } else {
                    format!("Reward resets in about {left}")
                }
            })
            .unwrap_or_default();
        if clock.0 != label {
            clock.0 = label;
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Close,
    Collect,
    /// Asks before a token is spent; `Spend` is the answer.
    CollectRemotely,
    Spend,
    KeepToken,
    /// Opens the reward calendar.
    Calendar,
    History,
    Help(Help),
    Offers(&'static str),
    Refresh,
    Wall,
    Preview(u8),
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Help {
    RewardRules,
    Jokers,
    Access,
}
#[derive(Clone, Copy, Component)]
pub struct Control {
    generation: u64,
    pub revision: u64,
    pub kind: Kind,
}
#[derive(Resource, Default)]
struct State {
    generation: u64,
    revision: u64,
    snapshot: Option<DailyRewardPanel>,
    /// What the window shows of the snapshot.
    drawn: Option<DailyRewardPanel>,
    root: Option<Entity>,
    /// The window in the overlay; it stays while its content is drawn again.
    frame: Option<Entity>,
    history: bool,
    rendered_history: bool,
    help: Option<Help>,
    rendered_help: Option<Help>,
    preview: Option<u8>,
    rendered_preview: Option<u8>,
    asking: bool,
    rendered_asking: bool,
    rendered_polish: bool,
    /// Whether the account is Premium, once the server said it.
    premium: Option<bool>,
}
pub fn install(app: &mut App) {
    app.init_resource::<State>()
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .add_systems(Update, (keyboard, project, wait, update_clock).chain());
}
fn preview_only(panel: &DailyRewardPanel, preview: Option<u8>) -> bool {
    preview.is_some_and(|day| {
        panel
            .wall
            .is_none_or(|wall| oteryn_client_ui::daily_reward::cycle_day(wall.lane_day) != day)
    })
}
fn collectable(panel: &DailyRewardPanel) -> bool {
    !panel.pending && waits_for_claim(panel)
}
/// Whether today's reward was not collected, also while the server is asked.
fn waits_for_claim(panel: &DailyRewardPanel) -> bool {
    panel.selected
        && panel
            .wall
            .is_some_and(|wall| wall.claim_enabled && !wall.claimed)
}
pub(super) fn inside(mut entity: Option<Entity>, root: Entity, parents: &Query<&ChildOf>) -> bool {
    while let Some(current) = entity {
        if current == root {
            return true;
        }
        entity = parents.get(current).ok().map(ChildOf::parent);
    }
    false
}
/// The panel as the window shows it. A question on its way changes nothing in a wall that is
/// already there; `wait` stops its buttons.
fn displayed(panel: &DailyRewardPanel) -> DailyRewardPanel {
    let mut shown = panel.clone();
    shown.details_attempted = false;
    shown.returner_pending = None;
    shown.returner_notified = None;
    shown.returner_open = false;
    shown.calendar_open = false;
    if shown.wall.is_some() && shown.details.is_some() {
        shown.pending = false;
        shown.details_pending = false;
        shown.feedback = shown
            .feedback
            .filter(|feedback| !super::shared::says_waiting(feedback));
    }
    shown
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
    let polish =
        oteryn_client_ui::localization::current() == oteryn_client_ui::localization::Language::Pl;
    let drawn = panel.as_ref().map(displayed);
    let premium = owner
        .play
        .as_ref()
        .filter(|_| panel.is_some())
        .and_then(|play| play.link.premium_watch());
    if state.generation == owner.generation()
        && state.drawn == drawn
        && state.history == state.rendered_history
        && state.help == state.rendered_help
        && state.preview == state.rendered_preview
        && state.asking == state.rendered_asking
        && state.rendered_polish == polish
        && state.premium == premium
    {
        // The controls act on what the server said last.
        state.snapshot = panel;
        return;
    }
    if let Some(root) = state.root {
        if inside(focus.get(), root, &parents) {
            focus.clear();
        }
        if state.generation != owner.generation()
            || panel.is_none()
            || state.rendered_polish != polish
        {
            commands.entity(root).despawn();
            state.root = None;
            state.frame = None;
        }
    }
    if state.generation != owner.generation() || panel.is_none() {
        state.history = false;
        state.help = None;
    }
    if state.generation != owner.generation()
        || state
            .snapshot
            .as_ref()
            .and_then(|p| p.wall)
            .map(|w| w.lane_day)
            != panel.as_ref().and_then(|p| p.wall).map(|w| w.lane_day)
    {
        state.preview = None;
    }
    if state.generation != owner.generation()
        || panel.as_ref().is_none_or(|p| !p.remote_claim_available())
    {
        state.asking = false;
    }
    state.rendered_asking = state.asking;
    state.rendered_polish = polish;
    state.premium = premium;
    state.rendered_preview = state.preview;
    state.generation = owner.generation();
    let Some(revision) = state.revision.checked_add(1) else {
        return;
    };
    state.revision = revision;
    state.snapshot = panel;
    state.rendered_history = state.history;
    state.rendered_help = state.help;
    state.drawn = drawn;
    if state.drawn.is_some() {
        if let Some(frame) = state.frame {
            clear_frame(&mut commands, frame);
        } else {
            let (root, frame) = widgets::shell(&mut commands, &skins);
            state.root = Some(root);
            state.frame = Some(frame);
        }
    }
    if let (Some(panel), Some(frame)) = (&state.drawn, state.frame) {
        widgets::build(
            &mut commands,
            &skins,
            frame,
            panel,
            (state.history, state.help),
            (state.preview, state.asking, state.premium),
            Control {
                generation: state.generation,
                revision,
                kind: Kind::Close,
            },
        );
    }
}
/// The buttons that ask the server wait for its last answer.
fn wait(mut commands: Commands, state: Res<State>, controls: Controls<Control>) {
    let pending = state.snapshot.as_ref().is_some_and(|panel| panel.pending);
    hold(&mut commands, &controls, |control| {
        pending
            && matches!(
                control.kind,
                Kind::Collect | Kind::CollectRemotely | Kind::Refresh
            )
    });
}
fn perform(owner: &HostOwner, state: &mut State, control: Control) {
    if control.generation != owner.generation()
        || control.revision != state.revision
        || owner.phase != Phase::Playing
        || owner.input_locked()
    {
        return;
    }
    let (Some(play), Some(expected)) = (&owner.play, &state.snapshot) else {
        return;
    };
    if play.link.daily_reward_panel() != *expected {
        return;
    }
    // The question lies over the wall: nothing below it changes what OK confirms.
    if state.asking && !matches!(control.kind, Kind::Spend | Kind::KeepToken | Kind::Close) {
        return;
    }
    match control.kind {
        Kind::Close => play.link.daily_reward_close(),
        Kind::Calendar => play.link.reward_calendar_open(),
        // The tile of today collects the reward; every other one only shows it.
        Kind::Preview(day) if !preview_only(expected, Some(day)) && collectable(expected) => {
            state.preview = None;
            if !play.view.gameplay_input_blocked(&play.link) {
                play.link
                    .daily_reward_request_bound(expected, Intent::Claim);
            }
        }
        Kind::Preview(day)
            if !preview_only(expected, Some(day))
                && expected.selected
                && !expected.pending
                && expected.remote_claim_available() =>
        {
            state.preview = None;
            state.asking = true;
        }
        Kind::KeepToken => state.asking = false,
        Kind::Preview(day) => {
            if !state.history
                && state.help.is_none()
                && expected.details.is_some()
                && (1..=oteryn_client_ui::daily_reward::CYCLE_DAYS).contains(&day)
            {
                state.preview = Some(day);
            }
        }
        Kind::History | Kind::Wall => {
            state.preview = None;
            state.history = control.kind == Kind::History;
            state.help = None;
        }
        Kind::Help(help) => {
            state.preview = None;
            state.history = false;
            state.help = (state.help != Some(help)).then_some(help);
        }
        Kind::Offers(search) => {
            if play.link.open_reward_store_offers(search) {
                play.link.daily_reward_close();
            }
        }
        Kind::Refresh | Kind::Collect | Kind::CollectRemotely | Kind::Spend => {
            if (control.kind != Kind::Refresh && preview_only(expected, state.preview))
                || play.view.gameplay_input_blocked(&play.link)
            {
                return;
            }
            let intent = match control.kind {
                Kind::Collect if collectable(expected) => Intent::Claim,
                Kind::CollectRemotely if expected.remote_claim_available() => {
                    state.asking = true;
                    return;
                }
                Kind::Spend if state.asking && expected.remote_claim_available() => {
                    state.asking = false;
                    Intent::RemoteClaim
                }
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
            kind: if state.asking {
                Kind::KeepToken
            } else {
                Kind::Close
            },
        };
        perform(&owner, &mut state, control);
    }
}

/// Whole hours and the minutes over them.
fn time_left(minutes: u128) -> String {
    match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}
/// The time on a bar, as `formatCountdownHHMM` of `game_rewardwall.lua` writes it.
fn hours_minutes(seconds: u64) -> String {
    if seconds < 60 {
        return String::from("< 1 min");
    }
    let minutes = seconds.div_ceil(60);
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_bar_tells_hours_and_minutes() {
        let told = [59, 60, 180, 72_540].map(super::hours_minutes);
        assert_eq!(told, ["< 1 min", "00:01", "00:03", "20:09"]);
    }

    #[test]
    fn the_reset_time_is_told_in_hours_and_minutes() {
        let told = [3, 60, 1210].map(super::time_left);
        assert_eq!(told, ["3 min", "1 h", "20 h 10 min"]);
    }
}
