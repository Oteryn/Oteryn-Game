//! Source boss lever USE uses shared encounter admission and Character cooldowns.
use super::*;
use crate::durability::{
    DurabilityError,
    boss_encounter::{SourceBossAdmission, SourceBossLever, SourceBossReservation},
};
use crate::gameplay_transport::session_ingress::{SourceBossUseReceipt, UseReceipt};
use oteryn_gameplay_quests::quest::world_callbacks::court_warlock as source;

pub(super) struct SourceBossUse<'a> {
    pub(super) map: &'a BundleMap,
    pub(super) callback: &'a Callback,
    pub(super) key: u64,
    pub(super) revision: u64,
    pub(super) after: crate::map::view::EntryFacts,
    pub(super) cause: QuestCause,
    pub(super) lever: SourceBossLever,
}

type PartyMember = (
    ExactActorRef,
    MovementPositionSnapshot,
    GameSessionId,
    crate::foundation::CharacterLease,
);

pub(super) struct PendingSourceBoss {
    receipt: std::sync::Arc<SourceBossUseReceipt>,
    wire: Option<CommandRef>,
    roster: Vec<PartyMember>,
    slots: oteryn_gameplay_entities::carrier::encounter_access::ReservedQuestEncounter,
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
        } = source_use;
        let QuestCause::Use(command) = cause else {
            return UseDisposition::Rejected;
        };
        let Some(encounter) = &callback.effects.encounter else {
            return UseDisposition::Rejected;
        };
        let census = |runtime: &ChannelRuntimeV1| {
            runtime
                .positioned_melee_census()
                .ok()?
                .into_iter()
                .filter_map(|(member, at, session)| {
                    let session = session?;
                    encounter
                        .players
                        .iter()
                        .any(|p| local(p.from) == at.position())
                        .then(|| {
                            runtime
                                .bound_attacker_lease(member, session)
                                .ok()
                                .map(|lease| (member, at, session, lease))
                        })
                })
                .collect::<Option<Vec<_>>>()
        };
        let roster = {
            let (mut runtime, mut states) = self.lock_callback_guards().await;
            runtime.reclaim_abandoned_quest_encounter();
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
            let Some(roster) = census(&runtime) else {
                return UseDisposition::Rejected;
            };
            roster
        };
        let mut party = Vec::with_capacity(roster.len());
        for &(_, _, member_session, lease) in &roster {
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
            SourceBossLever::Cradle => b"cradle:lever:v1".to_vec(),
            SourceBossLever::Arbaziloth => b"arbaziloth:lever:v2".to_vec(),
            SourceBossLever::Drume => b"drume:lever:v1".to_vec(),
            SourceBossLever::FacelessBane => b"faceless-bane:lever:v1".to_vec(),
            SourceBossLever::NightmareBeast => b"nightmare-beast:lever:v1".to_vec(),
            lever => lever.boss_key().as_bytes().to_vec(),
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
            initiator: session,
            party,
        };
        let receipt = std::sync::Arc::new(SourceBossUseReceipt {
            admission: admission.clone(),
            published: std::sync::atomic::AtomicBool::new(false),
        });
        {
            let (mut runtime, mut states) = self.lock_callback_guards().await;
            let Ok(mut pending) = self.states.quest_callbacks.source_boss.lock() else {
                return UseDisposition::Rejected;
            };
            if pending.is_some()
                || census(&runtime).as_ref() != Some(&roster)
                || !party_is_current(&runtime, &states, &roster, &admission)
                || roster
                    .iter()
                    .any(|(_, _, session, _)| self.states.quest_callbacks.closing(*session))
            {
                return UseDisposition::StaleState;
            }
            let Some(projection) = map.facts.reserve_source_boss_lever(key, revision, after) else {
                return UseDisposition::Rejected;
            };
            let staged = match self.stage_source_boss(
                &mut runtime,
                &mut states,
                actor,
                session,
                &source_use,
            ) {
                Ok(staged) => staged,
                Err(disposition) => return disposition,
            };
            let Ok(slots) = staged.reserve_native() else {
                return UseDisposition::Rejected;
            };
            let wire = self
                .states
                .command_ingress
                .pending(command)
                .then_some(command);
            *pending = Some(PendingSourceBoss {
                receipt: std::sync::Arc::clone(&receipt),
                wire,
                roster,
                slots,
                projection: Some(projection),
                actor,
                session,
                callback: callback.clone(),
                key,
                revision,
                after,
                cause,
            });
            if wire.is_some() {
                self.states.command_ingress.set_use_receipt(
                    command,
                    Some(UseReceipt::SourceBoss(std::sync::Arc::clone(&receipt))),
                );
            }
        }
        #[cfg(test)]
        if let Ok(barrier) = PRE_SOURCE_BOSS_CHARGE.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        let retry = super::super::AdmissionRetryBudget::for_command(self.root);
        let paid = retry
            .retry_durability("source_boss_admission", || {
                self.source_boss_admission(&admission, SourceBossAdmission::Commit)
            })
            .await;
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
        let paid = if matches!(
            paid,
            Err(DurabilityError::CommitOutcomeUnknown | DurabilityError::RootPassDeadlineExceeded)
        ) {
            retry
                .retry_durability("source_boss_admission_reconcile", || {
                    self.source_boss_admission(&admission, SourceBossAdmission::Reconcile)
                })
                .await
        } else {
            paid
        };
        if matches!(paid, Ok(true)) {
            #[cfg(test)]
            if self
                .states
                .quest_callbacks
                .interrupt_source_boss_before_projection
                .swap(false, std::sync::atomic::Ordering::AcqRel)
            {
                self.states.command_ingress.mark_use_unsettled(command);
                return UseDisposition::Rejected;
            }
        }
        match self.finish_source_boss_payment(map, &receipt, paid).await {
            Some(disposition) => disposition,
            None => {
                self.states.command_ingress.mark_use_unsettled(command);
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
                    .is_some_and(|record| record.roster.iter().any(|member| member.2 == session))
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
                pending
                    .as_ref()
                    .is_some_and(|record| record.session == session)
            })
    }

    pub(super) async fn retry_direct_source_boss(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &BundleMap,
        key: u64,
        revision: u64,
    ) -> Option<UseDisposition> {
        let initiator = command.item_fence?;
        let matching = || {
            self.states
                .quest_callbacks
                .source_boss
                .lock()
                .ok()?
                .as_ref()
                .filter(|record| {
                    record.wire.is_none()
                        && record.actor == actor
                        && record.session == command.game_session_id
                        && record.key == key
                        && record.revision == revision
                        && record.receipt.admission.party.contains(&initiator)
                })
                .map(|record| std::sync::Arc::clone(&record.receipt))
        };
        matching()?;
        let Some(_permit) = self.spell_lane_permit().await else {
            return Some(UseDisposition::Rejected);
        };
        let receipt = matching()?;
        Some(
            self.retry_source_boss_payment(map, &receipt)
                .await
                .unwrap_or(UseDisposition::Rejected),
        )
    }

    pub(in crate::gameplay_transport) async fn reconcile_source_boss(
        &self,
        session: Option<GameSessionId>,
    ) -> bool {
        let current = || {
            self.states
                .quest_callbacks
                .source_boss
                .lock()
                .ok()?
                .as_ref()
                .filter(|record| {
                    session.is_none_or(|session| {
                        record.roster.iter().any(|member| member.2 == session)
                    })
                })
                .map(|record| (std::sync::Arc::clone(&record.receipt), record.wire))
        };
        if current().is_none() {
            return true;
        }
        let Some(_permit) = self.spell_lane_permit().await else {
            return false;
        };
        let Some((receipt, wire)) = current() else {
            return true;
        };
        if wire.is_some_and(|command| {
            self.states.command_ingress.pending(command)
                && !self.states.command_ingress.use_unsettled(command)
        }) {
            return false;
        }
        let Some(map) = self.bundle_map() else {
            return false;
        };
        let Some(disposition) = self.retry_source_boss_payment(map, &receipt).await else {
            return false;
        };
        if let Some(command) = wire {
            self.states
                .command_ingress
                .complete_item_use(command, disposition);
        }
        true
    }

    async fn retry_source_boss_payment(
        &self,
        map: &BundleMap,
        receipt: &SourceBossUseReceipt,
    ) -> Option<UseDisposition> {
        let paid = self
            .source_boss_admission(&receipt.admission, SourceBossAdmission::Reconcile)
            .await;
        self.finish_source_boss_payment(map, receipt, paid).await
    }

    async fn finish_source_boss_payment(
        &self,
        map: &BundleMap,
        receipt: &SourceBossUseReceipt,
        paid: Result<bool, DurabilityError>,
    ) -> Option<UseDisposition> {
        use std::sync::atomic::Ordering;
        let admission = &receipt.admission;
        let published = if receipt.published.load(Ordering::Acquire) {
            true
        } else if !paid.ok()? {
            self.clear_source_boss(admission.id);
            return Some(UseDisposition::Rejected);
        } else {
            if !self
                .source_boss_admission(admission, SourceBossAdmission::BeginPublication)
                .await
                .ok()?
            {
                return None;
            }
            let (mut runtime, mut states) = self.lock_callback_guards().await;
            let mut pending = self.states.quest_callbacks.source_boss.lock().ok()?;
            let record = pending
                .as_mut()
                .filter(|record| record.receipt.admission.id == admission.id)?;
            let published = record.slots.publish(&mut runtime, |runtime| {
                if !party_is_current(runtime, &states, &record.roster, admission) {
                    return false;
                }
                let source = SourceBossUse {
                    map,
                    callback: &record.callback,
                    key: record.key,
                    revision: record.revision,
                    after: record.after,
                    cause: record.cause,
                    lever: admission.lever,
                };
                let Ok(staged) = self.stage_source_boss(
                    runtime,
                    &mut states,
                    record.actor,
                    record.session,
                    &source,
                ) else {
                    return false;
                };
                let Some(projection) = record.projection.take() else {
                    return false;
                };
                self.publish_source_boss(staged, &mut states, map, projection);
                true
            });
            receipt.published.store(published, Ordering::Release);
            published
        };
        let operation = if published {
            SourceBossAdmission::FinishPublication
        } else {
            SourceBossAdmission::Abandon
        };
        if !self
            .source_boss_admission(admission, operation)
            .await
            .ok()?
        {
            return None;
        }
        self.clear_source_boss(admission.id);
        Some(if published {
            UseDisposition::Committed
        } else {
            UseDisposition::Rejected
        })
    }

    fn clear_source_boss(&self, id: [u8; 16]) {
        if let Ok(mut pending) = self.states.quest_callbacks.source_boss.lock()
            && pending
                .as_ref()
                .is_some_and(|record| record.receipt.admission.id == id)
        {
            *pending = None;
        }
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

fn party_is_current(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    roster: &[PartyMember],
    admission: &SourceBossReservation,
) -> bool {
    admission.party.iter().all(|fence| {
        roster.iter().any(|&(actor, position, session, lease)| {
            session == fence.game_session_id
                && runtime.read_actor_position(actor) == Ok(position)
                && runtime.binding().runtime_scope() == fence.runtime_scope
                && runtime.binding().scope_generation() == fence.scope_ownership_generation
                && runtime.bound_attacker_lease(actor, session) == Ok(lease)
                && states.current_cooldown_transport(
                    actor,
                    session,
                    fence.connection_generation.get(),
                )
        })
    })
}

pub(super) fn source_boss_lever(callback: &Callback) -> Option<SourceBossLever> {
    match callback.key.as_str() {
        "oteryn:quest-callback/lion-drume-entry" => Some(SourceBossLever::Drume),
        source::KEY => Some(SourceBossLever::CourtWarlock),
        "oteryn:quest-callback/dream-courts/faceless-bane" => Some(SourceBossLever::FacelessBane),
        "oteryn:quest-callback/dream-courts/the-nightmare-beast" => {
            Some(SourceBossLever::NightmareBeast)
        }
        oteryn_gameplay_quests::quest::world_callbacks::cradle::KEY => {
            Some(SourceBossLever::Cradle)
        }
        "oteryn:quest-callback/nrwicked/arbaziloth" => Some(SourceBossLever::Arbaziloth),
        "oteryn:quest-callback/q115-feaster-dread-maiden" => Some(SourceBossLever::DreadMaiden),
        "oteryn:quest-callback/q115-feaster-fear-feaster" => Some(SourceBossLever::FearFeaster),
        "oteryn:quest-callback/q115-feaster-pale-worm" => Some(SourceBossLever::PaleWorm),
        "oteryn:quest-callback/q115-feaster-unwelcome" => Some(SourceBossLever::Unwelcome),
        "oteryn:quest-callback/questpc7-forgotten-lloyd-lever" => Some(SourceBossLever::Lloyd),
        "oteryn:quest-callback/secret-library/lokathmor" => Some(SourceBossLever::Lokathmor),
        "oteryn:quest-callback/secret-library/mazzinor" => Some(SourceBossLever::Mazzinor),
        "oteryn:quest-callback/secret-library/ghulosh" => Some(SourceBossLever::Ghulosh),
        "oteryn:quest-callback/secret-library/gorzindel" => Some(SourceBossLever::Gorzindel),
        "oteryn:quest-callback/secret-library/oberon" => Some(SourceBossLever::Oberon),
        "oteryn:quest-callback/secret-library/finale" => Some(SourceBossLever::ScourgeOfOblivion),
        "oteryn:quest-callback/too-hot/brainstealer-lever" => Some(SourceBossLever::Brainstealer),
        "oteryn:quest-callback/questpc7-grave-zelos-lever" => Some(SourceBossLever::KingZelos),
        "oteryn:quest-callback/first-dragon-source-finale" => Some(SourceBossLever::FirstDragon),
        _ => None,
    }
}
