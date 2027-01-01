//! Coin views, review and retry project the retained MARKET_V1 coin owner.
mod widgets;
use super::{
    super::{
        owner::{HostOwner, Phase},
        ui::Skins,
    },
    GameModal,
    dialog::{Controls, clear_frame, hold},
    modal::ModalGuard,
};
use bevy::{
    input::keyboard::KeyboardInput, input_focus::InputFocus, prelude::*, text::EditableText,
    ui::InteractionDisabled, ui_widgets::Activate,
};
use oteryn_client_ui::market::CoinPanel;
use oteryn_client_ui_bevy as source;
#[derive(Component)]
struct Field(usize);
#[derive(Component)]
struct Control {
    generation: u64,
    binding: usize,
    revision: u64,
    action: Option<usize>,
}
#[derive(Resource, Default)]
struct State {
    generation: u64,
    binding: usize,
    revision: u64,
    seen: Option<CoinPanel>,
    /// What the window shows of `seen`.
    drawn: Option<CoinPanel>,
    root: Option<Entity>,
    /// The window in the overlay; it stays while its content is drawn again.
    frame: Option<Entity>,
}
pub fn install(app: &mut App) {
    app.init_resource::<State>()
        .add_message::<KeyboardInput>()
        .add_systems(Update, (keyboard, project, wait).chain());
}
fn available(owner: &HostOwner) -> bool {
    owner.phase == Phase::Playing
        && !owner.input_locked()
        && owner
            .play
            .as_ref()
            .is_some_and(|play| !play.view.gameplay_input_blocked(&play.link))
}
fn keyboard(
    mut events: MessageReader<KeyboardInput>,
    owner: NonSend<HostOwner>,
    state: Res<State>,
    guard: ModalGuard,
) {
    if events.read().any(|event| {
        event.key_code == KeyCode::Escape
            && event.state == bevy::input::ButtonState::Pressed
            && !event.repeat
    }) && available(&owner)
        && state.generation == owner.generation()
        && state.root.is_some_and(|root| guard.allows(root))
        && let (Some(play), Some(panel)) = (&owner.play, &state.seen)
    {
        play.link.coin_market_close_bound(state.binding, panel);
    }
}
fn activate(
    event: On<Activate>,
    controls: Query<(&Control, Has<InteractionDisabled>)>,
    fields: Query<(&Field, &EditableText)>,
    owner: NonSend<HostOwner>,
    state: Res<State>,
    guard: ModalGuard,
) {
    let Ok((control, false)) = controls.get(event.entity) else {
        return;
    };
    if !guard.allows(event.entity)
        || !available(&owner)
        || control.generation != owner.generation()
        || control.generation != state.generation
        || control.binding != state.binding
        || control.revision != state.revision
    {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    let Some(panel) = &state.seen else {
        return;
    };
    let Some(action) = control.action else {
        play.link.coin_market_close_bound(control.binding, panel);
        return;
    };
    let mut values = panel.fields.clone();
    for (field, text) in &fields {
        if super::super::pending_text::editing(text) {
            return;
        }
        if field.0 < 3 {
            values[field.0] = text.value().to_string();
        }
    }
    play.link
        .coin_market_bound(control.binding, panel, action, values);
}
/// The panel as the window shows it. A question on its way changes nothing under rows that are
/// already there, where the last answer stays until the next one; `wait` stops the buttons.
fn displayed(panel: &CoinPanel, before: Option<&CoinPanel>) -> CoinPanel {
    let mut shown = panel.clone();
    if shown.view.is_some()
        && let Some(before) = before
    {
        shown.pending = None;
        if super::shared::says_waiting(&shown.feedback) {
            shown.feedback.clone_from(&before.feedback);
        }
    }
    shown
}
/// Every button but Close waits for the last answer.
fn wait(mut commands: Commands, state: Res<State>, controls: Controls<Control>) {
    let pending = (state.seen.as_ref()).is_some_and(|panel| panel.pending.is_some());
    hold(&mut commands, &controls, |control| {
        pending && control.action.is_some()
    });
}
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    mut focus: ResMut<InputFocus>,
    fields: Query<(), With<Field>>,
) {
    let panel = owner
        .play
        .as_ref()
        .filter(|_| available(&owner))
        .and_then(|play| play.link.coin_market_snapshot());
    let binding = panel.as_ref().map_or(0, |(binding, _)| *binding);
    let panel = panel.map(|(_, panel)| panel);
    let same_owner = state.binding == binding && state.generation == owner.generation();
    let before = state.drawn.as_ref().filter(|_| same_owner);
    let drawn = panel.as_ref().map(|panel| displayed(panel, before));
    if same_owner && state.drawn == drawn {
        state.seen = panel;
        return;
    }
    if focus.get().is_some_and(|entity| fields.contains(entity)) {
        focus.clear();
    }
    if (!same_owner || panel.is_none())
        && let Some(root) = state.root.take()
    {
        commands.entity(root).despawn();
        state.frame = None;
    }
    state.binding = binding;
    state.generation = owner.generation();
    state.revision = state.revision.wrapping_add(1);
    state.seen = panel;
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
        widgets::build(&mut commands, &skins, frame, &state, panel);
    }
}
