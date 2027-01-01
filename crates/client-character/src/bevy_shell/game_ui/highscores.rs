//! Highscores presentation over the retained snapshot and request owner.
pub mod dropdown;
use crate::bevy_shell::ui::sheet;
use oteryn_client_runtime::highscores::catalogue::BattlEyeStatus as Protection;
#[cfg(test)]
#[path = "../../features/0009-highscores/tests/e2e_s11.rs"]
mod e2e_s11;
#[cfg(test)]
mod live_tests;
mod model;
mod retry;
#[cfg(test)]
pub mod tests;
pub mod widgets;
use super::{
    GameModal,
    dialog::{Controls, hold},
    modal::ModalGuard,
};
use crate::bevy_shell::{owner::HostOwner, ui::Skins};
use bevy::{prelude::*, ui_widgets::Activate};
use model::{Draft, pick, request_action, table_rows, updated_text};
use oteryn_client_ui::highscores::{Action as Request, HighscoresPanel};
use oteryn_client_ui_bevy as source;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Menu(dropdown::Filter),
    Protection(Option<Protection>),
    PickCategory(u32),
    PickVocation(u32),
    Dismiss,
    Close,
    First,
    Last,
    Next,
    Own,
    Previous,
    Submit,
    World(Option<oteryn_client_runtime::highscores::wire::WorldId>),
    WorldType(Option<oteryn_client_runtime::highscores::catalogue::WorldType>),
}
#[derive(Component, Clone, Copy)]
pub struct Action {
    pub generation: u64,
    pub revision: u64,
    pub kind: Kind,
}
#[derive(Component)]
struct Overlay;
#[derive(Component)]
struct Updated;
#[derive(Component)]
struct ResultTable;
#[derive(Resource, Default)]
struct State {
    generation: Option<u64>,
    revision: u64,
    seen: Option<HighscoresPanel>,
    /// What the window shows of `seen`.
    drawn: Option<HighscoresPanel>,
    worlds: Vec<(oteryn_client_runtime::highscores::wire::WorldId, String)>,
    frame: Option<Entity>,
    body: Option<Entity>,
    table: Option<model::TableKey>,
    seek: Option<(Kind, u64)>,
    reveal_own: bool,
    language: Option<oteryn_client_ui::localization::Language>,
    retry: retry::Backoff,
    protection: Option<Protection>,
    menu: Option<(dropdown::Filter, Entity)>,
    pending: Option<(Action, Entity)>,
    /// The filters picked in the window. They are asked for only on Submit; `None` when the window
    /// shows the filters of the list.
    draft: Option<Draft>,
}
pub fn install(app: &mut App) {
    app.init_resource::<State>()
        .add_systems(Startup, setup.after(super::setup))
        .add_systems(Update, (keyboard, project, wait).chain())
        .add_systems(PostUpdate, finish);
}
fn setup(mut commands: Commands) {
    commands.spawn((
        Overlay,
        GameModal,
        crate::bevy_shell::ui::window_layout::WindowLayer("highscores"),
        GlobalZIndex(158),
        sheet::styled(
            "highscores.overlay",
            Node {
                display: Display::None,
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ),
    ));
}
/// The buttons that ask for a list wait for the last answer.
fn wait(mut commands: Commands, state: Res<State>, controls: Controls<Action>) {
    let pending = state.seen.as_ref().is_some_and(|panel| panel.pending);
    hold(&mut commands, &controls, |action| {
        pending
            && matches!(
                action.kind,
                Kind::First | Kind::Last | Kind::Next | Kind::Own | Kind::Previous | Kind::Submit
            )
    });
}
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skin: Res<Skins>,
    mut state: ResMut<State>,
    mut overlay: Query<(Entity, &mut Node), With<Overlay>>,
    mut updated: Query<&mut Text, With<Updated>>,
    table: Query<&ScrollPosition, With<ResultTable>>,
) {
    let Ok((overlay, mut node)) = overlay.single_mut() else {
        return;
    };
    let generation = owner.generation();
    let panel = owner
        .play
        .as_ref()
        .filter(|_| owner.controls.highscores_generation == Some(generation))
        .map(|play| play.link.highscores_panel());
    if state.generation != Some(generation) || panel.is_none() {
        if let Some(frame) = state.frame.take() {
            commands.entity(frame).despawn();
        }
        *state = State {
            generation: Some(generation),
            ..default()
        };
    }
    let Some(panel) = panel else {
        if node.display != Display::None {
            node.display = Display::None;
        }
        return;
    };
    if node.display != Display::Flex {
        node.display = Display::Flex;
    }
    if let Some(request) = state.retry.poll(&panel, std::time::Instant::now())
        && let Some(play) = &owner.play
    {
        play.link.highscores_request(request);
    }
    if let Some((kind, snapshot_id)) = state.seek
        && panel.busy_retry.is_none()
        && !panel.pending
    {
        if panel.feedback.is_none()
            && panel
                .reply
                .as_ref()
                .is_some_and(|reply| reply.snapshot_id == snapshot_id)
            && let Some(action) = request_action(&panel, kind)
            && let Some(play) = &owner.play
        {
            play.link.highscores_request(action);
        } else {
            state.seek = None;
        }
    }
    let language = oteryn_client_ui::localization::current();
    if state.language != Some(language) {
        state.language = Some(language);
        state.seen = None;
        if let Some(frame) = state.frame.take() {
            commands.entity(frame).despawn();
            state.body = None;
        }
    }
    if state.frame.is_none() {
        state.worlds = owner
            .selection
            .known_worlds()
            .iter()
            .filter_map(|(id, name)| {
                oteryn_client_ui::highscores::parse_world(id)
                    .flatten()
                    .map(|id| (id, name.clone()))
            })
            .collect();
    }
    let now = now_millis();
    let settled = !panel.pending && panel.busy_retry.is_none();
    let drawn = panel.displayed();
    if state.seen.is_some()
        && state.drawn.as_ref() == Some(&drawn)
        && !(settled && state.reveal_own)
    {
        let value = updated_text(&panel, now);
        for mut text in &mut updated {
            if text.0 != value {
                text.0.clone_from(&value);
            }
        }
        // The controls act on what the server said last.
        if state.seen.as_ref() != Some(&panel) {
            state.seen = Some(panel);
        }
        return;
    }
    state.menu = None;
    state.revision = state.revision.wrapping_add(1);
    // The buttons of the old body are gone; the player still wants to close.
    state.pending = state
        .pending
        .take()
        .filter(|(action, _)| action.kind == Kind::Close)
        .map(|(action, entity)| (action, state.frame.unwrap_or(entity)));
    let action = Action {
        generation,
        revision: state.revision,
        kind: Kind::Close,
    };
    let frame = *state
        .frame
        .get_or_insert_with(|| widgets::frame(&mut commands, &skin, overlay));
    if let Some(body) = state.body.take() {
        commands.entity(body).despawn();
    }
    let reveal_own = settled && std::mem::take(&mut state.reveal_own);
    // A refresh of the same page keeps the reader's place; another page or filter starts at the top.
    let key = model::table_key(&panel);
    let offset = if reveal_own {
        widgets::result_offset(&panel, true)
    } else if state.table == Some(key) {
        table.single().map_or(0., |position| position.0.y)
    } else {
        0.
    };
    state.table = Some(key);
    // A list that is already there stays while the next one is asked for; `wait` stops its buttons.
    let mut shown = panel.clone();
    shown.pending &= shown.reply.is_none();
    let chosen = Draft::shown(state.draft, &shown);
    state.body = Some(widgets::body(
        &mut commands,
        &skin,
        frame,
        action,
        &shown,
        &chosen,
        &state.worlds,
        state.protection,
        now,
        offset,
    ));
    state.seen = Some(panel);
    state.drawn = Some(drawn);
}
fn activate(
    event: On<Activate>,
    actions: Query<&Action>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    if guard.allows(event.entity)
        && let Ok(action) = actions.get(event.entity)
    {
        state.pending = Some((*action, event.entity));
    }
}
fn keyboard(
    mut events: MessageReader<bevy::input::keyboard::KeyboardInput>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    for event in events.read() {
        if event.state != bevy::input::ButtonState::Pressed || event.repeat {
            continue;
        }
        let Some(frame) = state.frame.filter(|frame| guard.allows(*frame)) else {
            continue;
        };
        let kind = match event.key_code {
            KeyCode::Escape if state.menu.is_some() => Kind::Dismiss,
            KeyCode::Escape => Kind::Close,
            _ => continue,
        };
        state.pending = Some((
            Action {
                generation: owner.generation(),
                revision: state.revision,
                kind,
            },
            frame,
        ));
    }
}
fn finish(
    mut commands: Commands,
    skin: Res<Skins>,
    parents: Query<&ChildOf>,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    let Some((action, entity)) = state.pending.take() else {
        return;
    };
    if !guard.allows(entity)
        || owner.input_locked()
        || action.generation != owner.generation()
        || state.generation != Some(action.generation)
        || (action.revision != state.revision && action.kind != Kind::Close)
        || owner.controls.highscores_generation != Some(action.generation)
    {
        return;
    }
    if action.kind == Kind::Close {
        if let Some(play) = &owner.play {
            play.link.highscores_close();
        }
        owner.controls.highscores_generation = None;
        state.seek = None;
        return;
    }
    let Some(play) = &owner.play else { return };
    let panel = play.link.highscores_panel();
    if state.seen.as_ref() != Some(&panel) {
        return;
    }
    let previous = state.menu.take().map(|(filter, popup)| {
        commands.entity(popup).despawn();
        filter
    });
    match action.kind {
        Kind::Menu(filter) => {
            if previous != Some(filter)
                && panel.selected
                && let Ok(parent) = parents.get(entity)
            {
                let popup = dropdown::open(
                    &mut commands,
                    &skin,
                    parent.parent(),
                    action,
                    filter,
                    &Draft::shown(state.draft, &panel),
                    &state,
                );
                state.menu = Some((filter, popup));
            }
            return;
        }
        Kind::Protection(status) => {
            if previous == Some(dropdown::Filter::Protection) && state.protection != status {
                state.protection = status;
                state.seen = None;
            }
            return;
        }
        Kind::Dismiss => return,
        Kind::PickCategory(_) if previous != Some(dropdown::Filter::Category) => return,
        Kind::PickVocation(_) if previous != Some(dropdown::Filter::Vocation) => return,
        kind @ (Kind::PickCategory(_)
        | Kind::PickVocation(_)
        | Kind::World(_)
        | Kind::WorldType(_)) => {
            // A pick changes only what the window shows; Submit asks for the list.
            let shown = Draft::shown(state.draft, &panel);
            if let Some(draft) = pick(&shown, kind)
                && draft != Draft::of(&shown)
            {
                state.draft = Some(draft);
                state.seen = None;
            }
            return;
        }
        _ => {}
    }
    state.retry = default();
    let kind = action.kind;
    let asked = if kind == Kind::Submit {
        Draft::shown(state.draft, &panel)
    } else {
        panel.clone()
    };
    if let Some(request) = request_action(&asked, kind) {
        state.seek = panel
            .reply
            .as_ref()
            .filter(|_| matches!(kind, Kind::First | Kind::Last))
            .map(|reply| (kind, reply.snapshot_id));
        state.reveal_own = kind == Kind::Own;
        if state.reveal_own {
            // A same-page response can arrive before projection observes pending.
            state.seen = None;
        }
        play.link.highscores_request(request);
        if kind == Kind::Submit
            && Draft::of(&play.link.highscores_panel()) == Draft::of(&asked)
            && state.draft.take().is_some()
        {
            // The panel holds the picked filters now; a request that was not taken keeps them here.
            state.seen = None;
        }
    }
}
fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|duration| i64::try_from(duration.as_millis()).ok())
        .unwrap_or(0)
}
