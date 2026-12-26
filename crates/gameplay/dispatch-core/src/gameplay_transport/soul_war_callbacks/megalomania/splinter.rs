//! Core part of `gameplay_transport::soul_war_callbacks::megalomania::splinter`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;

const LESSER: &str = "oteryn:creature.lesser_splinter_of_madness";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreparedSplinter {
    pub actor: ExactActorRef,
    pub due_us: u64,
}

pub fn next(
    runtime: &ChannelRuntimeV1,
    native: &NativeGameplayState,
) -> Result<Option<PreparedSplinter>, ()> {
    if !matches!(
        runtime.binding().runtime_scope(),
        crate::foundation::RuntimeScopeRefV1::Instance { .. }
    ) || !qualifies_source(runtime, native)
    {
        return Ok(None);
    }
    let mut next: Option<PreparedSplinter> = None;
    for (actor, _) in runtime
        .source_registered_creature_census()
        .map_err(|_| ())?
    {
        if source_actor(runtime, native, actor).as_deref() != Some(LESSER) {
            continue;
        }
        if let Some(due_us) = runtime.soul_war_splinter_due_us(actor).map_err(|_| ())? {
            let plan = PreparedSplinter { actor, due_us };
            if next.is_none_or(|old| {
                (due_us, actor.placement_identity()) < (old.due_us, old.actor.placement_identity())
            }) {
                next = Some(plan);
            }
        }
    }
    Ok(next)
}

/// Scheduling DATA for the shared original-due arbiter, including registered
/// HP-zero actors. An unavailable birth never silently becomes epoch zero.
pub fn next_due_us(
    runtime: &ChannelRuntimeV1,
    native: &NativeGameplayState,
) -> Result<Option<u64>, ()> {
    Ok(next(runtime, native)?.map(|plan| plan.due_us))
}
