//! Source boss lever USE uses shared encounter admission and Character cooldowns.
use super::*;
use crate::durability::DurabilityError;
use crate::durability::boss_encounter::{
    SourceBossAdmission, SourceBossLever, SourceBossReservation,
};
use crate::durability::item_transfer::CurrentCharacterItemFence;
#[cfg(test)]
use crate::gameplay_transport::encounter_phases::{DoorCall, KillCharge};
use oteryn_gameplay_quests::quest::world_callbacks::court_warlock as source;
use std::sync::{
    Arc, OnceLock, Weak,
    atomic::{AtomicBool, Ordering},
};

use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::court_warlock::{
    LEVERS, SourceBossRoster, source_boss_members,
};
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::court_warlock::{PRE_SOURCE_BOSS_CHARGE, SOURCE_BOSS_COMMIT_ACK_LOST, SOURCE_BOSS_PAID};
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::court_warlock::{SourceBossMember, SourceBossUse, source_boss_lever};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::court_warlock::time_in_words;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Crystal actions_herald_lever.lua:29-30 registers the physical lever.
    /// This room uses the published W02 Instance owner and its retained handoff.
    pub(in crate::gameplay_transport) async fn use_herald_source_lever(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        target: &WorldObjectTarget,
    ) -> Result<Option<UseOutcome>, ()> {
        use super::super::world_map::{MapViewSource, resolve_map_target};
        if !matches!(
            actor.runtime_scope(),
            crate::foundation::RuntimeScopeRefV1::Channel { .. }
        ) {
            return Ok(None);
        }
        let (Some(map), Some(active)) = (self.bundle_map(), self.active_generation) else {
            return Ok(None);
        };
        let source = MapViewSource {
            overlay: &map.overlay,
            facts: &map.facts,
            content_generation: active.identity().client_artifact_digest(),
            reset_epoch: self.reset_epoch,
        };
        let Ok(target) = resolve_map_target(&source, target, |_| None::<()>) else {
            return Ok(None);
        };
        if (target.pos.x, target.pos.y, target.pos.floor) != LEVERS.herald_position
            || map
                .overlay
                .base()
                .tile(target.pos.x, target.pos.y, target.pos.floor)
                .and_then(|tile| tile.appearance(target.ordinal))
                != Some(LEVERS.herald_appearance)
        {
            return Ok(None);
        }
        let disposition = if let Some(admitted) =
            self.activity_runtimes.connection(command.game_session_id)
            && admitted.runtime_actor == Some(actor)
            && admitted.item_fence.is_some()
            && admitted.item_fence == command.item_fence
        {
            self.boss_activity_source_lever(
                admitted,
                command.command_id,
                crate::content::LogicalCell {
                    x: i32::from(target.pos.x),
                    y: i32::from(target.pos.y),
                    z: -i32::from(target.pos.floor),
                },
            )
            .await?
        } else {
            UseDisposition::Rejected
        };
        Ok(Some(UseOutcome {
            disposition,
            ..UseOutcome::rejected()
        }))
    }
}

