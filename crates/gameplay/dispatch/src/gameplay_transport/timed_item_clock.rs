//! Server owner clock; independent of client packets and selected capabilities.
use super::channel_journal::Unsaved;
use super::owner_copy::Part;
use super::timed_item::*;
use crate::durability::character_equipment::{EquipmentError, EquipmentSnapshot};
use crate::durability::item_timed_runtime::{TimedOperation, TimedRequest};
use crate::durability::item_timed_state::TimedWriteError;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::{CheckoutOutcome, DurabilityError};
use crate::foundation::{ExactActorRef, GameSessionId};
use sha2::{Digest, Sha256};
use std::collections::HashSet;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::timed_item_clock::ClockCheckpointError;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::timed_item_clock::clock_ms;

use oteryn_gameplay_dispatch_core::gameplay_transport::timed_item_clock::{
    runs_out_by_time, track_item,
};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::timed_item_clock::{
    FAIL_CLOCK_EFFECTS_REFRESH, RETIRED_EQUIPMENT_READ,
};

impl super::ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn stop_timed_actor(
        &self,
        actor: crate::foundation::ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.items().stop_timed_actor(actor, session).await
    }

    pub(super) async fn tick_timed_items(&self) {
        self.items().tick_timed_items().await;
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
        let now = clock_ms(self);
        if super::equipment_move::equipment_effects_owner::equipped_mana_shield(&equipment, native)
            .is_none()
        {
            return Err(ClockCheckpointError::rejected("equipped mana shield"));
        }
        let mut clocks = self.states.timed_items.sessions.lock().await;
        // An equip from memory may have come since the read. It changes the clocks under the same
        // guard, so none of its clocks is dropped here.
        let equipment = if house {
            equipment
        } else {
            self.states.owner_copies.wears(session, equipment)
        };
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
        for (id, lane) in &mut clock.items {
            if !held.contains(id)
                && let Some((request, _)) = &lane.pending
            {
                if !self.states.player_trades.physical(session, None) {
                    return Err(ClockCheckpointError::rejected("trade custody"));
                }
                let Some(_writing) = self.states.server_item_write(
                    session,
                    Part::Worn,
                    Unsaved::RefuseItems(&[request.item]),
                ) else {
                    return Err(ClockCheckpointError::rejected("unsaved item action"));
                };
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
                    Err(error @ TimedWriteError::Unavailable(_)) => return Err(error.into()),
                    Ok(_) | Err(_) => lane.clear_pending(),
                }
                retired_equipment = true;
            }
        }
        clock.refresh_equipment = retired_equipment;
        clock.listed = (!house).then_some(item_fence);
        if !house {
            clock
                .items
                .retain(|id, lane| held.contains(id) || lane.retired);
        }
        let mut proficiency_equipment = equipment.clone();
        let mut retired_items = HashSet::new();
        let regeneration = super::equipment_move::equipment_effects_owner::equipped_regeneration(
            &equipment, native,
        )
        .ok_or_else(|| ClockCheckpointError::rejected("worn regeneration"))?;
        let mut items = std::collections::VecDeque::from(equipment.items);
        while let Some(item) = items.pop_front() {
            let Some((definition, target)) = facts(native, &item.definition) else {
                continue;
            };
            let Some(full) = definition.full.remaining_ms() else {
                continue;
            };
            let lane = track_item(&mut clock.items, &item, session, now, self.root, full);
            lane.regeneration = regeneration
                .iter()
                .find(|r| r.item == item.item_instance_id)
                .copied();
            if lane.retired {
                continue;
            }
            lane.runs_out = runs_out_by_time(definition.clone());
            // The row is behind this lane until its entry is saved.
            if let Some(journal) = self.states.journal.get()
                && journal.unsaved_items().contains(&item.item_instance_id)
            {
                if force {
                    return Err(ClockCheckpointError::rejected("unsaved item action"));
                }
                if lane.deadline_ms.is_some_and(|deadline| deadline <= now) {
                    journal.save_early();
                }
                continue;
            }
            let replayed = lane.pending.is_some();
            if !replayed {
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
                lane.begin_pending(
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
                    now,
                );
            }
            let Some((request, at)) = lane.pending.clone() else {
                continue;
            };
            let Some(writing) = self.states.server_item_write(
                session,
                Part::Worn,
                Unsaved::RefuseItems(&[request.item]),
            ) else {
                // The request stays pending. A forced stop has no later pass that would write it.
                if force {
                    return Err(ClockCheckpointError::rejected("unsaved item action"));
                }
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
                    if !result.retired {
                        writing.time_passed();
                    }
                    retired_equipment |= result.retired;
                    clock.refresh_equipment |= result.retired;
                    if result.retired {
                        retired_items.insert(item.item_instance_id);
                        lane.retired = true;
                    }
                    lane.at_ms = at;
                    lane.clear_pending();
                    // A replay settles only the wear up to its own mark. A forced stop is the
                    // last checkpoint of this wear, so the time after that mark is debited too.
                    if force && replayed && !lane.retired {
                        items.push_front(item);
                    }
                }
                // A distinct command changed the revision. No old elapsed time may be applied
                // to its successor lifetime; reload from that committed row.
                Err(error @ TimedWriteError::Unavailable(_)) => return Err(error.into()),
                Ok(_) | Err(_) => {
                    lane.at_ms = now;
                    lane.clear_pending();
                }
            }
        }
        if !house
            && self
                .settle_weapon_charges(fence, &proficiency_equipment, native)
                .await?
        {
            retired_equipment = true;
            clock.refresh_equipment = true;
        }
        let wear: Vec<_> = clock
            .items
            .iter()
            .filter_map(|(id, lane)| lane.qualified_wear(*id))
            .collect();
        let retired: Vec<_> = clock
            .items
            .iter()
            .filter_map(|(id, lane)| lane.retired.then_some((*id, lane.regeneration)))
            .collect();
        drop(clocks);
        if !wear.is_empty() || !retired.is_empty() {
            let mut runtime = self.runtime.lock().await;
            let in_pz = house
                || super::actor_spell::qualified_protection_zone(
                    &mut runtime,
                    self.movement_cells(),
                    actor,
                ) != Some(false);
            let mut states = self.states.spell_states.lock().await;
            let available = if house {
                runtime
                    .assert_house_actor_spell_unreserved(actor, session)
                    .is_ok()
            } else {
                runtime.assert_actor_spell_unreserved(actor).is_ok()
            };
            if !available || states.has_pending_spell_commit(actor, session) {
                return Err(ClockCheckpointError::rejected("pending worn effects"));
            }
            let state = if house {
                states.house_equipment_state_mut(&runtime, actor, session, item_fence)
            } else {
                states.get_mut(&runtime, actor, session)
            };
            if let Some(state) = state {
                let mut clocks = self
                    .states
                    .timed_items
                    .sessions
                    .try_lock()
                    .map_err(|_| ClockCheckpointError::rejected("worn clock busy"))?;
                let clock = clocks
                    .get_mut(&session)
                    .ok_or_else(|| ClockCheckpointError::rejected("worn session"))?;
                // An equip from memory may have come since the read.
                let mut regeneration = if house {
                    regeneration
                } else {
                    let worn = &self.states.owner_copies;
                    super::equipment_move::equipment_effects_owner::equipped_regeneration(
                        &worn.wears(session, proficiency_equipment.clone()),
                        native,
                    )
                    .ok_or_else(|| ClockCheckpointError::rejected("worn regeneration"))?
                };
                for (id, source) in &retired {
                    let Some(source) = source else {
                        continue;
                    };
                    if !regeneration.iter().any(|w| w.item == *id) {
                        regeneration.push(*source);
                    }
                }
                state.install_equipped_regeneration(regeneration);
                state.install_equipped_wear(wear);
                state.settle_equipped_wear(now, in_pz);
                for (id, _) in retired {
                    state.retire_worn_effect(id);
                    clock.items.remove(&id);
                }
            }
        }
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
                clock
                    .items
                    .retain(|id, lane| held.contains(id) || lane.retired);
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
        }
        let runtime = self.runtime.lock().await;
        // An equip from memory may have come since the read. It waits for this lock to show.
        let proficiency_equipment = self
            .states
            .owner_copies
            .wears(session, proficiency_equipment);
        let Some(active_mana_shield) =
            super::equipment_move::equipment_effects_owner::equipped_mana_shield(
                &proficiency_equipment,
                native,
            )
        else {
            return Err(ClockCheckpointError::rejected("equipped mana shield"));
        };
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
        // The installs above cover only part of the Channel's equipment projection. A committed
        // move that could not refresh still owes the rest; a busy holder here keeps the debt.
        if refresh_move
            && !self
                .refresh_clock_equipment_effects(actor, session, item_fence, false)
                .await?
        {
            return Err(ClockCheckpointError::rejected("moved equipment effects"));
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
