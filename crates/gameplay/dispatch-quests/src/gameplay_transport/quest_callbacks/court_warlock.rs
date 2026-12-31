//! Source boss lever USE uses shared encounter admission and Character cooldowns.

use crate::durability::DurabilityError;
use crate::durability::boss_encounter::{
    SourceBossAdmission, SourceBossLever, SourceBossReservation, SourceRoom,
};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::quest_state::QuestCause;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementPositionSnapshot};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::boot::BundleMap;
use crate::map::view::MapFacts;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::Registry;
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::boss_room::{
    ChargeSource, DoorCall, KillCharge,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::court_warlock::{
    PartyReservation, PendingSourceBoss, PublishingParty,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::{local, matches};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::{
    native, world_requirements_match,
};
use oteryn_gameplay_entities::ScopeRuntimeAssignmentBinding;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_gameplay_quests::quest::world_callbacks::boss_room::{BossCharge, interned};
use oteryn_gameplay_quests::quest::world_callbacks::{
    Callback, Encounter, EncounterPhase, court_warlock as source,
};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_object::WorldObjectTarget;
use std::sync::Weak;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

/// How many players without a turn one pass of the Channel settles.
pub const DEBTORS_PER_PASS: usize = 16;

pub type SourceBossMember = (
    ExactActorRef,
    MovementPositionSnapshot,
    GameSessionId,
    crate::foundation::CharacterLease,
);

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BossLevers<'a> {
    pub herald_position: (u16, u16, i8),
    pub herald_appearance: u16,
    pub drume: &'a str,
    pub faceless_bane: &'a str,
    pub nightmare_beast: &'a str,
    pub arbaziloth: &'a str,
    pub dread_maiden: &'a str,
    pub fear_feaster: &'a str,
    pub pale_worm: &'a str,
    pub unwelcome: &'a str,
    pub duke_krule: &'a str,
    pub earl_osam: &'a str,
    pub lord_azaram: &'a str,
    pub scarlett_etzel: &'a str,
}

// Malformed embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static LEVERS: std::sync::LazyLock<BossLevers<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/boss-levers.json"
    ))
    .expect("invalid embedded boss-levers")
});

#[test]
pub fn loads_boss_levers() {
    assert!(
        LEVERS.herald_position.2 < 0
            && LEVERS.herald_appearance > 0
            && LEVERS.drume != LEVERS.arbaziloth
    );
}

pub struct SourceBossRoster {
    pub expected: MovementPositionSnapshot,
    pub binding: ScopeRuntimeAssignmentBinding,
    pub activation: u64,
    pub members: Vec<SourceBossMember>,
    pub epoch: u64,
}

pub async fn retry_source_boss_reconcile<T>(
    root: &crate::durability::DurabilityRoot,
    mut attempt: impl AsyncFnMut() -> Result<T, DurabilityError>,
) -> Result<T, DurabilityError> {
    // Each attempt holds the spell lane permit only while it reads; the permit
    // forbids holder waits, so it is dropped before the retry queues on the FIFO.
    let budget =
        oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(root);
    loop {
        match attempt().await {
            Err(error)
                if error.is_holder_unavailable()
                    && budget
                        .retries_unavailable(
                            oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal::Unavailable,
                        )
                        .await => {}
            result => return result,
        }
    }
}

