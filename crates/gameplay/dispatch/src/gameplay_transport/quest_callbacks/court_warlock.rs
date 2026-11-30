//! Source boss lever USE uses shared encounter admission and Character cooldowns.
use super::*;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::{
    DurabilityError,
    boss_encounter::{SourceBossAdmission, SourceBossLever, SourceBossReservation},
};
use crate::map::facts::SourceBossLeverProjection;
use oteryn_gameplay_entities::ScopeRuntimeAssignmentBinding;
use oteryn_gameplay_quests::quest::world_callbacks::{Encounter, court_warlock as source};
use std::sync::{
    OnceLock,
    atomic::{AtomicBool, Ordering},
};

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
    epoch: u64,
}

struct SourceBossPublication<'a> {
    _party: PublishingParty<'a>,
    lever: SourceBossLeverProjection,
}

#[derive(Default)]
pub(super) struct PublishingParties {
    reservations: std::sync::Mutex<Vec<PartyReservation>>,
    finished: tokio::sync::Notify,
}

impl PublishingParties {
    fn contains(&self, session: GameSessionId) -> Option<bool> {
        let parties = self.reservations.lock().ok()?;
        Some(
            parties
                .iter()
                .any(|party| party.sessions.contains(&session)),
        )
    }
}

struct PartyReservation {
    key: u64,
    sessions: Vec<GameSessionId>,
    encounter: Encounter,
}

struct PublishingParty<'a> {
    parties: &'a PublishingParties,
    key: u64,
}

impl Drop for PublishingParty<'_> {
    fn drop(&mut self) {
        self.parties
            .reservations
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .retain(|party| party.key != self.key);
        self.parties.finished.notify_waiters();
    }
}

impl PendingCallbacks {
    pub(in crate::gameplay_transport) fn source_boss_blocks_entry(
        &self,
        cell: crate::content::LogicalCell,
    ) -> bool {
        let Ok(floor) = i16::try_from(cell.z) else {
            return false;
        };
        self.source_boss_reserves_position(MovementLocalPosition {
            x: cell.x,
            y: cell.y,
            floor,
        })
    }

