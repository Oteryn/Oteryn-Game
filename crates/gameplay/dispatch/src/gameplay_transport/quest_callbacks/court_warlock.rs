//! Source boss lever USE uses shared encounter admission and Character cooldowns.
use super::*;
use crate::durability::{
    DurabilityError,
    boss_encounter::{SourceBossAdmission, SourceBossLever, SourceBossReservation},
};
use oteryn_gameplay_quests::quest::world_callbacks::court_warlock as source;

pub(super) struct SourceBossUse<'a> {
    pub(super) map: &'a BundleMap,
    pub(super) callback: &'a Callback,
    pub(super) key: u64,
    pub(super) revision: u64,
    pub(super) after: crate::map::view::EntryFacts,
    pub(super) cause: QuestCause,
    pub(super) lever: SourceBossLever,
    pub(super) publication: Option<&'a std::sync::atomic::AtomicBool>,
}

/// The SQL receipt remains the authority for payment. Keep the command identity
/// for a fresh USE by the same party if publication was interrupted.
pub(super) type PendingBossAdmissions = std::collections::HashMap<
    (u64, Vec<[u8; 16]>),
    (
        oteryn_gameplay_entities::ScopeRuntimeAssignmentBinding,
        std::time::Instant,
        [u8; 16],
    ),
>;

tokio::task_local! {
    pub(super) static INITIATOR_FENCE: crate::durability::item_transfer::CurrentCharacterItemFence;
}

