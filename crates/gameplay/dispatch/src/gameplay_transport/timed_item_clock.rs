//! Server owner clock; independent of client packets and selected capabilities.
use super::timed_item::*;
use crate::durability::character_equipment::{EquipmentError, EquipmentSnapshot};
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::item_timed_runtime::{TimedOperation, TimedRequest};
use crate::durability::item_timed_state::TimedWriteError;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::{CheckoutOutcome, DurabilityError};
use crate::foundation::{ExactActorRef, GameSessionId};
use sha2::{Digest, Sha256};
use std::collections::HashSet;

#[derive(Debug)]
pub(super) enum ClockCheckpointError {
    Equipment(EquipmentError),
    WornImbuementRead(DurabilityError),
    Timed(TimedWriteError),
    Proficiency(CharacterProgressionError),
}

impl From<EquipmentError> for ClockCheckpointError {
    fn from(error: EquipmentError) -> Self {
        Self::Equipment(error)
    }
}

impl From<DurabilityError> for ClockCheckpointError {
    fn from(error: DurabilityError) -> Self {
        Self::Equipment(EquipmentError::Durability(error))
    }
}

impl From<TimedWriteError> for ClockCheckpointError {
    fn from(error: TimedWriteError) -> Self {
        Self::Timed(error)
    }
}

impl ClockCheckpointError {
    pub(super) fn rejected(stage: &'static str) -> Self {
        EquipmentError::Rejected(stage).into()
    }

    fn durability(&self) -> Option<&DurabilityError> {
        match self {
            Self::Equipment(EquipmentError::Durability(error))
            | Self::WornImbuementRead(error)
            | Self::Timed(TimedWriteError::Unavailable(error))
            | Self::Proficiency(CharacterProgressionError::Unavailable(error)) => Some(error),
            Self::Equipment(_) | Self::Timed(_) | Self::Proficiency(_) => None,
        }
    }

    #[cfg(test)]
    pub(super) fn terminal_holder_busy(&self) -> bool {
        self.durability()
            .is_some_and(DurabilityError::is_holder_unavailable)
    }

    pub(super) fn commit_unknown(&self) -> bool {
        matches!(
            self.durability(),
            Some(DurabilityError::CommitOutcomeUnknown)
        )
    }

    pub(super) fn report(self) {
        match self {
            Self::Equipment(EquipmentError::Database(error)) => {
                super::report_checkout_failure(&error.into());
            }
            Self::Equipment(EquipmentError::Durability(error)) | Self::WornImbuementRead(error) => {
                super::report_checkout_failure(&error);
            }
            Self::Equipment(EquipmentError::Rejected(stage)) => {
                super::operator_event(&format!("event=equipment_clock_refused stage={stage}"))
            }
            Self::Timed(error) => {
                super::operator_event(&format!("event=equipment_clock_refused error={error}"))
            }
            Self::Proficiency(error) => {
                super::operator_event(&format!("event=equipment_clock_refused error={error}"))
            }
        }
    }

    pub(super) fn classify<T>(result: Result<T, Self>) -> CheckoutOutcome<T, Self> {
        match result {
            Ok(value) => CheckoutOutcome::Acquired(value),
            Err(error) => {
                if let Some(busy) = error
                    .durability()
                    .and_then(crate::durability::classify_checkout_error)
                {
                    CheckoutOutcome::Busy(busy)
                } else {
                    CheckoutOutcome::Failed(error)
                }
            }
        }
    }
}

#[test]
fn holder_fifo_equipment_checkpoint_distinguishes_busy_and_failure() {
    let classify = |error| ClockCheckpointError::classify::<()>(Err(error));
    assert!(matches!(
        classify(DurabilityError::RootNotReady.into()),
        CheckoutOutcome::Busy(_)
    ));
    assert!(matches!(
        classify(ClockCheckpointError::rejected("session fence")),
        CheckoutOutcome::Failed(ClockCheckpointError::Equipment(EquipmentError::Rejected(
            "session fence"
        )))
    ));
    assert!(matches!(
        classify(DurabilityError::RootTaskFailed.into()),
        CheckoutOutcome::Failed(error) if !error.commit_unknown()
    ));
    assert!(matches!(
        classify(DurabilityError::CommitOutcomeUnknown.into()),
        CheckoutOutcome::Failed(error) if error.commit_unknown()
    ));
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static RETIRED_EQUIPMENT_READ: (
        std::sync::Arc<tokio::sync::Notify>,
        std::sync::Arc<tokio::sync::Notify>,
    );
    pub(super) static FAIL_CLOCK_EFFECTS_REFRESH: ();
}

