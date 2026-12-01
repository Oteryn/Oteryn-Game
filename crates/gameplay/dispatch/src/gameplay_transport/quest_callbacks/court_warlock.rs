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
        let (roster, lever_projection) = {
            let mut runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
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
            let Some(projection) = map.facts.reserve_source_boss_lever(key, revision, after) else {
                return UseDisposition::Rejected;
            };
            // Staging proves that the exact placement and room can publish. Rebuild
            // against the live carrier after I/O so unrelated owner turns survive.
            if let Err(disposition) =
                self.stage_source_boss(&mut runtime, &mut states, actor, session, &source_use)
            {
                return disposition;
            }
            (roster, projection)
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
        self.states.command_ingress.set_use_receipt(
            command,
            Some(UseReceipt::SourceBoss(std::sync::Arc::clone(&receipt))),
        );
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
        match paid {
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
                let opening = self
                    .source_boss_admission(&admission, SourceBossAdmission::BeginPublication)
                    .await;
                let opening = if matches!(opening, Err(DurabilityError::CommitOutcomeUnknown)) {
                    self.source_boss_admission(&admission, SourceBossAdmission::BeginPublication)
                        .await
                } else {
                    opening
                };
                if !matches!(opening, Ok(true)) {
                    if opening.is_err() {
                        self.states.command_ingress.mark_use_unsettled(command);
                    }
                    return UseDisposition::Rejected;
                }
                let disposition = {
                    let mut runtime = self.runtime.lock().await;
                    let mut states = self.states.spell_states.lock().await;
                    if census(&runtime).as_ref() != Some(&roster) {
                        UseDisposition::Rejected
                    } else {
                        match self.stage_source_boss(
                            &mut runtime,
                            &mut states,
                            actor,
                            session,
                            &source_use,
                        ) {
                            Ok(staged) => {
                                self.publish_source_boss(
                                    staged,
                                    &mut states,
                                    map,
                                    lever_projection,
                                );
                                receipt
                                    .published
                                    .store(true, std::sync::atomic::Ordering::Release);
                                UseDisposition::Committed
                            }
                            Err(disposition) => disposition,
                        }
                    }
                };
                let operation = if disposition == UseDisposition::Committed {
                    SourceBossAdmission::FinishPublication
                } else {
                    SourceBossAdmission::Abandon
                };
                let settled = retry
                    .retry_durability("source_boss_publication", || {
                        self.source_boss_admission(&admission, operation)
                    })
                    .await;
                if !matches!(settled, Ok(true)) {
                    self.states.command_ingress.mark_use_unsettled(command);
                }
                disposition
            }
            Ok(false) => UseDisposition::Rejected,
            Err(error) => {
                self.states.command_ingress.mark_use_unsettled(command);
                super::super::operator_event(&format!(
                    "source_boss_admission_deferred reason={error:?}"
                ));
                UseDisposition::Rejected
            }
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
