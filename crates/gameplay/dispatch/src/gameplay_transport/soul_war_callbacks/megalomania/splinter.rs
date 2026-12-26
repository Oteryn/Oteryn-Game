//! Crystal Lesser onSpawn: one actual XML incarnation becomes Greater after
//! 120 seconds. setType does not invoke the replacement's onSpawn callback.
use super::*;

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::megalomania::splinter::next_due_us;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::megalomania::splinter::{PreparedSplinter, next};

pub(super) fn publish(
    runtime: &mut ChannelRuntimeV1,
    native: &NativeGameplayState,
    prepared: PreparedSplinter,
    now_us: u64,
) -> Result<(), ()> {
    if prepared.due_us > now_us || next(runtime, native)? != Some(prepared) {
        return Err(());
    }
    let before = runtime
        .companion_snapshot_including_dead(prepared.actor)
        .map_err(|_| ())?;
    let change = runtime
        .prepare_soul_war_splinter_profile_change(&before, prepared.due_us)
        .map_err(|_| ())?;
    runtime
        .commit_creature_profile_transformation(change)
        .map_err(|_| ())?;
    Ok(())
}
