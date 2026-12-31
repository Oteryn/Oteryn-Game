//! The player that a menu offers the inspection on.
use crate::bevy_shell::owner::{HostOwner, Phase};
use oteryn_client_ui::inspection::Request;
pub(in crate::bevy_shell) fn player_context(
    owner: &HostOwner,
    player: oteryn_session::EntityRef,
) -> Option<oteryn_session::EntityRef> {
    if owner.phase != Phase::Playing || owner.modal_active() {
        return None;
    }
    let play = owner.play.as_ref()?;
    let panel = play.link.inspection_panel();
    if !panel.selected
        || panel.pending
        || !play.view.preferences().gameplay.inspect_context_menu
        || play.view.gameplay_input_blocked(&play.link)
    {
        return None;
    }
    play.view
        .party_context_entity(player)
        .map(|(entity, _)| entity)
}

pub(in crate::bevy_shell) fn inspect_player(
    owner: &HostOwner,
    entity: oteryn_session::EntityRef,
) -> bool {
    if player_context(owner, entity).is_none() {
        return false;
    }
    owner.play.as_ref().is_some_and(|play| {
        if !play.link.inspect(Request::Player(entity)) {
            return false;
        }
        play.link.inspection_set_open(true);
        true
    })
}
