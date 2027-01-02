//! Source-qualified Primal Menace callbacks under the actual native creature turn.
//! Crystal 201189f the_primal_menace.lua:156-347 and hazard_primal.lua:60-80.
use crate::content::native_gameplay::NativeGameplayState;
use crate::foundation::ChannelRuntimeV1;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;

#[allow(clippy::result_unit_err)]
pub fn selected_primal_source_due(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    native: &NativeGameplayState,
    now: u64,
) -> Result<Option<u64>, ()> {
    if let Some(pending) = states.primal_callbacks.normal_pending() {
        if !pending.batch().current_for(runtime) {
            return Err(());
        }
        // This is the continuation of an actual reserved Think. Its existing
        // source preparation must finish before standalone callbacks can run.
        if !pending.source_ready() {
            return Ok(None);
        }
    }
    let Some(due) = states.primal_callbacks.next_source_due_time()? else {
        return Ok(None);
    };
    if due > now
        || crate::gameplay_transport::source_death::source_work_cutoff(runtime, states)?
            .is_some_and(|cutoff| due > cutoff)
        || crate::gameplay_transport::source_death::next_source_work(runtime, states, native)?
            != Some((
                crate::gameplay_transport::source_death::SourceWorkFamily::Detached,
                due,
            ))
    {
        return Ok(None);
    }
    Ok(Some(due))
}
