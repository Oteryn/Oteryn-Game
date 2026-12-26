//! The durable half of the pinned Rotten callbacks: the source prefix of a detached drain and the
//! taints of the current players. The callbacks are in `oteryn-gameplay-dispatch-monsters`.
use super::actor_spell::ChannelSpellStates;
use crate::content::native_gameplay::NativeGameplayState;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::movement::monster_map::CurrentMonsterMap;
use oteryn_gameplay_encounters::bosses::rotten_blood::RoomPosition;
use std::sync::Arc;
mod advanced;
pub(super) use advanced::step::step_in;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::rotten_blood_callbacks::RottenBloodCallbacks;
use oteryn_gameplay_dispatch_core::gameplay_transport::rotten_blood_callbacks::{SourceDue, SourceDueKind, at, context, pos};
use oteryn_gameplay_dispatch_monsters::gameplay_transport::rotten_blood_callbacks::near;
pub(super) use oteryn_gameplay_dispatch_monsters::gameplay_transport::rotten_blood_callbacks::advanced::bak_preparation::before_drive as prepare_bak_first_think;
pub(super) use oteryn_gameplay_dispatch_monsters::gameplay_transport::rotten_blood_callbacks::{drive, drive_due_before};

#[derive(Debug, Clone)]
enum SourcePrefixBoundary {
    Timer(SourceDue),
    Death(oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathNotice),
    Profile {
        original: Arc<super::monster_profile_cycle::retained::PendingProfilePass>,
        due: u64,
    },
    CreatureStep {
        original: Box<crate::movement::monster_map::PendingSourceCreatureStep>,
        due: u64,
    },
}
#[derive(Debug, Clone)]
struct SourcePrefix {
    boundary: SourcePrefixBoundary,
    through: u64,
}
impl SourcePrefix {
    fn current(&self, runtime: &ChannelRuntimeV1, states: &ChannelSpellStates) -> bool {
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

/// Ordinary detached entry points use the same source-death minimum as the
/// native owner. A retained Profile is also a bounded, immutable prefix.
fn source_prefix(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    native: &NativeGameplayState,
    kind: advanced::DueKind,
    now: u64,
) -> Result<Option<SourcePrefix>, ()> {
    let Some(notice) = runtime.next_source_creature_death().map_err(|_| ())? else {
        let profile = states.native_profile_pass.next_due(runtime)?;
        let step = states
            .spite_steps
            .creatures
            .next_due_us(runtime)
            .map_err(|_| ())?;
        let selected = states.rotten_blood_callbacks.next_source_due(runtime)?;
        let (boundary, cutoff) =
            if let Some(due) = profile.filter(|due| step.is_none_or(|step| *due <= step)) {
                (
                    SourcePrefixBoundary::Profile {
                        original: states.native_profile_pass.pending().ok_or(())?,
                        due,
                    },
                    due,
                )
            } else if let Some(due) = step {
                (
                    SourcePrefixBoundary::CreatureStep {
                        original: Box::new(
                            states
                                .spite_steps
                                .creatures
                                .front()
                                .map_err(|_| ())?
                                .ok_or(())?,
                        ),
                        due,
                    },
                    due,
                )
            } else if let Some(original) = selected {
                // The actual original timer also bounds a fresh owner turn.
                // This is not a synthetic Profile or a scheduler retry clock.
                (SourcePrefixBoundary::Timer(original), now)
            } else {
                return Ok(None);
            };
        let selected = selected.ok_or(())?;
        if selected.kind != SourceDueKind::Advanced(kind)
            || selected.at > cutoff
            || selected.at > now
            || super::source_death::next_source_work(runtime, states, native)?
                != Some((
                    super::source_death::SourceWorkFamily::RottenBlood,
                    selected.at,
                ))
        {
            return Err(());
        }
        return Ok(Some(SourcePrefix {
            boundary,
            through: selected.at,
        }));
    };
    let cutoff = notice.enqueued_at_us().ok_or(())?;
    let selected = states
        .rotten_blood_callbacks
        .next_source_due(runtime)?
        .ok_or(())?;
    if selected.kind != SourceDueKind::Advanced(kind) || selected.at > cutoff || selected.at > now {
        return Err(());
    }
    if states
        .native_callbacks
        .next_source_due_time()?
        .into_iter()
        .chain(super::monster_profile_cycle::physical_spell::next_source_due_time(runtime, states)?)
        .chain(states.soul_war_callbacks.next_native_due())
        .chain(
            states
                .soul_war_callbacks
                .next_splinter_due(runtime, native)?,
        )
        .chain(states.spite_global.next_due_us())
        .chain(states.primal_callbacks.next_source_due_time()?)
        .chain(
            states
                .spite_steps
                .creatures
                .next_due_us(runtime)
                .map_err(|_| ())?,
        )
        .chain(states.native_profile_pass.next_due(runtime)?)
        .any(|due| due < selected.at && due <= now)
    {
        return Err(());
    }
    Ok(Some(SourcePrefix {
        boundary: SourcePrefixBoundary::Death(notice),
        through: selected.at,
    }))
}

impl super::ComposedFreshAdmission<'_, '_, '_> {
    /// Consume one selected physical Item continuation outside the runtime lock.
    /// FIRST-think publication keeps its existing Source-before-Instance lanes
    /// and is admitted by its separate entry point before this permit is held.
    pub(super) async fn drain_detached_rotten_before_source_death(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        now: u64,
    ) -> Result<bool, super::source_death::KillDrainError> {
        let native = self
            .active_generation
            .and_then(|active| active.native_gameplay())
            .ok_or(())?;
        let kind = {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.try_lock().map_err(|_| ())?;
            let Some(SourceDue {
                kind: SourceDueKind::Advanced(kind),
                at,
            }) = states.rotten_blood_callbacks.next_source_due(&runtime)?
            else {
                return Ok(false);
            };
            if !matches!(
                kind,
                advanced::DueKind::PortalItem | advanced::DueKind::Footprint
            ) || super::source_death::next_source_work(&runtime, &states, native)?
                != Some((super::source_death::SourceWorkFamily::RottenBlood, at))
                || source_prefix(&runtime, &states, native, kind, now).is_err()
            {
                return Ok(false);
            }
            kind
        };
        match kind {
            advanced::DueKind::PortalItem => self.resolve_rotten_portal_callbacks(permit).await?,
            advanced::DueKind::Footprint => {
                // A pending or busy callback keeps its source cursor for the next unit.
                self.resolve_rotten_movement_callbacks(permit)
                    .await
                    .map_err(super::source_death::KillDrainError::Busy)?;
            }
            _ => return Err(super::source_death::KillDrainError::local(())),
        }
        Ok(true)
    }
}

pub(super) async fn refresh_taints(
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
