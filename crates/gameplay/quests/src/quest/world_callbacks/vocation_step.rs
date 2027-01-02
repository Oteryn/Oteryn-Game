//! Live vocation gates own the exact native teleport and never change quest state.
use super::{ActorKind, Callback, CallbackEffects, StepInTransition, Trigger};

pub(super) fn valid(callback: &Callback) -> bool {
    let effects = &callback.effects;
    callback.trigger == Trigger::StepIn
        && callback.actor_kind == ActorKind::Player
        && callback.return_on_failure
        && !callback.requires_world_admission
        && !callback.has_personal_state()
        && callback.item_on_target.is_none()
        && callback.offerings.is_empty()
        && callback.passages.is_empty()
        && callback.lever.is_none()
        && matches!(effects.step_in_transition, Some(StepInTransition::Teleport { destination }) if callback.teleport == Some(destination))
        && **effects
            == CallbackEffects {
                base_vocation: effects.base_vocation.clone(),
                step_in_transition: effects.step_in_transition,
                ..CallbackEffects::default()
            }
}

#[cfg(test)]
#[test]
fn vocation_step_requires_the_native_destination_and_rollback() -> Result<(), String> {
    let mut gate = super::embedded_callbacks()?
        .iter()
        .find(|row| row.trigger == Trigger::StepIn && row.effects.base_vocation.is_some())
        .ok_or("missing vocation gate")?
        .clone();
    assert!(valid(&gate));
    gate.return_on_failure = false;
    assert!(!valid(&gate));
    gate.return_on_failure = true;
    gate.teleport = gate.selector.position;
    assert!(!valid(&gate));
    Ok(())
}
