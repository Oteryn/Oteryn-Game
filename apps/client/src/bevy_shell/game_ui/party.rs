//! Nonmodal Party List dock; every membership change stays in the canonical party owner.
use super::{
    super::{
        owner::{HostOwner, Phase},
        ui::Skins,
    },
    hud_panes::room::RowCap,
    modal::ModalGuard,
};
use crate::play::feature_0042_party::view::PartyViewAction;
use bevy::{
    picking::{events::PointerClick, pointer::PointerButton},
    prelude::*,
    ui::InteractionDisabled,
    ui_widgets::Activate,
};
use oteryn_client_ui::party::{Intent, PartyPanel};
use oteryn_client_ui_bevy as source;
use oteryn_session::EntityRef;
mod combat;
#[cfg(test)]
mod frame_tests;
#[cfg(test)]
mod player_click_tests;
mod rename;
#[cfg(test)]
mod tests;
mod widgets;
/// Dedicated 176px sidebar anchor; only this module owns its children.
#[derive(Component)]
pub(super) struct PartyDock;
#[derive(Clone)]
pub(in crate::bevy_shell) struct Target {
    generation: u64,
    entity: EntityRef,
    name: Option<String>,
    snapshot: PartyPanel,
}
impl Target {
    pub(in crate::bevy_shell) fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }
    pub(in crate::bevy_shell) fn invite_enabled(&self) -> bool {
        invite_allowed(&self.snapshot)
    }
}
fn invite_allowed(panel: &PartyPanel) -> bool {
    panel.selected
        && !panel.busy()
        && panel
            .state
            .as_ref()
            .is_some_and(|state| state.members.is_empty() || panel.is_leader())
}
fn available(owner: &HostOwner) -> bool {
    owner.phase == Phase::Playing
        && !owner.input_locked()
        && owner
            .play
            .as_ref()
            .is_some_and(|play| !play.view.gameplay_input_blocked(&play.link))
}
/// The party target of a menu opened on another player: the player and their shown name.
pub(in crate::bevy_shell) fn context(
    owner: &HostOwner,
    player: Option<(EntityRef, Option<String>)>,
) -> Option<Target> {
    // The menu lies on the game screen, which the open options cover.
    if !available(owner) || owner.modal_active() {
        return None;
    }
    let play = owner.play.as_ref()?;
    let snapshot = play.link.party_panel();
    if !snapshot.selected {
        return None;
    }
    let (entity, name) = player?;
    Some(Target {
        generation: owner.generation(),
        entity,
        name,
        snapshot,
    })
}
pub(in crate::bevy_shell) fn invite(owner: &HostOwner, target: &Target) -> bool {
    if !available(owner)
        || owner.modal_active()
        || target.generation != owner.generation()
        || !target.invite_enabled()
    {
        return false;
    }
    let Some(play) = &owner.play else {
        return false;
    };
    play.view.party_invite(&play.link, target.entity)
}
#[derive(Resource, Default)]
struct State {
    generation: u64,
    serial: u64,
    snapshot: Option<PartyPanel>,
    outgoing: Vec<(EntityRef, String)>,
    root: Option<Entity>,
    rename: Option<rename::Widgets>,
    rename_pending: bool,
    refresh_elapsed: std::time::Duration,
}
#[derive(Clone, Copy, Component)]
struct Control {
    generation: u64,
    serial: u64,
    kind: Kind,
}
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Close,
    Refresh,
    Filter(usize),
    Sort(oteryn_client_ui::party::ListSort),
    Member(u64),
    Invitation(u64),
    Join,
    Revoke(EntityRef),
    Leave,
    Pass,
    Kick,
    Shared,
}
pub(super) fn install(app: &mut App) {
    app.init_resource::<State>()
        .init_resource::<combat::Artwork>()
        .add_systems(Update, project)
        .add_systems(
            PostUpdate,
            rename::finish.after(bevy::text::EditableTextSystems),
        );
}
// The paired dock and control queries are one system parameter; a `SystemParam` type adds nothing.
#[allow(clippy::type_complexity)]
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    (docks, controls): (
        Query<(Entity, Option<&RowCap>), With<PartyDock>>,
        Query<(Entity, &Control)>,
    ),
    mut state: ResMut<State>,
    mut focus: ResMut<bevy::input_focus::InputFocus>,
    (time, mut artwork, mut images): (Res<Time>, ResMut<combat::Artwork>, ResMut<Assets<Image>>),
) {
    let state = &mut *state;
    let mut panel = owner
        .play
        .as_ref()
        .filter(|play| play.link.party_is_open())
        .map(|play| play.link.party_panel());
    if panel.is_none() || state.generation != owner.generation() {
        state.refresh_elapsed = std::time::Duration::ZERO;
    } else {
        state.refresh_elapsed = state.refresh_elapsed.saturating_add(time.delta());
        if state.refresh_elapsed >= std::time::Duration::from_secs(1) {
            state.refresh_elapsed = std::time::Duration::ZERO;
            if available(&owner)
                && let (Some(play), Some(shown)) = (&owner.play, &panel)
                && shown.selected
                && shown.pending.is_none()
            {
                play.link.party_poll();
                panel = Some(play.link.party_panel());
            }
        }
    }
    let outgoing = match (&owner.play, &panel) {
        (Some(play), Some(panel)) if panel.is_leader() => panel
            .outgoing_invitations
            .iter()
            .filter_map(|entity| {
                play.view
                    .party_outgoing_name(*entity)
                    .map(|name| (*entity, name.to_owned()))
            })
            .collect(),
        _ => Vec::new(),
    };
    if state.generation == owner.generation()
        && same_display(&mut state.snapshot, &mut panel)
        && state.outgoing == outgoing
    {
        return;
    }
    if let Some(rename) = state.rename {
        // A live membership refresh rebuilds the dock but retains the in-progress title edit.
        if state.generation == owner.generation()
            && panel.as_ref().is_some_and(|panel| panel.selected)
            && docks.single().is_ok()
        {
            commands.entity(rename.row).remove::<ChildOf>();
        } else {
            if focus.get() == Some(rename.field) {
                focus.clear();
            }
            state.rename = None;
            state.rename_pending = false;
        }
    }
    // A control outlives the rebuild under its identity, so a press held across a refresh
    // still releases on the same action and member.
    let mut kept = Vec::new();
    if state.generation == owner.generation() {
        for (entity, control) in &controls {
            commands.entity(entity).remove::<ChildOf>();
            kept.push((control.kind, entity));
        }
    }
    if let Some(root) = state.root.take() {
        commands.entity(root).despawn();
    }
    state.generation = owner.generation();
    state.serial = state.serial.saturating_add(1);
    state.snapshot = panel;
    state.outgoing = outgoing;
    let (Some(panel), Ok((dock, cap))) = (&state.snapshot, docks.single()) else {
        // The limit of a full sidebar ends with the window.
        for (dock, _) in &docks {
            commands.entity(dock).try_remove::<RowCap>();
        }
        for (_, entity) in kept {
            commands.entity(entity).despawn();
        }
        return;
    };
    let portraits = artwork.images(panel, &mut images);
    let root = widgets::build(
        &mut commands,
        &skins,
        dock,
        (owner.generation(), state.serial),
        panel,
        &state.outgoing,
        cap.map_or(widgets::ROWS, |cap| cap.0),
        &portraits,
        &mut kept,
    );
    for (_, entity) in kept {
        commands.entity(entity).despawn();
    }
    if panel.selected {
        let rename = *state
            .rename
            .get_or_insert_with(|| rename::build(&mut commands, &skins, rename::title(panel)));
        commands.entity(root).add_child(rename.row);
    }
    state.root = Some(root);
}
/// Whether the dock would show both views alike: a roster query in flight and its arrival
/// time change nothing. The ignored fields are set aside for the comparison and restored.
fn same_display(shown: &mut Option<PartyPanel>, next: &mut Option<PartyPanel>) -> bool {
    let (Some(shown), Some(next)) = (shown.as_mut(), next.as_mut()) else {
        return shown.is_none() && next.is_none();
    };
    let aside = |panel: &mut PartyPanel| {
        let pending = if panel.busy() {
            None
        } else {
            panel.pending.take()
        };
        (pending, panel.received_at.take())
    };
    let (shown_aside, next_aside) = (aside(shown), aside(next));
    let same = shown == next;
    for (panel, (pending, received_at)) in [(shown, shown_aside), (next, next_aside)] {
        panel.pending = pending.or(panel.pending.take());
        panel.received_at = received_at;
    }
    same
}
fn member_click(
    mut event: On<PointerClick>,
    controls: Query<(&Control, Has<InteractionDisabled>)>,
    mut owner: NonSendMut<HostOwner>,
    state: Res<State>,
    guard: ModalGuard,
    mut commands: Commands,
) {
    event.propagate(false);
    let Ok((control, disabled)) = controls.get(event.entity) else {
        return;
    };
    if !guard.allows(event.entity)
        || !available(&owner)
        || control.generation != owner.generation()
        || control.serial != state.serial
    {
        return;
    }
    let (Kind::Member(_), Some(_), Some(play)) = (control.kind, &state.snapshot, &mut owner.play)
    else {
        return;
    };
    match event.button {
        PointerButton::Secondary => {
            play.view.secondary_click_cancels_targeting(&play.link);
        }
        PointerButton::Primary if !disabled => {
            commands.trigger(Activate {
                entity: event.entity,
            });
        }
        _ => {}
    }
}
fn activate(
    event: On<Activate>,
    controls: Query<&Control>,
    owner: NonSend<HostOwner>,
    state: Res<State>,
    guard: ModalGuard,
) {
    if !guard.allows(event.entity) || !available(&owner) {
        return;
    }
    let Ok(control) = controls.get(event.entity) else {
        return;
    };
    if control.generation != owner.generation() || control.serial != state.serial {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    if matches!(control.kind, Kind::Close) {
        play.link.party_close();
        return;
    }
    let Some(panel) = &state.snapshot else {
        return;
    };
    let action = match control.kind {
        Kind::Filter(group) => {
            play.link
                .party_list_action(oteryn_client_ui::party::ListAction::ToggleGroup(group));
            return;
        }
        Kind::Sort(sort) => {
            play.link
                .party_list_action(oteryn_client_ui::party::ListAction::Sort(sort));
            return;
        }
        Kind::Close => return,
        Kind::Refresh => PartyViewAction::Request(Intent::Refresh),
        Kind::Member(handle) => {
            if play.view.party_member_use_with(&play.link, panel, handle) {
                return;
            }
            PartyViewAction::Member(handle)
        }
        Kind::Invitation(handle) => PartyViewAction::Invitation(handle),
        Kind::Join => PartyViewAction::Request(Intent::Join),
        Kind::Revoke(entity) => {
            if play.view.party_outgoing_name(entity).is_none() {
                return;
            }
            PartyViewAction::Request(Intent::Revoke(entity))
        }
        Kind::Leave => PartyViewAction::Request(Intent::Leave),
        Kind::Pass => PartyViewAction::Request(Intent::PassLeadership),
        Kind::Kick => PartyViewAction::Request(Intent::Kick),
        Kind::Shared => PartyViewAction::Request(Intent::ToggleSharedExperience),
    };
    play.link.party_action_bound(panel, action);
}