impl super::ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn stop_timed_actor(
        &self,
        actor: crate::foundation::ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        let has_timed_items = self
            .states
            .timed_items
            .sessions
            .lock()
            .await
            .get(&session)
            .is_some_and(|clock| !clock.items.is_empty() || clock.refresh_equipment);
        let has_imbuement_clock = self
            .states
            .timed_items
            .imbuement_clocks()
            .contains_key(&session);
        if !has_timed_items && !has_imbuement_clock {
            return true;
        }
        let Some(_permit) = self.optional_spell_lane_permit().await else {
            return false;
        };
        let settled = self.checkpoint_timed_equipment(actor, session, true).await;
        if settled {
            self.states.timed_items.imbuement_clocks().remove(&session);
        }
        settled
    }

    /// Both activity lanes are already held. Settle elapsed time and resolve any
    /// pending receipts under the source session fence before that fence is retired.
    pub(super) async fn settle_activity_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        let tracked_items = self
            .states
            .timed_items
            .sessions
            .lock()
            .await
            .get(&session)
            .is_some_and(|clock| !clock.items.is_empty() || clock.refresh_equipment);
        let tracked_imbuements = self
            .states
            .timed_items
            .imbuement_clocks()
            .contains_key(&session);
        if tracked_items || tracked_imbuements {
            self.checkpoint_timed_equipment(actor, session, true).await
        } else {
            true
        }
    }

    pub(super) async fn transfer_activity_equipment_clocks(
        &self,
        destination: &Self,
        old: GameSessionId,
        new: GameSessionId,
    ) {
        let mut source_items = self.states.timed_items.sessions.lock().await;
        let mut destination_items = destination.states.timed_items.sessions.lock().await;
        if let Some(clock) = source_items.remove(&old) {
            destination_items.insert(new, clock);
        }
        drop(destination_items);
        drop(source_items);
        let clock = self.states.timed_items.imbuement_clocks().remove(&old);
        if let Some(mut clock) = clock {
            let destination = &destination.states.timed_items;
            let mut clocks = destination.imbuement_clocks();
            clock.revision = destination.next_imbuement_revision();
            clocks.insert(new, clock);
        }
    }

    pub(super) async fn tick_timed_items(&self) {
        let now = u64::try_from(self.clock_origin.elapsed().as_millis()).unwrap_or(u64::MAX);
        use std::sync::atomic::Ordering;
        let next = &self.states.timed_items.next_tick_ms;
        if now < next.load(Ordering::Relaxed) {
            return;
        }
        next.store(now.saturating_add(1_000), Ordering::Relaxed);

        // Prune against a census taken under the same lane that moves a House clock.
        let Some(census_permit) = self.optional_spell_lane_permit().await else {
            return;
        };
        let mut sessions = {
            let runtime = self.runtime.lock().await;
            let Ok(census) = runtime.positioned_melee_census() else {
                return;
            };
            let spells = self.states.spell_states.lock().await;
            let residents = spells.actors.iter().filter_map(|(actor, session, _)| {
                runtime.house_actor_state(*actor, *session).ok()?;
                Some((*actor, *session, true))
            });
            census
                .into_iter()
                .filter_map(|(actor, _, session)| session.map(|session| (actor, session, false)))
                .chain(residents)
                .collect::<Vec<_>>()
        };
        let present: HashSet<GameSessionId> =
            sessions.iter().map(|(_, session, _)| *session).collect();
        self.states
            .timed_items
            .sessions
            .lock()
            .await
            .retain(|session, _| present.contains(session));
        self.states
            .timed_items
            .imbuement_clocks()
            .retain(|session, _| present.contains(session));
        let converters: Vec<GameSessionId> = {
            let mut active = self.states.timed_items.magic_converters.lock().await;
            active.retain(|session, _| present.contains(session));
            active.keys().copied().collect()
        };
        drop(census_permit);
        // Stable order, one cursor across equipment, quests and converters as
        // well as the two scope projections. A refused unit cannot restart a prefix.
        sessions.sort_by_key(|(_, session, _)| *session.as_bytes());
        let mut converters = converters;
        converters.sort_by_key(|session| *session.as_bytes());
        let count = 2 + sessions.len() * 2 + converters.len();
        let start = self.background_start("item-clock", count);
        for index in (start..count).chain(0..start) {
            self.background_unit("item-clock", index + 1, async {
                match index {
                    0 => self.drain_corpse_deadlines().await,
                    1 => self.refresh_terrain_tools().await,
                    index if index < 2 + sessions.len() * 2 => {
                        let (actor, session, house) = sessions[(index - 2) / 2];
                        if house && !(index - 2).is_multiple_of(2) {
                            return;
                        }
                        let equipment = (index - 2).is_multiple_of(2);
                        if equipment && !self.root.await_scheduled_holder_turn().await {
                            return;
                        }
                        let Some(permit) = self.optional_spell_lane_permit().await else {
                            return;
                        };
                        if equipment {
                            self.root
                                .with_periodic_lock_budget(async {
                                    let _ = Box::pin(
                                        self.refresh_combat_loyalty(&permit, actor, session, None),
                                    )
                                    .await;
                                    self.checkpoint_timed_equipment(actor, session, false).await
                                })
                                .await;
                        } else {
                            self.root
                                .with_periodic_lock_budget(self.drain_quest_timers(actor, session))
                                .await;
                        }
                    }
                    index => {
                        let session = converters[index - 2 - sessions.len() * 2];
                        if !self.tick_magic_converter(session).await {
                            self.states
                                .timed_items
                                .magic_converters
                                .lock()
                                .await
                                .remove(&session);
                        }
                    }
                }
            })
            .await;
        }
    }

    /// Caller holds the spell lane. Pending ambiguous requests retain their identity and
    /// original elapsed time until replay confirms the write; a later pass never debits twice.
    pub(super) async fn checkpoint_timed_equipment(
        &self,
        actor: crate::foundation::ExactActorRef,
        session: GameSessionId,
        force: bool,
    ) -> bool {
        match ClockCheckpointError::classify(
            self.checkpoint_equipment_clock(actor, session, force).await,
        ) {
            CheckoutOutcome::Acquired(()) => true,
            CheckoutOutcome::Busy(busy) => {
                super::flag_busy(busy);
                false
            }
            CheckoutOutcome::Failed(error) => {
                error.report();
                false
            }
        }
    }

    pub(super) async fn checkpoint_equipment_clock(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
    ) -> Result<(), ClockCheckpointError> {
        self.root
            .with_background_operation(self.checkpoint_timed_equipment_inner(actor, session, force))
            .await
    }

    async fn checkpoint_timed_equipment_inner(
        &self,
        actor: crate::foundation::ExactActorRef,
        session: GameSessionId,
        force: bool,
    ) -> Result<(), ClockCheckpointError> {
        let fence = self
            .current_quest_fence_durable(session)
            .await?
            .ok_or_else(|| ClockCheckpointError::rejected("session fence"))?;
        let (native, house) = {
            let runtime = self.runtime.lock().await;
            let house = runtime.house_actor_state(actor, session).is_ok();
            if (!house
                && (runtime.owner_fence().is_err()
                    || runtime.player_control_facts(actor, session).is_err()))
                || super::item_ref_admission::pinned_index(&runtime, self.active_generation)
                    .is_none()
            {
                return Err(ClockCheckpointError::rejected("owner or content fence"));
            }
            let Some(native) = self
                .active_generation
                .and_then(|active| active.native_gameplay())
            else {
                return Err(ClockCheckpointError::rejected("native content"));
            };
            (native, house)
        };
        let house_origin = house.then(|| *self.channel_id.as_bytes());
        // A retained actor keeps its item clock during reconnect grace. The item reader
        // proves the current active/reconnectable fence independently of a client view.
        let item_fence = fence.item_fence();
        // Pending imbuement receipts are retried even when the separate equipment
        // snapshot is unavailable. Live effects consult the clock directly.
        let imbuements = self
            .checkpoint_imbuement_equipment_with_snapshot(actor, session, fence)
            .await;
        let equipment = self
            .read_clock_equipment(actor, item_fence, native.source_digest(), house)
            .await;
        if let Err((error, snapshot)) = imbuements {
            // An unavailable worn read leaves the installed effects in place.
            if let (Ok(equipment), Some(imbuements)) = (equipment, snapshot)
                && let Ok(projection) =
                    self.project_equipment_effects(session, equipment, native, imbuements)
            {
                let (runtime, states) = self.runtime_with_spell_states().await;
                if Self::imbuement_fence_scope(&states, &runtime, actor, item_fence) != Some(house)
                {
                    return Err(error);
                }
                drop(states);
                if house {
                    let _ = self
                        .install_house_admission_suppressions(
                            &runtime,
                            actor,
                            session,
                            item_fence,
                            Some(projection),
                        )
                        .await;
                } else {
                    let _ = self
                        .install_admission_suppressions(&runtime, actor, session, Some(projection))
                        .await;
                }
            }
            return Err(error);
        }
        let equipment = equipment?;
        let now = u64::try_from(self.clock_origin.elapsed().as_millis()).unwrap_or(u64::MAX);
        let Some(mut active_mana_shield) =
            super::equipment_move::equipment_effects_owner::equipped_mana_shield(
                &equipment, native,
            )
        else {
            return Err(ClockCheckpointError::rejected("equipped mana shield"));
        };
        let mut clocks = self.states.timed_items.sessions.lock().await;
        let clock = clocks.entry(session).or_default();
        let held: HashSet<_> = equipment
            .items
            .iter()
            .map(|item| item.item_instance_id)
            .collect();
        // An ambiguous expiry may already have burned an equipped item. Reconcile
        // its original receipt before pruning custody; absence from equipment alone
        // cannot prove whether the value-moving transaction committed.
        let refresh_move = clock.equipment_move_refresh_pending;
        let mut retired_equipment =
            clock.refresh_equipment || (house && clock.items.keys().any(|id| !held.contains(id)));
        for (id, lane) in &clock.items {
            if !held.contains(id)
                && let Some((request, _)) = &lane.pending
            {
                if !self.states.player_trades.physical(session, None) {
                    return Err(ClockCheckpointError::rejected("trade custody"));
                }
                match self
                    .root
                    .commit_timed_action_in_scope(
                        self.character,
                        self.holder,
                        fence,
                        request.clone(),
                        house_origin,
                    )
                    .await
                {
                    Ok(_) => {}
                    // An independent custody writer (notably the death-item writer) can
                    // remove equipment after an Advance was issued but before its retry.
                    // NotHeld proves that the old item can no longer consume elapsed time;
                    // retire the in-memory lane so it cannot block another move or logout.
                    Err(TimedWriteError::NotHeld) => {}
                    Err(error) => return Err(error.into()),
                }
                retired_equipment = true;
            }
        }
        clock.refresh_equipment = retired_equipment;
        if !house {
            clock.items.retain(|id, _| held.contains(id));
        }
        let mut proficiency_equipment = equipment.clone();
        let mut retired_items = HashSet::new();
        for item in equipment.items {
            let Some((definition, target)) = facts(native, &item.definition) else {
                continue;
            };
            if definition.full.remaining_ms().is_none() {
                continue;
            }
            let lane = clock
                .items
                .entry(item.item_instance_id)
                .or_insert(ItemClock {
                    at_ms: now,
                    pending: None,
                });
            if lane.pending.is_none() {
                let elapsed = now.saturating_sub(lane.at_ms);
                if elapsed == 0 {
                    continue;
                }
                let row = self
                    .root
                    .read_timed_row_in_scope(
                        self.character,
                        self.holder,
                        fence,
                        item.item_instance_id,
                        house_origin,
                    )
                    .await?;
                if row.is_some_and(|row| row.values.is_none()) {
                    continue;
                }
                let remaining = row
                    .and_then(|row| row.values)
                    .unwrap_or(definition.full)
                    .remaining_ms()
                    .unwrap_or(0);
                if !force && elapsed < 60_000 && elapsed < remaining {
                    continue;
                }

                clock.serial = match clock.serial.checked_add(1) {
                    Some(n) => n,
                    None => return Err(ClockCheckpointError::rejected("clock serial exhausted")),
                };
                // The owner incarnation, session and item are independent of client command ids.
                let mut hash = Sha256::new();
                hash.update(b"oteryn:timed-owner-clock:v1");
                hash.update(session.as_bytes());
                hash.update(item.item_instance_id);
                hash.update(self.holder.fact().registration_revision().to_be_bytes());
                hash.update(fence.connection_generation.get().to_be_bytes());
                hash.update(row.map_or(0, |row| row.revision).to_be_bytes());
                hash.update(clock.serial.to_be_bytes());
                let binding: [u8; 32] = hash.finalize().into();
                let mut id = [0; 16];
                id.copy_from_slice(&binding[..16]);
                id[6] = (id[6] & 15) | 0x70;
                id[8] = (id[8] & 63) | 0x80;
                let mut event = id;
                event[15] ^= 1;
                lane.pending = Some((
                    TimedRequest {
                        transaction_id: id,
                        content_digest: native.source_digest(),
                        event_id: event,
                        binding,
                        item: item.item_instance_id,
                        expected_revision: row.map_or(0, |row| row.revision),
                        definition,
                        target,
                        operation: TimedOperation::Advance(elapsed.min(604_800_000)),
                        occurred_at_unix_ms: super::npc_trade_command::unix_ms_now(),
                    },
                    now,
                ));
            }
            let Some((request, at)) = lane.pending.clone() else {
                continue;
            };
            match self
                .root
                .commit_timed_action_in_scope(
                    self.character,
                    self.holder,
                    fence,
                    request,
                    house_origin,
                )
                .await
            {
                Ok(result)
                    if result.disposition
                        == oteryn_protocol_oteryn::timed_item::TimedDisposition::Ok =>
                {
                    retired_equipment |= result.retired;
                    clock.refresh_equipment |= result.retired;
                    if result.retired {
                        retired_items.insert(item.item_instance_id);
                    }
                    lane.at_ms = at;
                    lane.pending = None;
                }
                // A distinct command changed the revision. No old elapsed time may be applied
                // to its successor lifetime; reload from that committed row.
                Ok(_) => {
                    lane.at_ms = now;
                    lane.pending = None;
                }
                Err(error) => return Err(error.into()),
            }
        }
        drop(clocks);
        if house {
            // Expiry can change the resident's equipment and every derived effect.
            if !retired_equipment && !refresh_move {
                return Ok(());
            }
            if !self
                .refresh_clock_equipment_effects(actor, session, item_fence, true)
                .await?
            {
                return Err(ClockCheckpointError::rejected("house effects install"));
            }
            // Retain a missing item's clock until publication succeeds so a
            // transient post-expiry read failure can be repaired on a later tick.
            if let Some(clock) = self
                .states
                .timed_items
                .sessions
                .lock()
                .await
                .get_mut(&session)
            {
                clock.items.retain(|id, _| held.contains(id));
                clock.refresh_equipment = false;
                clock.equipment_move_refresh_pending = false;
            }
            return Ok(());
        }
        // Expiry may burn the ring without a client move. Re-read committed custody so
        // its contribution cannot outlive the timed budget. An ordinary checkpoint uses
        // its initial read, also repairing a previous expiry's failed acknowledgement/read.
        let mut reread_error = None;
        if retired_equipment {
            #[cfg(test)]
            if let Ok((entered, proceed)) = RETIRED_EQUIPMENT_READ.try_with(Clone::clone) {
                entered.notify_one();
                proceed.notified().await;
            }
            match self
                .read_clock_equipment(actor, item_fence, native.source_digest(), false)
                .await
            {
                Ok(equipment) => proficiency_equipment = equipment,
                Err(error)
                    if !retired_items.is_empty()
                        && error
                            .durability()
                            .is_some_and(DurabilityError::is_holder_unavailable) =>
                {
                    // The committed burn proves which contributions ended under this spell lane.
                    // Keep the refresh pending for a complete, current equipment projection.
                    proficiency_equipment
                        .items
                        .retain(|item| !retired_items.contains(&item.item_instance_id));
                    reread_error = Some(error);
                }
                Err(error) => return Err(error),
            }
            let Some(active) = super::equipment_move::equipment_effects_owner::equipped_mana_shield(
                &proficiency_equipment,
                native,
            ) else {
                return Err(ClockCheckpointError::rejected("retired equipment shield"));
            };
            active_mana_shield = active;
        }
        let runtime = self.runtime.lock().await;
        if self
            .install_proficiency_equipment(&runtime, actor, session, &proficiency_equipment)
            .await
            .is_none()
        {
            return Err(ClockCheckpointError::rejected("proficiency install"));
        }
        let mut states = self.states.spell_states.lock().await;
        let Some(state) = states.get_mut(&runtime, actor, session) else {
            return if retired_equipment {
                Err(ClockCheckpointError::rejected("retired equipment owner"))
            } else {
                Ok(())
            };
        };
        use super::equipment_move::equipment_effects_owner as effects_owner;
        // The periodic read also repairs committed moves whose post-commit
        // refresh could not publish before the controlling connection closed.
        if effects_owner::install_worn_conditions(state, &proficiency_equipment, native).is_none() {
            return Err(ClockCheckpointError::rejected("worn conditions"));
        }
        if retired_equipment || refresh_move {
            let Some(effects) = effects_owner::equipment_effects(&proficiency_equipment, native)
            else {
                return Err(ClockCheckpointError::rejected("equipment suppressions"));
            };
            effects_owner::install_suppressions(state, effects);
        }
        state.install_equipped_mana_shield(active_mana_shield);
        drop(states);
        drop(runtime);
        if let Some(error) = reread_error {
            return Err(error);
        }
        if (retired_equipment || refresh_move)
            && let Some(clock) = self
                .states
                .timed_items
                .sessions
                .lock()
                .await
                .get_mut(&session)
        {
            clock.refresh_equipment = false;
            clock.equipment_move_refresh_pending = false;
        }
        Ok(())
    }

    async fn read_clock_equipment(
        &self,
        actor: ExactActorRef,
        fence: CurrentCharacterItemFence,
        digest: [u8; 32],
        house: bool,
    ) -> Result<EquipmentSnapshot, ClockCheckpointError> {
        if house {
            return super::equipment_move::read_house_clock_equipment(
                self,
                actor,
                fence.game_session_id,
                fence,
            )
            .await
            .and_then(|equipment| {
                (equipment.content_digest == digest)
                    .then_some(equipment)
                    .ok_or(EquipmentError::Rejected("house content changed"))
            })
            .map_err(ClockCheckpointError::from);
        }
        self.read_clock_channel_equipment(fence, digest).await
    }

    pub(super) async fn read_clock_channel_equipment(
        &self,
        fence: CurrentCharacterItemFence,
        digest: [u8; 32],
    ) -> Result<EquipmentSnapshot, ClockCheckpointError> {
        let read = self
            .root
            .read_movement_equipment(self.character, self.holder, &fence, digest)
            .await?;
        (read.fence() == &fence && read.equipment().content_digest == digest)
            .then(|| read.equipment().clone())
            .ok_or_else(|| ClockCheckpointError::rejected("equipment fence changed"))
    }

    pub(super) async fn refresh_clock_equipment_effects(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        fence: CurrentCharacterItemFence,
        house: bool,
    ) -> Result<bool, ClockCheckpointError> {
        #[cfg(test)]
        if FAIL_CLOCK_EFFECTS_REFRESH.try_with(|()| ()).is_ok() {
            return Err(DurabilityError::Unavailable.into());
        }
        let effects = if house {
            self.read_house_equipment_effects(actor, session, fence, true)
                .await?
        } else {
            self.read_fenced_equipment_effects(fence).await?
        };
        let runtime = self.runtime.lock().await;
        let installed = if house {
            self.install_house_admission_suppressions(&runtime, actor, session, fence, effects)
                .await
        } else {
            self.install_admission_suppressions(&runtime, actor, session, effects)
                .await
        };
        Ok(installed.is_some())
    }
}
