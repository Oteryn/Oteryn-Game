//! The durable half of the pinned Rotten callbacks: the source prefix of a detached drain and the
//! taints of the current players. The callbacks are in `oteryn-gameplay-dispatch-monsters`.

pub mod advanced;

use crate::foundation::ChannelRuntimeV1;
use crate::movement::monster_map::CurrentMonsterMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::rotten_blood_callbacks::{
    RottenBloodCallbacks, context,
};
pub use oteryn_gameplay_dispatch_core::gameplay_transport::rotten_blood_callbacks::{
    SourcePrefix, SourcePrefixBoundary,
};

#[allow(clippy::result_unit_err)]
pub async fn refresh_taints(
    root: &crate::durability::DurabilityRoot,
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    map: &mut CurrentMonsterMap<'_, '_>,
) -> Result<(), ()> {
    let binding = context(runtime);
    if states.rotten_blood_callbacks.read_context != Some(binding) {
        states.rotten_blood_callbacks = RottenBloodCallbacks::default();
        states.rotten_blood_callbacks.read_context = Some(binding);
    }
    states.rotten_blood_callbacks.read_stamp = None;
    let census = runtime.positioned_melee_census().map_err(|_| ())?;
    let players = census
        .into_iter()
        .filter_map(|(a, _, s)| s.map(|s| (a, s)))
        .collect::<Vec<_>>();
    let facts = map
        .current_rotten_blood_taints(root, runtime, &players)
        .await
        .ok_or(())?;
    let prepared_bak = map.current_bak_preparation(runtime).await.ok_or(())?;
    let stamp = runtime.issue_owner_work().map_err(|_| ())?;
    states.rotten_blood_callbacks.prepared_bak = prepared_bak;
    states.rotten_blood_callbacks.current_taints = facts;
    states.rotten_blood_callbacks.read_stamp = Some(stamp);
    Ok(())
}
