//! Source boss lever USE uses shared encounter admission and Character cooldowns.
use super::*;
use crate::durability::{
    DurabilityError,
    boss_encounter::{
        SourceBossAdmission, SourceBossCommit, SourceBossLever, SourceBossReservation,
    },
};
use oteryn_gameplay_entities::ScopeRuntimeAssignmentBinding;
use oteryn_gameplay_quests::quest::world_callbacks::{Encounter, court_warlock as source};

type SourceBossMember = (
    ExactActorRef,
    MovementPositionSnapshot,
    GameSessionId,
    crate::foundation::CharacterLease,
);

struct SourceBossRoster {
    expected: MovementPositionSnapshot,
    binding: ScopeRuntimeAssignmentBinding,
    activation: u64,
    members: Vec<SourceBossMember>,
}

fn source_boss_members(
    runtime: &ChannelRuntimeV1,
    encounter: &Encounter,
) -> Result<Vec<SourceBossMember>, ()> {
    let census = runtime.positioned_melee_census().map_err(|_| ())?;
    census
        .into_iter()
        .filter_map(|(actor, position, session)| {
            let session = session?;
            encounter
                .players
                .iter()
                .any(|pad| local(pad.from) == position.position())
                .then(|| {
                    let lease = runtime
                        .bound_attacker_lease(actor, session)
                        .map_err(|_| ())?;
                    Ok((actor, position, session, lease))
                })
        })
        .collect()
}