#[allow(clippy::result_unit_err)]
pub fn source_boss_members(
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

pub struct SourceBossUse<'a> {
    pub map: &'a BundleMap,
    pub callback: &'a Callback,
    pub key: u64,
    pub revision: u64,
    pub after: crate::map::view::EntryFacts,
    pub cause: QuestCause,
    pub lever: SourceBossLever,
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static PRE_SOURCE_BOSS_CHARGE:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
    pub static SOURCE_BOSS_COMMIT_ACK_LOST:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
    pub static SOURCE_BOSS_PAID:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Holds `session` in a publishing source-boss party, with a room no tile is in, until
    /// the returned guard drops.
    #[cfg(any(test, feature = "test-support"))]
    pub fn hold_source_boss_publication(
        &self,
        session: GameSessionId,
    ) -> Box<dyn std::any::Any + Send> {
        use oteryn_gameplay_quests::quest::world_callbacks::Position;
        let nowhere = Position {
            x: u16::MAX,
            y: u16::MAX,
            floor: 0,
        };
        let parties = &self.states.quest_callbacks.source_boss_parties;
        let key = u64::MAX;
        if let Ok(mut reservations) = parties.reservations.lock() {
            reservations.push(PartyReservation {
                key,
                sessions: vec![session],
                encounter: Encounter {
                    minimum_level: 0,
                    players: Vec::new(),
                    monsters: Vec::new(),
                    room_min: nowhere,
                    room_max: nowhere,
                    spectator_bounds: None,
                    return_after_ms: None,
                    group_lease: None,
                    return_position: None,
                    visit_timeout: None,
                    timing: None,
                    phase: None,
                    skirmish: None,
                    sequence: None,
                    busy: None,
                },
            });
        }
        Box::new(PublishingParty {
            parties: Arc::clone(parties),
            key,
        })
    }
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub fn source_boss_publishing(&self, session: GameSessionId) -> bool {
        self.states
            .quest_callbacks
            .source_boss_parties
            .contains(session)
            .unwrap_or(true)
    }

    pub async fn wait_source_boss_publication(&self, session: GameSessionId) -> bool {
        let parties = &self.states.quest_callbacks.source_boss_parties;
        let deadline = oteryn_gameplay_dispatch_core::gameplay_transport::operation_deadline(
            oteryn_gameplay_dispatch_core::gameplay_transport::COMMAND_HOLDER_WINDOW,
        );
        oteryn_gameplay_dispatch_core::gameplay_transport::within_operation(deadline, async {
            loop {
                // Subscribe before inspecting the reservation to observe a concurrent release.
                let finished = parties.finished.notified();
                match parties.contains(session) {
                    Some(true) => finished.await,
                    Some(false) => return true,
                    None => return false,
                }
            }
        })
        .await
        .unwrap_or(false)
    }

    pub async fn source_boss_fence(
        &self,
        session: GameSessionId,
    ) -> Result<
        crate::durability::character_progression::CurrentCharacterGameplayFence,
        UseDisposition,
    > {
        match oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(
            self.root,
        )
        .retry_preflight("source_boss_fence", || {
            self.current_quest_fence_durable(session)
        })
        .await
        {
            Ok(Some(fence)) => Ok(fence),
            Err(error)
                if error.is_holder_unavailable()
                    || matches!(error, DurabilityError::RootPassDeadlineExceeded) =>
            {
                Err(UseDisposition::Exhausted)
            }
            _ => Err(UseDisposition::Rejected),
        }
    }

    pub fn stage_source_boss_charge(
        &self,
        actor: ExactActorRef,
        source: &SourceBossUse<'_>,
        roster: &SourceBossRoster,
        party: &[CurrentCharacterItemFence],
        admission: &SourceBossReservation,
        active: Weak<()>,
    ) -> Result<Result<(), UseDisposition>, DurabilityError> {
        // The transaction can only make a non-blocking visit to the owner.
        // The party and lever reservations outlive the channel lane.
        let Some(_permit) = self.spell_lane.try_acquire_unparked() else {
            return Err(DurabilityError::RootNotReady);
        };
        let (Ok(mut runtime), Ok(mut states)) =
            (self.runtime.try_lock(), self.states.spell_states.try_lock())
        else {
            return Err(DurabilityError::RootNotReady);
        };
        let mut pending = self
            .states
            .quest_callbacks
            .source_boss
            .lock()
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        if pending.is_some() {
            return Err(DurabilityError::RootNotReady);
        }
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
            return Err(DurabilityError::RootNotReady);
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
            Ok(staged) => {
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
                *pending = Some(PendingSourceBoss {
                    admission: admission.clone(),
                    active,
                    wire_command: self
                        .states
                        .command_ingress
                        .pending(command)
                        .then_some(command),
                    staged,
                    _party: PublishingParty {
                        parties: parties.clone(),
                        key: source.key,
                    },
                    projection: Some(lever),
                    actor,
                    session: command.game_session_id(),
                    callback: source.callback.clone(),
                    key: source.key,
                    revision: source.revision,
                    after: source.after,
                    cause: source.cause,
                });
                Ok(Ok(()))
            }
            Err(disposition) => Ok(Err(disposition)),
        }
    }

    pub async fn retry_direct_source_boss(
        &self,
        actor: ExactActorRef,
        command: oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand,
        map: &BundleMap,
        key: u64,
        revision: u64,
    ) -> Option<UseDisposition> {
        let initiator = command.item_fence?;
        let pending_admission = || {
            self.states
                .quest_callbacks
                .source_boss
                .lock()
                .ok()?
                .as_ref()
                .filter(|p| {
                    p.active.strong_count() == 0
                        && p.wire_command.is_none()
                        && p.actor == actor
                        && p.session == command.game_session_id
                        && p.key == key
                        && p.revision == revision
                        && p.admission.party.contains(&initiator)
                })
                .map(|p| p.admission.clone())
        };
        pending_admission()?;
        let Some(_permit) = self.host.optional_spell_lane_permit().await else {
            return Some(UseDisposition::Rejected);
        };
        // Reconcile a retained payment before fresh map admission sees the held lever.
        let admission = pending_admission()?;
        let paid =
            oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(
                self.root,
            )
            .retry_durability("source_boss_admission_reconcile", || {
                self.source_boss_admission(&admission, SourceBossAdmission::Reconcile)
            })
            .await;
        Some(
            self.finish_source_boss_payment(map, admission.id, paid)
                .await,
        )
    }

    pub async fn finish_source_boss_payment(
        &self,
        map: &BundleMap,
        id: [u8; 16],
        paid: Result<bool, DurabilityError>,
    ) -> UseDisposition {
        match paid {
            Ok(true) => {
                #[cfg(any(test, feature = "test-support"))]
                if self
                    .states
                    .quest_callbacks
                    .interrupt_source_boss_before_projection
                    .swap(false, std::sync::atomic::Ordering::AcqRel)
                {
                    return UseDisposition::Rejected;
                }
                if self.publish_paid_source_boss(map, id).await {
                    UseDisposition::Committed
                } else {
                    UseDisposition::Rejected
                }
            }
            Ok(false) => {
                self.clear_source_boss(id);
                UseDisposition::Rejected
            }
            Err(error) => {
                // This error is from a receipt read, not the original payment.
                // Only Ok(false), proving absence, releases the staged owner.
                oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_unresolved(
                );
                oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                    "source_boss_admission_deferred reason={error:?}"
                ));
                UseDisposition::Rejected
            }
        }
    }

    pub fn source_boss_use_unresolved(&self, session: GameSessionId) -> bool {
        self.states
            .quest_callbacks
            .source_boss
            .lock()
            .map_or(true, |pending| {
                pending.as_ref().is_some_and(|p| p.session == session)
            })
    }

    pub fn clear_source_boss(&self, id: [u8; 16]) -> bool {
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

    pub async fn reconcile_source_boss(&self, session: Option<GameSessionId>) -> bool {
        // The Channel's own pass also ends the item uses that nobody repeats.
        // It also writes the cooldowns that players without a turn owe.
        let paid_up = if session.is_none() {
            self.settle_lost_uses().await;
            self.settle_kill_debtors().await
        } else {
            true
        };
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
                .map(|p| (p.admission.clone(), p.wire_command, p.active.clone()))
        };
        if admission().is_none() {
            return paid_up;
        }
        if session.is_some() {
            return retry_source_boss_reconcile(self.root, async || {
                let Some(_permit) = self.host.optional_spell_lane_permit().await else {
                    return Ok(false);
                };
                let Some((admission, wire_command, active)) = admission() else {
                    return Ok(true);
                };
                // The active dispatcher must see its pending original before reconciliation.
                if active.strong_count() != 0
                    || wire_command
                        .is_some_and(|command| self.states.command_ingress.pending(command))
                {
                    return Ok(false);
                }
                match self
                    .source_boss_admission(&admission, SourceBossAdmission::Reconcile)
                    .await
                {
                    Ok(true) => match self.bundle_map() {
                        Some(map) => Ok(self.publish_paid_source_boss(map, admission.id).await),
                        None => Ok(false),
                    },
                    Ok(false) => Ok(self.clear_source_boss(admission.id)),
                    Err(error) => Err(error),
                }
            })
            .await
            .unwrap_or(false);
        }
        let Some(_permit) = self.host.optional_spell_lane_permit().await else {
            return false;
        };
        let Some((admission, wire_command, active)) = admission() else {
            return paid_up;
        };
        // The active dispatcher must see its pending original before the owner sweep can settle it.
        if active.strong_count() != 0
            || wire_command.is_some_and(|command| self.states.command_ingress.pending(command))
        {
            return false;
        }
        let read_receipt =
            || self.source_boss_admission(&admission, SourceBossAdmission::Reconcile);
        let paid = read_receipt().await;
        let settled = match paid {
            Ok(true) => match self.bundle_map() {
                Some(map) => self.publish_paid_source_boss(map, admission.id).await,
                None => false,
            },
            Ok(false) => self.clear_source_boss(admission.id),
            Err(_) => false,
        };
        settled && paid_up
    }

    pub async fn publish_paid_source_boss(&self, map: &BundleMap, id: [u8; 16]) -> bool {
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

    pub async fn source_boss_admission(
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

pub fn source_boss_lever(callback: &Callback) -> Option<SourceBossLever> {
    match callback.key.as_str() {
        key if key == LEVERS.drume => Some(SourceBossLever::Drume),
        source::KEY => Some(SourceBossLever::CourtWarlock),
        oteryn_gameplay_quests::quest::world_callbacks::cradle::KEY => {
            Some(SourceBossLever::Cradle)
        }
        key if key == LEVERS.faceless_bane => Some(SourceBossLever::FacelessBane),
        key if key == LEVERS.nightmare_beast => Some(SourceBossLever::NightmareBeast),
        key if key == LEVERS.arbaziloth => Some(SourceBossLever::Arbaziloth),
        key if key == LEVERS.dread_maiden => Some(SourceBossLever::DreadMaiden),
        key if key == LEVERS.fear_feaster => Some(SourceBossLever::FearFeaster),
        key if key == LEVERS.pale_worm => Some(SourceBossLever::PaleWorm),
        key if key == LEVERS.unwelcome => Some(SourceBossLever::Unwelcome),
        key if key == LEVERS.duke_krule => Some(SourceBossLever::DukeKrule),
        key if key == LEVERS.earl_osam => Some(SourceBossLever::EarlOsam),
        key if key == LEVERS.lord_azaram => Some(SourceBossLever::LordAzaram),
        key if key == LEVERS.scarlett_etzel => Some(SourceBossLever::ScarlettEtzel),
        _ => room_lever(callback).or_else(|| {
            crate::gameplay_transport::quest_callbacks::entry_cooldowns::lever(callback)
        }),
    }
}

/// The lever of a fight that its content row describes.
pub fn room_lever(callback: &Callback) -> Option<SourceBossLever> {
    let encounter = callback.effects.encounter.as_ref()?;
    let Some(EncounterPhase::BossRoom(room)) = &encounter.phase else {
        return None;
    };
    if room.open {
        return None;
    }
    let fight = room.current()?;
    Some(SourceBossLever::Room(SourceRoom {
        boss: interned(&fight.boss_key),
        creature: interned(&fight.boss),
        cooldown_s: match room.charge {
            BossCharge::Entry => room.cooldown_s,
            // The death writes it; the entry only checks an open one.
            BossCharge::Kill | BossCharge::Room => 0,
        },
        replaces: false,
        at_kill: false,
        max_party: u8::try_from(encounter.players.len()).ok()?,
        gate: room
            .gate
            .as_ref()
            .map(|gate| (interned(&gate.quest), interned(&gate.track), gate.minimum)),
    }))
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Today's boss of a lever with a weekday rotation (Crystal turns it at server save).
    pub fn boss_of_the_day(&self, callback: &Callback) -> Option<Callback> {
        let now = self.states.npc_conversations.schedule_now()?;
        callback
            .for_weekday(oteryn_gameplay_entities::rashid_schedule::server_save_weekday_index(now))
    }

    /// Write the cooldowns this player owes for bosses that died. `false` keeps the
    /// player's release waiting, because the database was too busy for one of them. A charge
    /// stays owed until its answer is known; the receipt of the death writes it once.
    pub async fn settle_kill_charges(&self, session: GameSessionId) -> bool {
        let charges = {
            let states = self.states.spell_states.lock().await;
            states.encounter_phases.kill_charges_of(session)
        };
        let mut settled = true;
        for charge in charges {
            settled &= self.settle_kill_charge(&charge).await.is_ok();
        }
        settled
    }

    /// Write the open cooldowns of one death before its rewards are paid or shown: a player who
    /// has the reward has the cooldown too. A session that no longer owns its character owes
    /// nothing any more, so no debtor holds the rewards for ever.
    pub async fn settle_death_charges(&self, target: ExactActorRef) -> Result<(), DurabilityError> {
        let charges = {
            let states = self.states.spell_states.lock().await;
            states
                .encounter_phases
                .kill_charges_of_death(target.actor_local_generation())
        };
        let mut settled = Ok(());
        for charge in charges {
            settled = settled.and(self.settle_kill_charge(&charge).await);
        }
        settled
    }

    /// Write one cooldown that is owed. An error leaves it owed. The fence and the write have
    /// their own turns: the scheduled turn of a caller ends after a fixed time, so on a slow
    /// store the write after the fence would be refused in every pass again.
    pub async fn settle_kill_charge(&self, charge: &KillCharge) -> Result<(), DurabilityError> {
        // Without a fence the session no longer owns its character; nothing can be charged.
        if let Some(fence) = self.debt_fence(charge.session).await? {
            return self.write_kill_charge(charge, fence).await;
        }
        self.close_kill_charge(charge).await;
        Ok(())
    }

    pub async fn close_kill_charge(&self, charge: &KillCharge) {
        let states = self.states.spell_states.lock().await;
        states.encounter_phases.settle_kill_charge(charge);
    }

    /// Write the cooldown with this fence. An error leaves it owed, also when the player
    /// reconnected after the fence was read: the next try reads the new one.
    pub async fn write_kill_charge(
        &self,
        charge: &KillCharge,
        fence: CurrentCharacterItemFence,
    ) -> Result<(), DurabilityError> {
        // The number of a boss and the number of a command may be equal.
        let (kind, number) = match charge.source {
            ChargeSource::Kill(boss) => ("boss-room-kill", boss),
            ChargeSource::Script(command) => ("quest-script-cooldown", command.get()),
        };
        let admission = SourceBossReservation {
            id: oteryn_gameplay_dispatch_core::gameplay_transport::npc_trade_command::derived(
                format!("{kind}:{}", charge.boss).as_bytes(),
                charge.session,
                number,
            ),
            lever: SourceBossLever::Room(SourceRoom {
                boss: charge.boss,
                creature: charge.creature,
                cooldown_s: charge.cooldown_s,
                replaces: charge.replaces,
                at_kill: true,
                max_party: 1,
                gate: None,
            }),
            party: vec![fence],
        };
        let budget =
            oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(
                self.root,
            );
        let mut written = budget
            .retry_durability("boss_kill_cooldown", || {
                self.root.with_own_background_operation(
                    self.source_boss_admission(&admission, SourceBossAdmission::Commit),
                )
            })
            .await;
        if matches!(written, Ok(false)) {
            // A written receipt of this death, a running cooldown, or a refused fence. The
            // look at the receipt tells the last one apart with an error.
            written = budget
                .retry_durability("boss_kill_receipt", || {
                    self.root.with_own_background_operation(
                        self.source_boss_admission(&admission, SourceBossAdmission::Reconcile),
                    )
                })
                .await;
        }
        match written {
            Ok(_) => {}
            Err(DurabilityError::InvalidStoredState) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                    "source_boss_admission_deferred reason=kill_cooldown_invalid",
                );
            }
            Err(error) => return Err(error),
        }
        self.close_kill_charge(charge).await;
        Ok(())
    }

    /// Write what players without a turn owe: one whose connection is lost still pays for a
    /// boss that dies during his grace. `false` while a charge is left.
    pub async fn settle_kill_debtors(&self) -> bool {
        let debtors = {
            let states = self.states.spell_states.lock().await;
            states.encounter_phases.kill_debtors(DEBTORS_PER_PASS)
        };
        for session in debtors {
            if !self.settle_kill_charges(session).await {
                return false;
            }
        }
        let states = self.states.spell_states.lock().await;
        states.encounter_phases.kill_debtors(1).is_empty()
    }

    /// The fence that writes a debt of this session. `None`: it no longer owns its character,
    /// so nothing can be written for it any more.
    pub async fn debt_fence(
        &self,
        session: GameSessionId,
    ) -> Result<Option<CurrentCharacterItemFence>, DurabilityError> {
        let owner = self.debt_owner(session).await?;
        Ok(owner.map(|fence| fence.item_fence()))
    }

    /// [`Self::debt_fence`] with the revision of the character.
    pub async fn debt_owner(
        &self,
        session: GameSessionId,
    ) -> Result<Option<CurrentCharacterGameplayFence>, DurabilityError> {
        let read =
            oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(
                self.root,
            )
            .retry_preflight("boss_debt_fence", || {
                self.root
                    .with_own_background_operation(self.current_quest_fence_durable(session))
            })
            .await;
        match read {
            Ok(fence) => Ok(fence),
            Err(DurabilityError::CommitRejected | DurabilityError::InvalidStoredState) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Answer the steps of this player on the doors of open boss rooms: a player without a
    /// running cooldown pays the entry and goes in, everyone else goes back.
    pub async fn settle_door_calls(&self, session: GameSessionId) {
        self.settle_doors(session, false).await;
    }

    /// End the calls of a session that ends or loses its control: nobody goes in any more, and
    /// an entry that may be paid gives its cooldown back. `false` keeps the end waiting.
    pub async fn end_door_calls(&self, session: GameSessionId) -> bool {
        self.settle_doors(session, true).await
    }

    pub async fn settle_doors(&self, session: GameSessionId, ending: bool) -> bool {
        // A Channel that stops lets nobody in any more.
        let ending = ending || self.states.input_gate.stands_still();
        loop {
            let leased = {
                let states = self.states.spell_states.lock().await;
                states.encounter_phases.lease_door_call(session)
            };
            let Some((call, payer)) = leased else {
                return true;
            };
            // One settlement at a time decides about a payment. A failed one stays open.
            let Some(_payer) = payer else {
                return false;
            };
            if !self.settle_door(&call, ending).await {
                return false;
            }
            self.close_door_call(&call).await;
        }
    }

    /// Answer one call; `false` leaves it open for the next turn.
    pub async fn settle_door(&self, call: &DoorCall, ending: bool) -> bool {
        let session = call.session;
        let fence = match self.debt_fence(session).await {
            Ok(Some(fence)) => fence,
            Ok(None) => return true,
            Err(_) => return false,
        };
        let admission = SourceBossReservation {
            id: oteryn_gameplay_dispatch_core::gameplay_transport::npc_trade_command::derived(
                format!("boss-room-door:{}", call.boss).as_bytes(),
                session,
                call.at_us,
            ),
            lever: SourceBossLever::Room(SourceRoom {
                boss: call.boss,
                creature: call.creature,
                cooldown_s: call.cooldown_s,
                replaces: false,
                at_kill: false,
                max_party: 1,
                gate: None,
            }),
            party: vec![fence],
        };
        // Nobody pays for a door that he left before his turn came.
        let waits = !ending && {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            Registry::waits_at_door(&states, &runtime, call, self.owner_now().get())
                && states.encounter_phases.try_door_call(call)
        };
        if !waits {
            // An earlier try may have paid, with its answer lost.
            return !call.tried || self.refund_door(call, &admission).await;
        }
        let budget =
            oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(
                self.root,
            );
        let mut admitted = budget
            .retry_durability("boss_door_entry", || {
                self.root.with_own_background_operation(
                    self.source_boss_admission(&admission, SourceBossAdmission::Commit),
                )
            })
            .await;
        if matches!(admitted, Ok(false)) {
            // A repeated call may have paid already, with its answer lost.
            admitted = budget
                .retry_durability("boss_door_receipt", || {
                    self.root.with_own_background_operation(
                        self.source_boss_admission(&admission, SourceBossAdmission::Reconcile),
                    )
                })
                .await;
        }
        let words = match admitted {
            Ok(true) => match self.answer_door(call, true).await {
                Some(welcome) => welcome.map(str::to_owned),
                // The player or the fight was gone when the payment came back.
                None => return self.refund_door(call, &admission).await,
            },
            Ok(false) => {
                let left = self
                    .root
                    .with_own_background_operation(self.root.read_boss_cooldown_left(
                        self.character,
                        self.holder,
                        fence,
                        call.boss,
                    ))
                    .await;
                let Ok(left) = left else {
                    return false;
                };
                self.answer_door(call, false).await;
                // Without a cooldown another rule refused; the next step asks again.
                left.filter(|left| *left > 0)
                    .map(|left| call.waiting.replace("{time}", &time_in_words(left)))
            }
            Err(DurabilityError::InvalidStoredState) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                    "source_boss_admission_deferred reason=door_cooldown_invalid",
                );
                None
            }
            Err(_) => return false,
        };
        if let Some(words) = words {
            self.states.chat.push_quest_feedback(session, &words);
        }
        true
    }

    /// Give the cooldown of this entry back; `false` asks for another try.
    pub async fn refund_door(&self, call: &DoorCall, admission: &SourceBossReservation) -> bool {
        {
            let states = self.states.spell_states.lock().await;
            states.encounter_phases.refund_door_call(call);
        }
        let refunded =
            oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(
                self.root,
            )
            .retry_durability("boss_door_refund", || {
                self.root
                    .with_own_background_operation(self.root.refund_source_boss_admission(
                        self.character,
                        self.holder,
                        admission.clone(),
                    ))
            })
            .await;
        match refunded {
            Ok(()) => true,
            // The session no longer owns its character, so nobody can be paid back here.
            Err(DurabilityError::CommitRejected | DurabilityError::InvalidStoredState) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                    "source_boss_admission_deferred reason=door_refund_refused",
                );
                true
            }
            Err(_) => false,
        }
    }

    pub async fn close_door_call(&self, call: &DoorCall) {
        let states = self.states.spell_states.lock().await;
        states.encounter_phases.close_door_call(call);
    }

    /// Bring the player in or back. A player who went in owes nothing more, so the same turn
    /// closes the call: a later look at it must not give the cooldown back. A payment that comes
    /// back after the planned stop began lets nobody in any more.
    pub async fn answer_door(
        &self,
        call: &DoorCall,
        admitted: bool,
    ) -> Option<Option<&'static str>> {
        let mut runtime = self.runtime.lock().await;
        let states = self.states.spell_states.lock().await;
        if admitted && self.states.input_gate.stands_still() {
            return None;
        }
        let answer = Registry::answer_door(&states, &mut runtime, call, admitted);
        if answer.is_some() {
            states.encounter_phases.close_door_call(call);
        }
        answer
    }
}

