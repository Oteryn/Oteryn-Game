use super::*;
use crate::durability::quest_state::rotten_flame::RottenFlameUse;
pub(super) use oteryn_gameplay_dispatch_questcb::rotten_flame::prepare_public_reset;

#[allow(
    clippy::too_many_arguments,
    reason = "source qualification independently fences owner, runtime, actor, command, world context, map and selected object key/revision"
)]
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
    oteryn_gameplay_dispatch_questcb::rotten_flame::qualify(
        || {
            owner
                .active_generation
                .and_then(|generation| generation.native_gameplay())
        },
        runtime,
        actor,
        cause,
        context,
        map,
        key,
        revision,
    )
}
#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static INTERRUPT_FLAME_VISUAL: std::cell::Cell<bool>;
}

pub(super) fn publish(runtime: &ChannelRuntimeV1, map: &BundleMap, input: &RottenFlameUse) -> bool {
    #[cfg(test)]
    let interrupt_visual = || {
        INTERRUPT_FLAME_VISUAL
            .try_with(|flag| flag.replace(false))
            .unwrap_or(false)
    };
    #[cfg(not(test))]
    let interrupt_visual = || false;
    oteryn_gameplay_dispatch_questcb::rotten_flame::publish(runtime, map, input, interrupt_visual)
}
