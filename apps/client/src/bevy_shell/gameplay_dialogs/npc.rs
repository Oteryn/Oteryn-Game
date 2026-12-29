//! Talk and Trade entries of the world context menu for an NPC. Both greet the NPC through the
//! same dialogue owner the NPC conversation window and its key use.
use super::HostOwner;
use oteryn_session::{EntityKind, EntityRef};

/// The NPC in view while the session admits NPC dialogue.
pub(super) fn target(host: &HostOwner, npc: EntityRef) -> Option<EntityRef> {
    let play = host.play.as_ref()?;
    if !play.link.npc_dialogue_panel().selected {
        return None;
    }
    let (kind, _) = play.view.context_creature(npc)?;
    (kind == EntityKind::Npc).then_some(npc)
}

/// Greets or requests trade with the NPC, wherever it walked while the menu was open.
pub(super) fn talk(host: &HostOwner, npc: EntityRef, trade: bool) -> bool {
    if host.modal_active() {
        return false;
    }
    host.play.as_ref().is_some_and(|play| {
        !play.view.gameplay_input_blocked(&play.link)
            && target(host, npc).is_some()
            && if trade {
                play.link.npc_dialogue_submit(npc, "trade")
            } else {
                play.view.greet_npc(&play.link, npc)
            }
    })
}
