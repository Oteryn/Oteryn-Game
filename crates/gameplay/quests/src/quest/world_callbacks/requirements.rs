//! Durable Ground guard composition.
use super::{ActorKind, Callback, Trigger};

impl Callback {
    /// Allow a dense step to retire exactly the locked ground roots on arrival.
    /// The input list is independently sorted and checked by the offering writer.
    pub(super) fn consumes_required_stacks(&self) -> bool {
        self.trigger == Trigger::StepIn
            && self.requires_world_admission
            && self.teleport.is_some()
            && !self.offerings.is_empty()
            && self.offerings.len() == self.world_requirements.len()
            && self.offerings.iter().enumerate().all(|(i, o)| {
                !self.offerings[..i]
                    .iter()
                    .any(|other| other.position == o.position)
            })
            && self.world_requirements.iter().all(|required| {
                let Some([root]) = required.ground_stack.as_deref() else {
                    return false;
                };
                self.offerings.iter().any(|offering| {
                    offering.position == required.position
                        && offering.item == root.item
                        && u32::from(offering.count) == root.count
                })
            })
    }

    pub(super) fn resets_guarded_exit(&self) -> bool {
        self.consumes_required_stacks()
            && !self.passages.is_empty()
            && self.passages.iter().all(|p| {
                p.if_present
                    && p.replacement.is_some()
                    && p.create_on_close.is_none()
                    && p.replacement_passable.is_none()
            })
            && self.selector.native.as_ref().is_some_and(|n| {
                self.effects.transform == Some(n.appearance)
                    && self
                        .effects
                        .requires_form
                        .is_some_and(|form| form != n.appearance)
                    && *self.effects
                        == (super::CallbackEffects {
                            transform: self.effects.transform,
                            requires_form: self.effects.requires_form,
                            ..Default::default()
                        })
            })
    }

    pub fn has_ground_stack_requirements(&self) -> bool {
        self.world_requirements
            .iter()
            .any(|r| r.ground_stack.is_some())
    }

    /// Personal progress-only actions may include a bounded dense STEP teleport.
    /// Item consumption, rewards and reversible map actions retain their contracts.
    pub fn supports_ground_stack_guard(&self) -> bool {
        if self
            .effects
            .scene
            .as_ref()
            .is_some_and(|scene| scene.ground_conversion)
        {
            return true;
        }
        self.has_ground_stack_requirements()
            && self.actor_kind == ActorKind::Player
            && matches!(self.trigger, Trigger::Use | Trigger::StepIn)
            && self.storage.iter().any(|state| !state.preserve)
            && self.operation_count() == 0
            && !self.reversible
            && !self.opening_only
            && self.lever.is_none()
            && (self.passages.is_empty() || self.resets_guarded_exit())
            && (self.teleport.is_none()
                || super::dense_step_teleport::admitted(self)
                || crate::quest::dreamer_puzzles::token_requirements(self))
            && (self.effects.is_empty() || self.resets_guarded_exit())
            && (self.offerings.is_empty() || self.consumes_required_stacks())
            && self.item_on_target.is_none()
            && self.experience.is_none()
            && self.monk_reward.is_none()
            && self.native_rule.is_none()
            && self.world_change.is_none()
    }
}