pub(super) struct SourceBossUse<'a> {
    pub(super) map: &'a BundleMap,
    pub(super) callback: &'a Callback,
    pub(super) key: u64,
    pub(super) revision: u64,
    pub(super) after: crate::map::view::EntryFacts,
    pub(super) cause: QuestCause,
    pub(super) lever: SourceBossLever,
}

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static PRE_SOURCE_BOSS_CHARGE:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn execute_source_boss_lever(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        expected: MovementPositionSnapshot,
        source_use: SourceBossUse<'_>,
    ) -> UseDisposition {
        let SourceBossUse {
            map,
            callback,
            key,
            revision,
            after,
            cause,
            lever,
        } = source_use;
        let (QuestCause::Use(command), Some(encounter)) = (cause, &callback.effects.encounter)
        else {
            return UseDisposition::Rejected;
        };
        let roster = {
            let mut runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            if runtime.read_actor_position(actor) != Ok(expected) {
                return UseDisposition::Rejected;
            }
            let ready = self.execute_quest_encounter(
                &mut runtime,
                &mut states,
                actor,
                session,
                map,
                callback,
                key,
                revision,
                after,
                true,
                cause,
                None,
                None,
            );
            if ready != UseDisposition::Committed {
                return ready;
            }
            let Ok(members) = source_boss_members(&runtime, encounter) else {
                return UseDisposition::Rejected;
            };
            SourceBossRoster {
                expected,
                binding: runtime.binding(),
                activation: runtime.content_pin().activation_sequence(),
                members,
            }
        };
        let mut party = Vec::new();
        for &(_, _, member_session, lease) in &roster.members {
            let Ok(Some(fence)) = self.current_quest_fence(member_session).await else {
                return UseDisposition::Rejected;
            };
            if lease.character_id().as_bytes() != fence.character_id.as_bytes()
                || lease.generation() != fence.character_lease_generation
            {
                return UseDisposition::Rejected;
            }
            party.push(fence.item_fence());
        }
        // Key and revision describe the wire target. Current party fences
        // authorize the write but are never part of the command identity.
        let mut identity = match lever {
            SourceBossLever::CourtWarlock => b"cwarlock:lever:v2".to_vec(),
            SourceBossLever::Arbaziloth => b"arbaziloth:lever:v2".to_vec(),
        };
        identity.extend_from_slice(&key.to_be_bytes());
        identity.extend_from_slice(&revision.to_be_bytes());
        let admission = SourceBossReservation {
            id: super::super::npc_trade_command::derived(
                &identity,
                command.game_session_id(),
                command.command_id().get(),
            ),
            lever,
            party,
        };
        #[cfg(test)]
        if let Ok(barrier) = PRE_SOURCE_BOSS_CHARGE.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        let retry = super::super::AdmissionRetryBudget::for_command(self.root);
        let context = (self, actor, session, &source_use, &roster);
        let charge = |operation| {
            self.root.source_boss_lever_admission_with(
                self.character,
                self.holder,
                admission.clone(),
                self.reset_epoch,
                operation,
                &context,
                move |&(owner, actor, session, source, roster), commit| {
                    Box::pin(
                        owner.finish_source_boss(actor, session, source, roster, operation, commit),
                    )
                },
            )
        };
        let paid = retry
            .retry_durability("source_boss_admission", || {
                charge(SourceBossAdmission::Commit)
            })
            .await;
        let paid = if matches!(
            paid,
            Err(DurabilityError::CommitOutcomeUnknown | DurabilityError::RootPassDeadlineExceeded)
        ) {
            retry
                .retry_durability("source_boss_admission_reconcile", || {
                    charge(SourceBossAdmission::Reconcile)
                })
                .await
        } else {
            paid
        };
        match paid {
            Ok(true) => UseDisposition::Committed,
            Ok(false) => UseDisposition::Rejected,
            Err(error) => {
                super::super::operator_event(&format!(
                    "source_boss_admission_deferred reason={error:?}"
                ));
                UseDisposition::Rejected
            }
        }
    }

    async fn finish_source_boss(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        source: &SourceBossUse<'_>,
        roster: &SourceBossRoster,
        _operation: SourceBossAdmission,
        commit: SourceBossCommit<'_>,
    ) -> Result<bool, DurabilityError> {
        // The charge is still uncommitted. Retry a busy owner after dropping
        // the transaction so its SQL locks cannot pin a competing owner turn.
        let (Ok(mut runtime), Ok(mut states)) =
            (self.runtime.try_lock(), self.states.spell_states.try_lock())
        else {
            return Err(DurabilityError::RootUnavailable);
        };
        let Some(encounter) = &source.callback.effects.encounter else {
            return Ok(false);
        };
        if runtime.owner_fence().is_err()
            || runtime.binding() != roster.binding
            || runtime.content_pin().activation_sequence() != roster.activation
            || runtime.read_actor_position(actor) != Ok(roster.expected)
            || !runtime
                .player_control_facts(actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none())
            || !source_boss_members(&runtime, encounter)
                .is_ok_and(|members| members == roster.members)
        {
            return Ok(false);
        }
        let Some(lever) =
            source
                .map
                .facts
                .reserve_source_boss_lever(source.key, source.revision, source.after)
        else {
            return Ok(false);
        };
        let Ok(staged) = self.stage_source_boss(&mut runtime, &mut states, actor, session, source)
        else {
            return Ok(false);
        };
        commit.await?;
        #[cfg(test)]
        if _operation == SourceBossAdmission::Commit
            && self
                .states
                .quest_callbacks
                .lose_source_boss_commit_ack
                .swap(false, std::sync::atomic::Ordering::AcqRel)
        {
            return Err(DurabilityError::CommitOutcomeUnknown);
        }
        #[cfg(test)]
        if self
            .states
            .quest_callbacks
            .interrupt_source_boss_before_projection
            .swap(false, std::sync::atomic::Ordering::AcqRel)
        {
            return Ok(false);
        }
        self.publish_source_boss(staged, &mut states, source.map, lever);
        Ok(true)
    }
}

pub(super) fn source_boss_lever(callback: &Callback) -> Option<SourceBossLever> {
    match callback.key.as_str() {
        source::KEY => Some(SourceBossLever::CourtWarlock),
        "oteryn:quest-callback/nrwicked/arbaziloth" => Some(SourceBossLever::Arbaziloth),
        _ => None,
    }
}
