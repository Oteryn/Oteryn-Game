//! Portable confirmation for the existing accepted AskBeforeExit preference.
use super::{
    game_ui::{GameModal, modal::ModalGuard},
    owner::HostOwner,
    ui::Skins,
};
use bevy::{
    input_focus::{InputFocus, tab_navigation::TabGroup},
    prelude::*,
    ui_widgets::Activate,
    window::{PrimaryWindow, WindowCloseRequested},
};
use std::time::{Duration, Instant};

#[cfg(test)]
mod player_click_tests;
mod template;
#[cfg(test)]
mod tests;
mod widgets;

/// How long an exit from the game waits for the server to end the session before the client closes.
const LOGOUT_WAIT: Duration = Duration::from_millis(500);

#[derive(Resource, Default)]
struct State {
    next: u64,
    pending: Option<u64>,
    closing: bool,
    /// The exit asked the server for the logout and closes the client then at the latest.
    leaving: Option<Instant>,
    rendered: Option<u64>,
    /// Whether the drawn question was about a character in the game, and of which session.
    asked_for: Option<(bool, u64)>,
    panel: Option<Entity>,
}
#[derive(Component)]
struct Overlay;
#[derive(Component, Clone, Copy)]
struct Reply {
    id: u64,
    confirm: bool,
}

pub(super) fn install(app: &mut App) {
    app.init_resource::<template::Template>();
    #[cfg(feature = "live-ui")]
    template::watch(app);
    app.init_resource::<State>()
        .add_message::<WindowCloseRequested>()
        .add_message::<AppExit>()
        .add_systems(Startup, widgets::setup.after(super::ui::setup))
        .add_systems(PreUpdate, (close_requests, widgets::project).chain())
        .add_systems(
            Update,
            (keyboard, leave, widgets::project)
                .chain()
                .before(super::input::RouteInput),
        );
}
fn close_requests(
    mut requests: MessageReader<WindowCloseRequested>,
    primary: Query<(), With<PrimaryWindow>>,
    mut state: ResMut<State>,
    mut owner: NonSendMut<HostOwner>,
    mut exit: MessageWriter<AppExit>,
) {
    for request in requests.read() {
        if !primary.contains(request.window) || state.closing || state.leaving.is_some() {
            continue;
        }
        if !owner.settings.preferences.miscellaneous.confirm_exit
            || owner.phase == super::owner::Phase::Closed
        {
            log_out_and_finish(&mut state, &mut owner, &mut exit);
        } else if state.pending.is_none()
            && let Some(id) = state.next.checked_add(1)
        {
            state.next = id;
            state.pending = Some(id);
            owner.route_input(
                &[oteryn_input_actions::NormalizedInputEvent::DeviceLost],
                true,
            );
        }
    }
}
fn finish(state: &mut State, owner: &mut HostOwner, exit: &mut MessageWriter<AppExit>) {
    if state.closing {
        return;
    }
    state.closing = true;
    state.pending = None;
    owner.close();
    exit.write(AppExit::Success);
}
fn respond(
    reply: Reply,
    state: &mut State,
    owner: &mut HostOwner,
    exit: &mut MessageWriter<AppExit>,
) {
    if state.closing || state.pending != Some(reply.id) {
        return;
    }
    state.pending = None;
    if !reply.confirm {
        return;
    }
    log_out_and_finish(state, owner, exit);
}
fn log_out_and_finish(state: &mut State, owner: &mut HostOwner, exit: &mut MessageWriter<AppExit>) {
    if owner.phase == super::owner::Phase::Playing
        && let Some(play) = &owner.play
    {
        // As OTClient: a safe logout, which the server may refuse in a fight, then the end.
        play.link.request_logout();
        state.leaving = Some(Instant::now() + LOGOUT_WAIT);
        return;
    }
    finish(state, owner, exit);
}
fn leave(
    mut state: ResMut<State>,
    mut owner: NonSendMut<HostOwner>,
    mut exit: MessageWriter<AppExit>,
) {
    if let Some(deadline) = state.leaving
        && (owner.phase != super::owner::Phase::Playing || Instant::now() >= deadline)
    {
        state.leaving = None;
        finish(&mut state, &mut owner, &mut exit);
    }
}
fn activate(
    event: On<Activate>,
    replies: Query<&Reply>,
    guard: ModalGuard,
    mut state: ResMut<State>,
    mut owner: NonSendMut<HostOwner>,
    mut exit: MessageWriter<AppExit>,
) {
    if guard.allows(event.entity)
        && let Ok(reply) = replies.get(event.entity)
    {
        respond(*reply, &mut state, &mut owner, &mut exit);
    }
}
fn keyboard(
    mut keys: MessageReader<bevy::input::keyboard::KeyboardInput>,
    overlays: Query<Entity, With<Overlay>>,
    guard: ModalGuard,
    mut state: ResMut<State>,
    mut owner: NonSendMut<HostOwner>,
    mut exit: MessageWriter<AppExit>,
) {
    let Some(id) = state.pending else {
        keys.clear();
        return;
    };
    if !overlays.iter().any(|entity| guard.allows(entity)) {
        keys.clear();
        return;
    }
    if keys.read().any(|key| {
        key.key_code == KeyCode::Escape
            && key.state == bevy::input::ButtonState::Pressed
            && !key.repeat
    }) {
        respond(
            Reply { id, confirm: false },
            &mut state,
            &mut owner,
            &mut exit,
        );
    }
}
