//! Core part of `gameplay_transport::rotten_blood_callbacks::advanced::step`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::durability::creature_source_items::RottenPortalCallback;

#[derive(Debug)]
pub struct PendingStep {
    pub callback: Arc<RottenPortalCallback>,
    pub centre: RoomPosition,
    pub elders: Vec<ExactActorRef>,
    pub actor: ExactActorRef,
    pub session: GameSessionId,
}

pub(super) fn pending_for(
    steps: &[PendingStep],
    actor: ExactActorRef,
    session: GameSessionId,
) -> bool {
    steps
        .iter()
        .any(|step| step.actor == actor && step.session == session)
}
