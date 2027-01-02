//! Explicitly paired field and splash gates. The visible form alone cannot
//! substitute for a successful locked payment.
use super::*;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ElementalGate {
    pub field: String,
    pub splash: Position,
    pub fluid: u8,
}

impl ElementalGate {
    pub(super) fn valid(&self, c: &Callback) -> bool {
        c.actor_kind == ActorKind::Player
            && c.trigger == Trigger::StepIn
            && c.requires_world_admission
            && c.has_personal_state()
            && !c.reversible
            && c.teleport.is_some()
            && c.return_on_failure
            && c.item_on_target.is_none()
            && c.effects.offering_fluid_subtype.is_none()
            && c.selector.native.as_ref().is_some_and(|n| {
                n.position.floor == self.splash.floor
                    && c.effects.transform == Some(n.appearance)
                    && c.effects.requires_form.is_some_and(|id| id != n.appearance)
            })
            && self.fluid > 0
            && c.offerings.iter().all(|o| {
                o.position != self.splash && o.count == 1 && o.position.floor == self.splash.floor
            })
            && c.offerings.iter().filter(|o| o.item == self.field).count() == 1
            && !c.world_requirements.is_empty()
            && c.passages.iter().all(|p| {
                c.world_requirements
                    .iter()
                    .any(|r| r.position == p.position && r.appearance == p.appearance)
            })
    }
}

pub(super) fn solid_transforms(c: &Callback) -> bool {
    c.selector.native.is_some()
        && c.actor_kind == ActorKind::Player
        && c.requires_world_admission
        && c.has_personal_state()
        && !c.passages.is_empty()
        && c.passages.iter().all(|p| {
            p.replacement
                .is_some_and(|id| id != 0 && id != p.appearance)
                && p.create_on_close.is_none()
                && !p.if_present
                && p.replacement_passable != Some(true)
        })
        && (c.effects.elemental_gate.is_some()
            || (c.trigger == Trigger::Use
                && c.reversible
                && c.lever.is_some()
                && c.offerings.is_empty()
                && c.item_on_target.is_none()
                && c.teleport.is_none()
                && c.effects.is_empty()
                && c.passages
                    .iter()
                    .all(|p| p.replacement_passable == Some(false))))
}