    pub(in crate::gameplay_transport) fn source_boss_reserves_position(
        &self,
        position: MovementLocalPosition,
    ) -> bool {
        self.source_boss_parties
            .reservations
            .lock()
            .map_or(true, |parties| {
                parties.iter().any(|party| {
                    super::encounter::room_contains(&party.encounter, position)
                        || party
                            .encounter
                            .players
                            .iter()
                            .any(|pad| local(pad.from) == position)
                })
            })
    }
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
    pub(in crate::gameplay_transport) static SOURCE_BOSS_PAID:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) fn source_boss_publishing(
        &self,
        session: GameSessionId,
    ) -> bool {
        self.states
            .quest_callbacks
            .source_boss_parties
            .contains(session)
            .unwrap_or(true)
    }

    pub(in crate::gameplay_transport) async fn wait_source_boss_publication(
        &self,
        session: GameSessionId,
    ) -> bool {
        let parties = &self.states.quest_callbacks.source_boss_parties;
        loop {
            // Register before inspecting the reservation so a concurrent release wakes us.
            let finished = parties.finished.notified();
            match parties.contains(session) {
                Some(true) => finished.await,
                Some(false) => return true,
                None => return false,
            }
        }
    }

    pub(super) async fn source_boss_fence(
        &self,
        session: GameSessionId,
    ) -> Result<
        crate::durability::character_progression::CurrentCharacterGameplayFence,
        UseDisposition,
    > {
        match super::super::AdmissionRetryBudget::for_command(self.root)
            .retry_preflight("source_boss_fence", || {
                self.current_quest_fence_durable(session)
            })
            .await
        {
            Ok(Some(fence)) => Ok(fence),
            Err(DurabilityError::RootUnavailable | DurabilityError::RootPassDeadlineExceeded) => {
                Err(UseDisposition::Exhausted)
            }
            _ => Err(UseDisposition::Rejected),
        }
    }

    pub(super) async fn execute_source_boss_lever(
        &self,
        actor: ExactActorRef,
        expected: MovementPositionSnapshot,
        permit: SpellLanePermit,
        publication: &AtomicBool,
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
        let session = command.game_session_id();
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
                epoch: self.reset_epoch,
            }
        };
        drop(permit);
        let mut party = Vec::new();
        for &(_, _, member_session, lease) in &roster.members {
            let fence = match self.source_boss_fence(member_session).await {
                Ok(fence) => fence,
                Err(disposition) => return disposition,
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
            party: party.clone(),
        };
        #[cfg(test)]
        if let Ok(barrier) = PRE_SOURCE_BOSS_CHARGE.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        let projection = OnceLock::new();
        let context = (self, &source_use, &roster, party.as_slice(), &projection);
        let charge = |operation| {
            self.root.source_boss_lever_admission_with(
                self.character,
                self.holder,
                admission.clone(),
                roster.epoch,
                operation,
                &context,
                move |&(owner, source, roster, party, projection), commit| {
                    Box::pin(async move {
                        if operation == SourceBossAdmission::Commit {
                            match owner.stage_source_boss_charge(actor, source, roster, party)? {
                                Ok(lever) => {
                                    if projection.set(lever).is_err() {
                                        return Err(DurabilityError::InvalidStoredState);
                                    }
                                    publication.store(true, Ordering::Relaxed);
                                }
                                Err(disposition) => return Ok(disposition),
                            }
                        }
                        commit.await?;
                        #[cfg(test)]
                        if operation == SourceBossAdmission::Commit
                            && owner
                                .states
                                .quest_callbacks
                                .lose_source_boss_commit_ack
                                .swap(false, Ordering::AcqRel)
                        {
                            return Err(DurabilityError::CommitOutcomeUnknown);
                        }
                        Ok(UseDisposition::Committed)
                    })
                },
            )
        };
        let retry = super::super::AdmissionRetryBudget::for_command(self.root);
        let paid = retry
            .retry_preflight("source_boss_admission", || {
                charge(SourceBossAdmission::Commit)
            })
            .await;
        drop(retry);
        let paid = if projection.get().is_some()
            && matches!(
                paid,
                Err(DurabilityError::CommitOutcomeUnknown
                    | DurabilityError::RootPassDeadlineExceeded)
            ) {
            // Receipt recovery starts after the original COMMIT wait. Only
            // the SQL proof needs a retry budget; publication waits for the owner.
            super::super::AdmissionRetryBudget::for_root(&session, self.root)
                .retry_preflight("source_boss_admission_reconcile", || {
                    charge(SourceBossAdmission::Reconcile)
                })
                .await
        } else {
            paid
        };
        match paid {
            Ok(Some(UseDisposition::Committed)) => {}
            Ok(Some(disposition)) => return disposition,
            Ok(None) => return UseDisposition::Rejected,
            Err(DurabilityError::RootUnavailable | DurabilityError::RootPassDeadlineExceeded)
                if projection.get().is_none() =>
            {
                return UseDisposition::Exhausted;
            }
            Err(error) => {
                super::super::operator_event(&format!(
                    "source_boss_admission_deferred reason={error:?}"
                ));
                return UseDisposition::Rejected;
            }
        }
        let Some(publication) = projection.into_inner() else {
            return UseDisposition::Rejected;
        };
        #[cfg(test)]
        if self
            .states
            .quest_callbacks
            .interrupt_source_boss_before_projection
            .swap(false, Ordering::AcqRel)
        {
            return UseDisposition::Rejected;
        }

        #[cfg(test)]
        if let Ok(barrier) = SOURCE_BOSS_PAID.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }

        // Build against the current carrier. The pre-COMMIT stage was only a
        // validation and must never replace unrelated changes made during SQL.
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if !self.source_boss_roster_current(&runtime, actor, &source_use, &roster, &party) {
            return UseDisposition::Rejected;
        }
        let staged =
            match self.stage_source_boss(&mut runtime, &mut states, actor, session, &source_use) {
                Ok(staged) => staged,
                Err(disposition) => return disposition,
            };
        self.publish_source_boss(staged, &mut states, source_use.map, publication.lever);
        UseDisposition::Committed
    }

    fn stage_source_boss_charge(
        &self,
        actor: ExactActorRef,
        source: &SourceBossUse<'_>,
        roster: &SourceBossRoster,
        party: &[CurrentCharacterItemFence],
    ) -> Result<Result<SourceBossPublication<'_>, UseDisposition>, DurabilityError> {
        // The transaction can only make a non-blocking visit to the owner.
        // The party and lever reservations outlive the channel lane.
        let Some(_permit) = self.spell_lane.try_acquire_unparked() else {
            return Err(DurabilityError::RootUnavailable);
        };
        let (Ok(mut runtime), Ok(mut states)) =
            (self.runtime.try_lock(), self.states.spell_states.try_lock())
        else {
            return Err(DurabilityError::RootUnavailable);
        };
        if !self.source_boss_roster_current(&runtime, actor, source, roster, party)
            || roster
                .members
                .iter()
                .any(|&(_, _, session, _)| self.states.quest_callbacks.closing(session))
        {
            return Ok(Err(UseDisposition::Rejected));
        }
        if roster
            .members
            .iter()
            .any(|&(_, _, session, _)| self.source_boss_publishing(session))
        {
            return Err(DurabilityError::RootUnavailable);
        }
        let Some(lever) =
            source
                .map
                .facts
                .reserve_source_boss_lever(source.key, source.revision, source.after)
        else {
            return Ok(Err(UseDisposition::Rejected));
        };
        let (QuestCause::Use(command), Some(encounter)) =
            (source.cause, &source.callback.effects.encounter)
        else {
            return Ok(Err(UseDisposition::Rejected));
        };
        match self.stage_source_boss(
            &mut runtime,
            &mut states,
            actor,
            command.game_session_id(),
            source,
        ) {
            Ok(_) => {
                let parties = &self.states.quest_callbacks.source_boss_parties;
                parties
                    .reservations
                    .lock()
                    .map_err(|_| DurabilityError::InvalidStoredState)?
                    .push(PartyReservation {
                        key: source.key,
                        sessions: roster
                            .members
                            .iter()
                            .map(|&(_, _, session, _)| session)
                            .collect(),
                        encounter: encounter.clone(),
                    });
                Ok(Ok(SourceBossPublication {
                    _party: PublishingParty {
                        parties,
                        key: source.key,
                    },
                    lever,
                }))
            }
            Err(disposition) => Ok(Err(disposition)),
        }
    }

    fn source_boss_roster_current(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        source: &SourceBossUse<'_>,
        roster: &SourceBossRoster,
        party: &[CurrentCharacterItemFence],
    ) -> bool {
        let (QuestCause::Use(command), Some(encounter)) =
            (source.cause, &source.callback.effects.encounter)
        else {
            return false;
        };
        let Some((lever_position, _)) = crate::map::view::placement_of(source.key) else {
            return false;
        };
        let Some(at) = native(roster.expected.position()) else {
            return false;
        };
        party.len() == roster.members.len()
            && runtime.owner_fence().is_ok()
            && runtime.binding() == roster.binding
            && runtime.content_pin().activation_sequence() == roster.activation
            && self.reset_epoch == roster.epoch
            && runtime
                .daily_boost()
                .is_none_or(|choice| choice.reset_epoch <= roster.epoch)
            && runtime.read_actor_position(actor) == Ok(roster.expected)
            && source.map.facts.object_revision(source.key) == source.revision
            && matches(source.map, source.callback, source.key)
            && source.callback.reaches(
                Position {
                    x: at.x,
                    y: at.y,
                    floor: at.floor,
                },
                Position {
                    x: lever_position.x,
                    y: lever_position.y,
                    floor: lever_position.floor,
                },
            )
            && world_requirements_match(source.map, source.callback)
            && self.ground_requirements_match(runtime, source.map, source.callback)
            && super::clear_area::area_is_clear(runtime, source.callback)
            && runtime
                .player_control_facts(actor, command.game_session_id())
                .is_ok_and(|facts| facts.control_loss.is_none())
            && roster.members.iter().all(|&(actor, _, session, _)| {
                runtime
                    .player_control_facts(actor, session)
                    .is_ok_and(|facts| facts.control_loss.is_none())
                    && !self.states.newhaven_travel.held(session)
                    && !self.states.dawnport_departures.held(session)
                    && !self.states.player_trades.open(session)
            })
            && source_boss_members(runtime, encounter)
                .is_ok_and(|members| members == roster.members)
            && roster
                .members
                .iter()
                .zip(party)
                .all(|(&(actor, _, _, _), fence)| {
                    self.activity_runtimes
                        .connection(fence.game_session_id)
                        .is_none_or(|current| {
                            current.runtime_actor == Some(actor)
                                && current.item_fence == Some(*fence)
                        })
                })
    }
}

pub(super) fn source_boss_lever(callback: &Callback) -> Option<SourceBossLever> {
    match callback.key.as_str() {
        source::KEY => Some(SourceBossLever::CourtWarlock),
        "oteryn:quest-callback/nrwicked/arbaziloth" => Some(SourceBossLever::Arbaziloth),
        _ => None,
    }
}
