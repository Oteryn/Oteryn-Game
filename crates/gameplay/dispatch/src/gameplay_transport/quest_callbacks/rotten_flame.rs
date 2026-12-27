//! Actual static WorldObject selection and fixed source visual CAS, no Item alias.
use super::*;
use crate::durability::quest_state::rotten_flame::RottenFlameUse;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::rotten_flame::INTERRUPT_FLAME_VISUAL;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::rotten_flame::{prepare_public_reset, publish};
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::rotten_flame::selected;

#[allow(clippy::too_many_arguments)]
pub(super) fn qualify(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    cause: QuestCause,
    context: QuestWorldContext,
    map: &BundleMap,
    key: u64,
    revision: u64,
) -> Option<RottenFlameUse> {
    oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::rotten_flame::qualify(
        &owner.quests(),
        runtime,
        actor,
        cause,
        context,
        map,
        key,
        revision,
    )
}
