//! The steering and the speech of a drunk walk are in `oteryn-gameplay-dispatch-movement`.
use super::{ChannelRuntimeV1, ComposedFreshAdmission, ExactActorRef, GameSessionId};
use oteryn_gameplay_dispatch_movement::gameplay_transport::paced_movement::drunk;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_movement::gameplay_transport::paced_movement::drunk::admitted_direction;

pub(super) fn speech(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    _runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
    origin: Option<crate::foundation::MovementPositionSnapshot>,
) {
    drunk::speech(&owner.movement(), _runtime, actor, session, origin)
}
