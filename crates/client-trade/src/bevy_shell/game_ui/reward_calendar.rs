//! The 30-day reward calendar over the retained daily reward panel. The server has neither a
//! message nor a command for it yet: a game never shows the window, and Claim only says so.
#[cfg(any(test, feature = "test-support", feature = "live-ui"))]
pub mod sample;
mod widgets;
mod words;
use super::{
    super::{
        owner::{HostOwner, Phase},
        ui::{Skins, sheet},
    },
    GameModal,
    dialog::clear_frame,
    modal::ModalGuard,
    reward_wall::inside,
};
use bevy::{input_focus::InputFocus, prelude::*, ui_widgets::Activate};
use oteryn_client_ui::{
    daily_reward::{Calendar, DayState, seconds_left},
    localization::{Language, current},
};
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Close,
    /// The place of the day in the calendar.
    Claim(usize),
}
#[derive(Clone, Copy, Component)]
pub struct Control {
    generation: u64,
    revision: u64,
    pub kind: Kind,
}
/// The time that a day can still be claimed, or after which it opens.
#[derive(Component)]
pub struct Countdown {
    seconds: u64,
    received: Instant,
    open: bool,
}
/// The line that answers a click on Claim.
#[derive(Component)]
pub struct Notice;
/// Less than this is shown as a short time.
const DAY: u64 = 24 * 60 * 60;

#[derive(Resource, Default)]
struct State {
    generation: u64,
    revision: u64,
    drawn: Option<Calendar>,
    root: Option<Entity>,
    /// The window in the overlay; it stays while its content is drawn again.
    frame: Option<Entity>,
    language: Language,
    /// Whether the player asked for a reward that the server cannot give.
    refused: bool,
}

pub fn install(app: &mut App) {
    app.init_resource::<State>()
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .add_systems(Update, (keyboard, project, tick, notice).chain());
}

fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    mut focus: ResMut<InputFocus>,
    parents: Query<&ChildOf>,
) {
    let calendar = owner
        .play
        .as_ref()
        .filter(|_| owner.phase == Phase::Playing)
        .and_then(|play| play.link.reward_calendar());
    let language = current();
    let same_window = state.generation == owner.generation() && state.language == language;
    if same_window && state.drawn == calendar {
        return;
    }
    if let Some(root) = state.root {
        if inside(focus.get(), root, &parents) {
            focus.clear();
        }
        if !same_window || calendar.is_none() {
            commands.entity(root).despawn();
            state.root = None;
            state.frame = None;
        }
    }
    let Some(revision) = state.revision.checked_add(1) else {
        return;
    };
    state.revision = revision;
    state.generation = owner.generation();
    state.language = language;
    state.refused = false;
    state.drawn = calendar;
    if state.drawn.is_some() {
        if let Some(frame) = state.frame {
            clear_frame(&mut commands, frame);
        } else {
            let (root, frame) = widgets::shell(&mut commands, &skins);
            state.root = Some(root);
            state.frame = Some(frame);
        }
    }
    if let (Some(calendar), Some(frame)) = (&state.drawn, state.frame) {
        let control = Control {
            generation: state.generation,
            revision,
            kind: Kind::Close,
        };
        widgets::build(&mut commands, &skins, frame, calendar, control);
    }
}

/// Changes only the times and their colours, so that the cards and their buttons stay.
fn tick(time: Res<Time<Real>>, mut texts: Query<(&Countdown, &mut Text, &mut TextColor)>) {
    if texts.is_empty() {
        return;
    }
    let now = time.last_update().unwrap_or_else(Instant::now);
    for (countdown, mut text, mut color) in &mut texts {
        let left = seconds_left(countdown.seconds, countdown.received, now);
        let label = clock(left);
        if text.0 == label {
            continue;
        }
        text.0 = label;
        let look = if !countdown.open {
            sheet::text_color("reward_calendar.time.next")
        } else if left < DAY {
            sheet::text_color("reward_calendar.time.short")
        } else {
            sheet::text_color("reward_calendar.time.long")
        };
        if *color != look {
            *color = look;
        }
    }
}

fn notice(state: Res<State>, mut lines: Query<&mut Text, With<Notice>>) {
    let wanted = if state.refused { words::refused() } else { "" };
    for mut line in &mut lines {
        if line.0 != wanted {
            line.0 = wanted.into();
        }
    }
}

fn perform(owner: &HostOwner, state: &mut State, control: Control) {
    if control.generation != owner.generation()
        || control.revision != state.revision
        || owner.phase != Phase::Playing
        || owner.input_locked()
    {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    match control.kind {
        Kind::Close => play.link.reward_calendar_close(),
        // There is no command to send, so the day stays as the server told it.
        Kind::Claim(index) => {
            let day = state.drawn.as_ref().and_then(|drawn| drawn.days.get(index));
            if day.is_some_and(|day| matches!(day.state, DayState::Open { .. })) {
                state.refused = true;
            }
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
    if !state.root.is_some_and(|root| guard.allows(root)) {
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

/// Hours, minutes and seconds; a reward waits for up to 48 hours.
fn clock(seconds: u64) -> String {
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    format!("{hours:02}:{minutes:02}:{:02}", seconds % 60)
}
