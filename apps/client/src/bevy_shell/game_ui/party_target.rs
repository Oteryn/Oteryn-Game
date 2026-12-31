//! The player that a menu offers the party on.
use crate::bevy_shell::owner::{HostOwner, Phase};
use oteryn_client_ui::party::PartyPanel;
use oteryn_session::EntityRef;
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

pub(in crate::bevy_shell) fn available(owner: &HostOwner) -> bool {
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
