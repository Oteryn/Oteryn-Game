//! The player that a menu offers the rule violation report on.
use crate::bevy_shell::owner::{HostOwner, Phase};
use oteryn_session::EntityRef;
pub struct Target {
    generation: u64,
    entity: EntityRef,
    name: String,
}

pub fn context(owner: &HostOwner, player: Option<(EntityRef, Option<String>)>) -> Option<Target> {
    let play = owner.play.as_ref()?;
    if owner.phase != Phase::Playing
        || owner.input_locked()
        || play.view.gameplay_input_blocked(&play.link)
        || !play.link.player_report_panel().selected
    {
        return None;
    }
    let (entity, name) = player?;
    Some(Target {
        generation: owner.generation(),
        entity,
        name: name?,
    })
}

pub fn open(owner: &HostOwner, target: &Target) -> bool {
    let Some(play) = &owner.play else {
        return false;
    };
    if owner.phase != Phase::Playing
        || owner.input_locked()
        || owner.generation() != target.generation
        || play.view.gameplay_input_blocked(&play.link)
        || play.view.party_context_entity(target.entity)
            != Some((target.entity, Some(target.name.clone())))
    {
        return false;
    }
    play.link.rule_violation_open(&target.name);
    play.link.player_report_panel().open
}