pub(super) struct PendingSourceBoss {
    admission: SourceBossReservation,
    wire_command: Option<crate::foundation::CommandRef>,
    staged: super::encounter::ReservedSourceBoss,
    projection: Option<crate::map::facts::SourceBossLeverProjection>,
    actor: ExactActorRef,
    session: GameSessionId,
    callback: Callback,
    key: u64,
    revision: u64,
    after: crate::map::view::EntryFacts,
    cause: QuestCause,
}

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static PRE_SOURCE_BOSS_CHARGE:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn execute_source_boss_lever(
        &self,
        mut runtime_guard: tokio::sync::MutexGuard<'_, ChannelRuntimeV1>,
        mut states_guard: tokio::sync::MutexGuard<'_, ChannelSpellStates>,
        actor: ExactActorRef,
        session: GameSessionId,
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
            publication,
        } = source_use;
        let QuestCause::Use(command) = cause else {
            return UseDisposition::Rejected;
        };
        let Ok(initiator) = INITIATOR_FENCE.try_with(|fence| *fence) else {
            return UseDisposition::Rejected;
        };
        let (runtime, states) = (&mut *runtime_guard, &mut *states_guard);
        let ready = self.execute_quest_encounter(
            runtime, states, actor, session, map, callback, key, revision, after, true, cause,
            None, None,
        );
        if ready != UseDisposition::Committed {
            return ready;
        }
        let Some(encounter) = &callback.effects.encounter else {
            return UseDisposition::Rejected;
        };
        let staging = |runtime: &ChannelRuntimeV1| {
            let mut census = runtime.positioned_melee_census()?;
            census.retain(|(_, at, _)| {
                encounter
                    .players
                    .iter()
                    .any(|p| local(p.from) == at.position())
            });
            Ok::<_, crate::domain::carrier_values::CarrierError>(census)
        };
        let Ok(census) = staging(runtime) else {
            return UseDisposition::Rejected;
        };
        drop(states_guard);
        drop(runtime_guard);
        let mut observed = Vec::new();
        for &(member, _, member_session) in &census {
            let Some(member_session) = member_session else {
                continue;
            };
            let fence = if member == actor && member_session == session {
                initiator
            } else {
                let Ok(Some(fence)) = self.current_quest_fence(member_session).await else {
                    return UseDisposition::Rejected;
                };
                fence.item_fence()
            };
            observed.push((member, member_session, fence));
        }
        let (mut runtime_guard, mut states_guard) = self.lock_callback_guards().await;
        let (runtime, states) = (&mut *runtime_guard, &mut *states_guard);
        if staging(runtime).ok().as_ref() != Some(&census) {
            return UseDisposition::StaleState;
        }
        let party_is_current = |runtime: &ChannelRuntimeV1, states: &ChannelSpellStates| {
            observed.iter().all(|&(member, member_session, fence)| {
                fence.game_session_id == member_session
                    && fence.runtime_scope == runtime.binding().runtime_scope()
                    && fence.scope_ownership_generation == runtime.binding().scope_generation()
                    && states.current_cooldown_transport(
                        member,
                        member_session,
                        fence.connection_generation.get(),
                    )
                    && runtime
                        .bound_attacker_lease(member, member_session)
                        .is_ok_and(|lease| {
                            lease.character_id().as_bytes() == fence.character_id.as_bytes()
                                && lease.generation() == fence.character_lease_generation
                        })
            })
        };
        if !party_is_current(runtime, states)
            || observed
                .iter()
                .any(|(_, member_session, _)| self.states.quest_callbacks.closing(*member_session))
        {
            return UseDisposition::Rejected;
        }
        let party = observed.iter().map(|(_, _, fence)| *fence).collect();
        // Key and revision describe the wire target. Current party fences
        // authorize the write but are never part of the command identity.
        let mut identity = match lever {
            SourceBossLever::CourtWarlock => b"cwarlock:lever:v2".to_vec(),
            SourceBossLever::Arbaziloth => b"arbaziloth:lever:v2".to_vec(),
        };
        identity.extend_from_slice(&key.to_be_bytes());
        identity.extend_from_slice(&revision.to_be_bytes());
        let mut admission = SourceBossReservation {
            id: super::super::npc_trade_command::derived(
                &identity,
                command.game_session_id(),
                command.command_id().get(),
            ),
            lever,
            party,
        };
        let Some(lever_projection) = map.facts.reserve_source_boss_lever(key, revision, after)
        else {
            return UseDisposition::Rejected;
        };
        let direct = if self.states.command_ingress.pending(command) {
            let staged = match self.stage_source_boss(runtime, states, actor, session, &source_use)
            {
                Ok(staged) => staged,
                Err(disposition) => return disposition,
            };
            let Ok(mut pending) = self.states.quest_callbacks.source_boss.lock() else {
                return UseDisposition::Rejected;
            };
            if pending.is_some() {
                return UseDisposition::Rejected;
            }
            *pending = Some(PendingSourceBoss {
                admission: admission.clone(),
                wire_command: Some(command),
                staged,
                projection: Some(lever_projection),
                actor,
                session,
                callback: callback.clone(),
                key,
                revision,
                after,
                cause,
            });
            None
        } else {
            let reserved =
                match self.reserve_direct_source_boss(runtime, states, actor, session, &source_use)
                {
                    Ok(reserved) => reserved,
                    Err(disposition) => return disposition,
                };
            Some((reserved, lever_projection))
        };
        let mut characters: Vec<_> = admission
            .party
            .iter()
            .map(|member| *member.character_id.as_bytes())
            .collect();
        characters.sort_unstable();
        let party_key = (key, characters);
        let pending = &self.states.quest_callbacks.boss_admissions;
        let fresh_id = admission.id;
        let binding = runtime.binding();
        let recovering = direct.is_some() && {
            let mut pending = pending
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            pending.retain(|_, (owner, since, _)| {
                *owner == binding && since.elapsed() < std::time::Duration::from_secs(20 * 60 * 60)
            });
            let recovering = pending.contains_key(&party_key);
            admission.id = pending
                .entry(party_key.clone())
                .or_insert((binding, std::time::Instant::now(), admission.id))
                .2;
            recovering
        };
        drop(states_guard);
        drop(runtime_guard);
        #[cfg(test)]
        if let Ok(barrier) = PRE_SOURCE_BOSS_CHARGE.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        if let Some(publication) = publication {
            publication.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let retry = super::super::AdmissionRetryBudget::for_command(self.root);
        let receipt = if recovering {
            retry
                .retry_durability("source_boss_admission_reconcile", || {
                    self.source_boss_admission(&admission, SourceBossAdmission::Reconcile)
                })
                .await
        } else {
            Ok(false)
        };
        let paid = if matches!(receipt, Ok(false)) {
            if admission.id != fresh_id {
                pending
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .insert(
                        party_key.clone(),
                        (binding, std::time::Instant::now(), fresh_id),
                    );
            }
            admission.id = fresh_id;
            retry
                .retry_durability("source_boss_admission", || {
                    self.source_boss_admission(&admission, SourceBossAdmission::Commit)
                })
                .await
        } else {
            receipt
        };
        #[cfg(test)]
        let paid = if matches!(paid, Ok(true))
            && self
                .states
                .quest_callbacks
                .lose_source_boss_commit_ack
                .swap(false, std::sync::atomic::Ordering::AcqRel)
        {
            Err(DurabilityError::CommitOutcomeUnknown)
        } else {
            paid
        };
        let ambiguous = matches!(
            paid,
            Err(DurabilityError::CommitOutcomeUnknown | DurabilityError::RootPassDeadlineExceeded)
        );
        let paid = if ambiguous {
            retry
                .retry_durability("source_boss_admission_reconcile", || {
                    self.source_boss_admission(&admission, SourceBossAdmission::Reconcile)
                })
                .await
        } else {
            paid
        };
        let Some((reserved, lever_projection)) = direct else {
            return match paid {
                Ok(true) => {
                    #[cfg(test)]
                    if self
                        .states
                        .quest_callbacks
                        .interrupt_source_boss_before_projection
                        .swap(false, std::sync::atomic::Ordering::AcqRel)
                    {
                        return UseDisposition::Rejected;
                    }
                    if self.publish_paid_source_boss(map, admission.id).await {
                        UseDisposition::Committed
                    } else {
                        UseDisposition::Rejected
                    }
                }
                Ok(false) => {
                    self.clear_source_boss(admission.id);
                    UseDisposition::Rejected
                }
                Err(_) => UseDisposition::Rejected,
            };
        };
        let (mut runtime, mut states) = self.lock_callback_guards().await;
        match paid {
            Ok(true) => {
                #[cfg(test)]
                if self
                    .states
                    .quest_callbacks
                    .interrupt_source_boss_before_projection
                    .swap(false, std::sync::atomic::Ordering::AcqRel)
                {
                    reserved.slots.cancel(&mut runtime);
                    return UseDisposition::Rejected;
                }
                if !party_is_current(&runtime, &states)
                    || staging(&runtime).ok().as_ref() != Some(&census)
                {
                    reserved.slots.cancel(&mut runtime);
                    return UseDisposition::StaleState;
                }
                let disposition = self.publish_reserved_encounter(
                    reserved,
                    &mut runtime,
                    &mut states,
                    actor,
                    session,
                    map,
                    callback,
                    key,
                    revision,
                    after,
                    cause,
                    lever_projection,
                    None,
                );
                if disposition == UseDisposition::Committed {
                    pending
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .remove(&party_key);
                }
                disposition
            }
            Ok(false) => {
                reserved.slots.cancel(&mut runtime);
                if !recovering && !ambiguous {
                    pending
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .remove(&party_key);
                }
                UseDisposition::Rejected
            }
            Err(error) => {
                reserved.slots.cancel(&mut runtime);
                super::super::operator_event(&format!(
                    "source_boss_admission_deferred reason={error:?}"
                ));
                UseDisposition::Rejected
            }
        }
    }

    pub(super) fn has_pending_source_boss(&self, session: GameSessionId) -> bool {
        self.states
            .quest_callbacks
            .source_boss
            .lock()
            .map_or(true, |pending| {
                pending
                    .as_ref()
                    .is_some_and(|p| p.staged.players.iter().any(|player| player.1 == session))
            })
    }

    pub(in crate::gameplay_transport) fn source_boss_use_unresolved(
        &self,
        session: GameSessionId,
    ) -> bool {
        self.states
            .quest_callbacks
            .source_boss
            .lock()
            .map_or(true, |pending| {
                pending.as_ref().is_some_and(|p| p.session == session)
            })
    }

    fn clear_source_boss(&self, id: [u8; 16]) -> bool {
        if let Ok(mut pending) = self.states.quest_callbacks.source_boss.lock()
            && let Some(entry) = pending.as_ref().filter(|entry| entry.admission.id == id)
            && entry.wire_command.is_none_or(|cmd| {
                self.states
                    .command_ingress
                    .complete_item_use(cmd, UseDisposition::Rejected)
                    .is_some()
            })
        {
            *pending = None;
            return true;
        }
        false
    }

    pub(in crate::gameplay_transport) async fn reconcile_source_boss(
        &self,
        session: Option<GameSessionId>,
    ) -> bool {
        let admission = || {
            self.states
                .quest_callbacks
                .source_boss
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref()
                .filter(|p| {
                    session.is_none_or(|session| {
                        p.staged.players.iter().any(|player| player.1 == session)
                    })
                })
                .map(|p| (p.admission.clone(), p.wire_command))
        };
        if admission().is_none() {
            return true;
        }
        let Some(_permit) = self.spell_lane_permit().await else {
            return false;
        };
        let Some((admission, wire_command)) = admission() else {
            return true;
        };
        // The active dispatcher must see its pending original before the owner sweep can settle it.
        if wire_command.is_some_and(|command| self.states.command_ingress.pending(command)) {
            return false;
        }
        let read_receipt =
            || self.source_boss_admission(&admission, SourceBossAdmission::Reconcile);
        let paid = if session.is_some() {
            super::super::AdmissionRetryBudget::for_command(self.root)
                .retry_durability("source_boss_admission_reconcile", read_receipt)
                .await
        } else {
            read_receipt().await
        };
        match paid {
            Ok(true) => match self.bundle_map() {
                Some(map) => self.publish_paid_source_boss(map, admission.id).await,
                None => false,
            },
            Ok(false) => self.clear_source_boss(admission.id),
            Err(_) => false,
        }
    }

    async fn publish_paid_source_boss(&self, map: &BundleMap, id: [u8; 16]) -> bool {
        let (mut runtime, mut states) = self.quest_turn_with(&self.states.spell_states).await;
        let Ok(mut pending) = self.states.quest_callbacks.source_boss.lock() else {
            return false;
        };
        let Some(p) = pending.as_mut().filter(|p| p.admission.id == id) else {
            return false;
        };
        let source = SourceBossUse {
            map,
            callback: &p.callback,
            key: p.key,
            revision: p.revision,
            after: p.after,
            cause: p.cause,
            lever: p.admission.lever,
            publication: None,
        };
        let published = p.projection.is_none()
            || p.staged.native.publish(&mut runtime, |runtime| {
                if p.admission.party.iter().any(|fence| {
                    !p.staged.players.iter().any(|(actor, session, position)| {
                        *session == fence.game_session_id
                            && runtime.read_actor_position(*actor) == Ok(*position)
                            && runtime.binding().runtime_scope() == fence.runtime_scope
                            && runtime.binding().scope_generation()
                                == fence.scope_ownership_generation
                            && states.current_cooldown_transport(
                                *actor,
                                *session,
                                fence.connection_generation.get(),
                            )
                            && runtime
                                .bound_attacker_lease(*actor, *session)
                                .is_ok_and(|lease| {
                                    lease.character_id().as_bytes() == fence.character_id.as_bytes()
                                        && lease.generation() == fence.character_lease_generation
                                })
                    })
                }) {
                    return false;
                }
                self.publish_paid_boss_projection(
                    runtime,
                    &mut states,
                    p.actor,
                    p.session,
                    &source,
                    &p.staged.players,
                    &mut p.projection,
                ) == UseDisposition::Committed
            });
        if published
            && p.wire_command.is_none_or(|cmd| {
                self.states
                    .command_ingress
                    .complete_item_use(cmd, UseDisposition::Committed)
                    .is_some()
            })
        {
            *pending = None;
            return true;
        }
        false
    }

    async fn source_boss_admission(
        &self,
        admission: &SourceBossReservation,
        operation: SourceBossAdmission,
    ) -> Result<bool, DurabilityError> {
        self.root
            .source_boss_lever_admission(
                self.character,
                self.holder,
                admission.clone(),
                self.reset_epoch,
                operation,
            )
            .await
    }
}

pub(super) fn source_boss_lever(callback: &Callback) -> Option<SourceBossLever> {
    match callback.key.as_str() {
        source::KEY => Some(SourceBossLever::CourtWarlock),
        "oteryn:quest-callback/nrwicked/arbaziloth" => Some(SourceBossLever::Arbaziloth),
        _ => None,
    }
}