/// Crystal data/libs/functions/game.lua Game.getTimeInWords. Its search for the last comma
/// never finds one before a number, so the parts stay separated by commas.
pub fn time_in_words(seconds: u64) -> String {
    let parts = [
        (seconds / 86_400, "day"),
        (seconds / 3_600 % 24, "hour"),
        (seconds / 60 % 60, "minute"),
        (seconds % 60, "second"),
    ];
    let words: Vec<_> = parts
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, unit)| format!("{count} {unit}{}", if count > 1 { "s" } else { "" }))
        .collect();
    if words.is_empty() {
        "0 second".to_owned()
    } else {
        words.join(", ")
    }
}

#[cfg(test)]
#[test]
fn the_time_left_reads_like_the_donor() {
    assert_eq!(time_in_words(0), "0 second");
    assert_eq!(time_in_words(61), "1 minute, 1 second");
    assert_eq!(
        time_in_words(2 * 86_400 + 3_600 + 7),
        "2 days, 1 hour, 7 seconds"
    );
}

#[cfg(test)]
#[tokio::test(start_paused = true)]
async fn fresh_source_boss_reconcile_queues_on_holder_refusal()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::durability::CheckoutOutcome;
    use crate::durability::DurabilityRoot;
    use crate::durability::spell_owner_commit::SpellLane;
    use crate::foundation::ChannelId;
    use crate::foundation::WorldId;
    use oteryn_gameplay_dispatch_core::gameplay_transport::connection::join_stage;
    use std::cell::Cell;
    use std::future::Future;
    use std::future::poll_fn;
    use std::task::Poll;
    use std::time::Duration;
    use tokio::time::Instant;

    let root = DurabilityRoot::connect_test_runtime("postgres://oteryn@127.0.0.1:1/unused")?;
    let identity = |seed| {
        [
            seed, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, seed,
        ]
    };
    let lane = SpellLane::new(
        WorldId::decode(&identity(1)).map_err(|error| format!("{error:?}"))?,
        ChannelId::decode(&identity(2)).map_err(|error| format!("{error:?}"))?,
    );
    let peer = lane.try_acquire_unparked().ok_or("test lane is not idle")?;
    let read_attempts = Cell::new(0);
    let mut reconcile = std::pin::pin!(join_stage(
        Some(Instant::now() + Duration::from_secs(3)),
        retry_source_boss_reconcile(&root, async || {
            let Some(_permit) = lane.acquire().await.ok() else {
                return Ok(false);
            };
            assert!(crate::durability::holder_wait_forbidden());
            read_attempts.set(read_attempts.get() + 1);
            if read_attempts.get() == 1 {
                assert!(matches!(
                    root.checkout_semantic_pass().checkout_outcome(),
                    CheckoutOutcome::Busy(_)
                ));
                Err(DurabilityError::RootNotReady)
            } else {
                Ok(true)
            }
        }),
    ));
    let blocked_by_peer = poll_fn(|context| Poll::Ready(reconcile.as_mut().poll(context))).await;
    assert!(
        blocked_by_peer.is_pending(),
        "reconcile must queue behind the peer on the spell lane"
    );
    assert_eq!(read_attempts.get(), 0);
    drop(peer);
    let first = poll_fn(|context| Poll::Ready(reconcile.as_mut().poll(context))).await;
    assert_eq!(
        read_attempts.get(),
        1,
        "the permit was acquired and the read ran"
    );
    assert!(
        matches!(first, Poll::Pending),
        "busy receipt read refused instead of retrying: {first:?}"
    );
    assert!(
        root.has_holder_waiter(),
        "the receipt read must join the holder FIFO"
    );
    assert!(
        lane.try_acquire_unparked().is_some(),
        "holder wait must not reserve the spell lane"
    );
    assert!(matches!(reconcile.await, Some(Ok(true))));
    assert_eq!(read_attempts.get(), 2);
    Ok(())
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Crystal actions_herald_lever.lua:29-30 registers the physical lever.
    /// This room uses the published W02 Instance owner and its retained handoff.
    #[allow(clippy::result_unit_err)]
    pub async fn use_herald_source_lever(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        target: &WorldObjectTarget,
    ) -> Result<Option<UseOutcome>, ()> {
        use oteryn_gameplay_dispatch_core::gameplay_transport::world_map::MapViewSource;
        use oteryn_gameplay_dispatch_core::gameplay_transport::world_map::resolve_map_target;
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
            self.host.activity_connection(command.game_session_id)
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

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn execute_source_boss_lever(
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
            // Room death credit freezes each member's quest revision. A partial
            // receipt can invalidate it between fights. Reload before charging.
            if matches!(encounter.phase, Some(EncounterPhase::RoomDeaths { .. }))
                && !self.prepare_encounter_quest_copy(fence).await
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
            id: oteryn_gameplay_dispatch_core::gameplay_transport::npc_trade_command::derived(
                &identity,
                command.game_session_id(),
                command.command_id().get(),
            ),
            lever,
            party: party.clone(),
        };
        #[cfg(any(test, feature = "test-support"))]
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
                        #[cfg(any(test, feature = "test-support"))]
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
        let retry =
            oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(
                self.root,
            );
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
            oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_root(
                &session, self.root,
            )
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
                    oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_unresolved();
                }
                oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                    "source_boss_admission_deferred reason={error:?}"
                ));
                return UseDisposition::Rejected;
            }
        }
        #[cfg(any(test, feature = "test-support"))]
        if let Ok(barrier) = SOURCE_BOSS_PAID.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }

        let Some(_permit) = self.host.optional_spell_lane_permit().await else {
            return UseDisposition::Rejected;
        };
        self.finish_source_boss_payment(map, admission.id, Ok(true))
            .await
    }

    pub fn source_boss_roster_current(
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
            && crate::gameplay_transport::quest_callbacks::clear_area::area_is_clear(
                runtime,
                source.callback,
            )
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
                    self.host
                        .activity_connection(fence.game_session_id)
                        .is_none_or(|current| {
                            current.runtime_actor == Some(actor)
                                && current.item_fence == Some(*fence)
                        })
                })
    }
}
