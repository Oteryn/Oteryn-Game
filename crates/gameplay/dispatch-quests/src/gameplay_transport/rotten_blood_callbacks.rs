//! The durable half of the pinned Rotten callbacks: the source prefix of a detached drain and the
//! taints of the current players. The callbacks are in `oteryn-gameplay-dispatch-monsters`.

pub mod advanced;

use crate::foundation::ChannelRuntimeV1;
use crate::movement::monster_map::CurrentMonsterMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::rotten_blood_callbacks::{
    RottenBloodCallbacks, SourceDue, context,
};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub enum SourcePrefixBoundary {
    Timer(SourceDue),
    Death(oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathNotice),
    Profile {
        original: Arc<oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::retained::PendingProfilePass>,
        due: u64,
    },
    CreatureStep {
        original: Box<crate::movement::monster_map::PendingSourceCreatureStep>,
        due: u64,
    },
}

#[derive(Debug, Clone)]
pub struct SourcePrefix {
    pub boundary: SourcePrefixBoundary,
    pub through: u64,
}

impl SourcePrefix {
    pub fn current(&self, runtime: &ChannelRuntimeV1, states: &ChannelSpellStates) -> bool {
        match &self.boundary {
            SourcePrefixBoundary::Timer(original) => {
                runtime.next_source_creature_death().ok() == Some(None)
                    && states.rotten_blood_callbacks.next_source_due(runtime).ok()
                        == Some(Some(*original))
            }
            SourcePrefixBoundary::Death(notice) => {
                runtime.next_source_creature_death().ok().flatten().as_ref() == Some(notice)
            }
            SourcePrefixBoundary::Profile { original, due } => {
                runtime.next_source_creature_death().ok() == Some(None)
                    && states
                        .native_profile_pass
                        .pending()
                        .is_some_and(|current| Arc::ptr_eq(&current, original))
                    // next_due validates the original batch's current owner
                    // and every content/frame pin before exposing its clock.
                    && states.native_profile_pass.next_due(runtime).ok() == Some(Some(*due))
            }
            SourcePrefixBoundary::CreatureStep { original, due } => {
                runtime.next_source_creature_death().ok() == Some(None)
                    && states
                        .spite_steps
                        .creatures
                        .retains_head(runtime, original.as_ref())
                        .unwrap_or(false)
                    && states.spite_steps.creatures.next_due_us(runtime).ok() == Some(Some(*due))
            }
        }
    }
}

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