#[cfg(test)]
impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(in crate::gameplay_transport) fn hold_source_boss_publication(
        &self,
        session: GameSessionId,
    ) -> Box<dyn std::any::Any + Send> {
        self.quests().hold_source_boss_publication(session)
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) fn source_boss_publishing(
        &self,
        session: GameSessionId,
    ) -> bool {
        self.quests().source_boss_publishing(session)
    }

    pub(in crate::gameplay_transport) async fn wait_source_boss_publication(
        &self,
        session: GameSessionId,
    ) -> bool {
        self.quests().wait_source_boss_publication(session).await
    }

    pub(super) async fn source_boss_fence(
        &self,
        session: GameSessionId,
    ) -> Result<
        crate::durability::character_progression::CurrentCharacterGameplayFence,
        UseDisposition,
    > {
        self.quests().source_boss_fence(session).await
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
            SourceBossLever::Cradle => b"cradle:lever:v1".to_vec(),
            SourceBossLever::Arbaziloth => b"arbaziloth:lever:v2".to_vec(),
            SourceBossLever::FacelessBane => b"faceless-bane:lever:v1".to_vec(),
            SourceBossLever::NightmareBeast => b"nightmare-beast:lever:v1".to_vec(),
            SourceBossLever::Drume => b"drume:lever:v1".to_vec(),
            lever => lever.boss().as_bytes().to_vec(),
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
        let staged = OnceLock::new();
        let active = Arc::new(());
        let context = (
            self,
            &source_use,
            &roster,
            party.as_slice(),
            &staged,
            &active,
        );
        let charge = |operation| {
            let admission = admission.clone();
            self.root.source_boss_lever_admission_with(
                self.character,
                self.holder,
                admission.clone(),
                roster.epoch,
                operation,
                &context,
                move |&(owner, source, roster, party, staged, active), commit| {
                    Box::pin(async move {
                        if operation == SourceBossAdmission::Commit {
                            match owner.stage_source_boss_charge(
                                actor,
                                source,
                                roster,
                                party,
                                &admission,
                                Arc::downgrade(active),
                            )? {
                                Ok(()) => {
                                    if staged.set(()).is_err() {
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
                            if let Ok(barrier) = SOURCE_BOSS_COMMIT_ACK_LOST.try_with(Arc::clone) {
                                barrier.0.notify_one();
                                barrier.1.notified().await;
                            }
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
        // Only this result belongs to the original payment write. A rejected
        // reconciliation fence below cannot prove that payment rolled back.
        if matches!(
            paid,
            Err(DurabilityError::CommitTransactionTimeout | DurabilityError::CommitRejected)
        ) {
            self.clear_source_boss(admission.id);
            return UseDisposition::Rejected;
        }
        let paid = if staged.get().is_some()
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
            Ok(None) => {
                if staged.get().is_some() {
                    self.clear_source_boss(admission.id);
                }
                self.tell_entry_waits(map, lever, session, &roster.members, &party)
                    .await;
                return UseDisposition::Rejected;
            }
            Err(error)
                if (error.is_holder_unavailable()
                    || matches!(error, DurabilityError::RootPassDeadlineExceeded))
                    && staged.get().is_none() =>
            {
                return UseDisposition::Exhausted;
            }
            Err(error) => {
                if staged.get().is_some() {
                    super::super::command_write::record_unresolved();
                }
                super::super::operator_event(&format!(
                    "source_boss_admission_deferred reason={error:?}"
                ));
                return UseDisposition::Rejected;
            }
        }
        #[cfg(test)]
        if let Ok(barrier) = SOURCE_BOSS_PAID.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }

        let Some(_permit) = self.optional_spell_lane_permit().await else {
            return UseDisposition::Rejected;
        };
        self.finish_source_boss_payment(map, admission.id, Ok(true))
            .await
    }

    fn stage_source_boss_charge(
        &self,
        actor: ExactActorRef,
        source: &SourceBossUse<'_>,
        roster: &SourceBossRoster,
        party: &[CurrentCharacterItemFence],
        admission: &SourceBossReservation,
        active: Weak<()>,
    ) -> Result<Result<(), UseDisposition>, DurabilityError> {
        self.quests()
            .stage_source_boss_charge(actor, source, roster, party, admission, active)
    }

    pub(in crate::gameplay_transport) fn source_boss_roster_current(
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
    pub(super) async fn retry_direct_source_boss(
        &self,
        actor: ExactActorRef,
        command: crate::gameplay_transport::connection::UseCommand,
        map: &BundleMap,
        key: u64,
        revision: u64,
    ) -> Option<UseDisposition> {
        self.quests()
            .retry_direct_source_boss(actor, command, map, key, revision)
            .await
    }

    async fn finish_source_boss_payment(
        &self,
        map: &BundleMap,
        id: [u8; 16],
        paid: Result<bool, DurabilityError>,
    ) -> UseDisposition {
        self.quests()
            .finish_source_boss_payment(map, id, paid)
            .await
    }

    pub(in crate::gameplay_transport) fn source_boss_use_unresolved(
        &self,
        session: GameSessionId,
    ) -> bool {
        self.quests().source_boss_use_unresolved(session)
    }

    fn clear_source_boss(&self, id: [u8; 16]) -> bool {
        self.quests().clear_source_boss(id)
    }

    pub(in crate::gameplay_transport) async fn reconcile_source_boss(
        &self,
        session: Option<GameSessionId>,
    ) -> bool {
        self.quests().reconcile_source_boss(session).await
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn boss_of_the_day(&self, callback: &Callback) -> Option<Callback> {
        self.quests().boss_of_the_day(callback)
    }

    pub(in crate::gameplay_transport) async fn settle_kill_charges(
        &self,
        session: GameSessionId,
    ) -> bool {
        self.quests().settle_kill_charges(session).await
    }

    pub(in crate::gameplay_transport) async fn settle_death_charges(
        &self,
        target: ExactActorRef,
    ) -> Result<(), DurabilityError> {
        self.quests().settle_death_charges(target).await
    }

    #[cfg(test)]
    async fn settle_kill_charge(&self, charge: &KillCharge) -> Result<(), DurabilityError> {
        self.quests().settle_kill_charge(charge).await
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn write_kill_charge(
        &self,
        charge: &KillCharge,
        fence: CurrentCharacterItemFence,
    ) -> Result<(), DurabilityError> {
        self.quests().write_kill_charge(charge, fence).await
    }

    pub(in crate::gameplay_transport) async fn settle_door_calls(&self, session: GameSessionId) {
        self.quests().settle_door_calls(session).await;
    }

    pub(in crate::gameplay_transport) async fn end_door_calls(
        &self,
        session: GameSessionId,
    ) -> bool {
        self.quests().end_door_calls(session).await
    }

    #[cfg(test)]
    async fn close_door_call(&self, call: &DoorCall) {
        self.quests().close_door_call(call).await;
    }

    #[cfg(test)]
    async fn answer_door(&self, call: &DoorCall, admitted: bool) -> Option<Option<&'static str>> {
        self.quests().answer_door(call, admitted).await
    }
}
