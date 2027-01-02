//! The charges of a wielded weapon, as an enchanted sword has them. Crystal takes one for each
//! creature that a swing is used on (`weapons.cpp:446-451`) and one for each cast of a spell that
//! says so (`weapons.cpp:543-548`), and turns the weapon into what it decays to when none is left
//! (`Game::transformItem`, `game.cpp:3084-3111`).
//!
//! A hit only counts here, in memory. Each round of the saver puts the count of a weapon into the
//! list of the Channel as one entry, so a crash gives back one round and no more. The entry never
//! takes the last charge of the row: the clock of the worn items ends the weapon when its count is
//! saved. A weapon whose content names nothing that it turns into keeps its last charge.
//!
//! A Channel without a list (`background_save = false`) writes the count by itself, at most once in
//! [`UNLISTED_EVERY`] and before whatever the list would have been saved for: the end of the
//! session, a command on stored items and a death. The end of a session and a death also write by
//! themselves what a list does not take, because a list in a brake takes no item entry.
//!
//! No command moves a weapon that is empty: the row says that it has one charge until the clock
//! has ended it, and in another hand, or worn again, it would be used once more.

use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::character_equipment::EquipmentSnapshot;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::item_timed_runtime::{TimedOperation, TimedRequest};
use crate::durability::item_timed_state::TimedWriteError;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::RuntimeScopeRefV1;
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::Unsaved;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal;
use oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::Part;
use oteryn_gameplay_dispatch_core::gameplay_transport::timed_item_clock::ClockCheckpointError;
use oteryn_gameplay_dispatch_core::gameplay_transport::weapon_charge::{
    ChargedWeapon, Due, LOOK_AGAIN, Lane, UsedWeapons, charged_item,
};
use oteryn_protocol_oteryn::timed_item::TimedDisposition;
use sha2::{Digest, Sha256};

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    /// Before the end of a session writes its count: learn whether its weapon is empty, as a
    /// command does, so the last clock of the session can end it. The written count would leave an
    /// empty weapon one charge that nobody knows of, so the end waits for a read that failed. The
    /// caller bounds the wait.
    pub async fn learn_before_the_end(&self, fence: &CurrentCharacterItemFence) {
        let charges = &self.states.timed_items.weapon_charges;
        while charges.may_be_empty(fence.game_session_id)
            && self.look_at_used_weapons(fence).await == UsedWeapons::Later
        {
            tokio::time::sleep(LOOK_AGAIN).await;
        }
    }

    /// Before a command counts the charges as saved: read what a weapon has that was used before
    /// the clock asked for its row. The row would keep one charge and nobody would know that the
    /// weapon is empty. False: try again.
    pub async fn read_used_weapons(&self, fence: &CurrentCharacterItemFence) -> bool {
        self.look_at_used_weapons(fence).await == UsedWeapons::Read
    }

    pub async fn look_at_used_weapons(&self, fence: &CurrentCharacterItemFence) -> UsedWeapons {
        if !matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. }) {
            return UsedWeapons::Read;
        }
        let session = fence.game_session_id;
        let charges = &self.states.timed_items.weapon_charges;
        let unread = charges.unread(session);
        if unread.is_empty() {
            return UsedWeapons::Read;
        }
        #[cfg(any(test, feature = "test-support"))]
        if charges
            .failing_reads
            .try_update(
                std::sync::atomic::Ordering::Relaxed,
                std::sync::atomic::Ordering::Relaxed,
                |left| left.checked_sub(1),
            )
            .is_ok()
        {
            return UsedWeapons::Later;
        }
        if let Some(journal) = self.states.journal.get() {
            let unsaved = journal.unsaved_items();
            if unread.iter().any(|(item, _)| unsaved.contains(item)) {
                journal.save_early();
                return UsedWeapons::Later;
            }
        }
        // The saver may hold the write connection right now. The command waits for it in turn.
        let budget =
            oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(
                self.root,
            );
        let fence = match self.host.current_quest_fence_within(&budget, session).await {
            Ok(Some(fence)) => fence,
            Ok(None) => return UsedWeapons::Refused,
            Err(()) => return UsedWeapons::Later,
        };
        for (item, marks) in unread {
            // A plain loop: the callers' packages cannot prove a retry closure `Send`.
            let row = loop {
                let read = self
                    .root
                    .read_timed_row(self.character, self.holder, fence, item)
                    .await
                    .map_err(|error| match error {
                        TimedWriteError::Unavailable(_) => AdmissionRefusal::Unavailable,
                        _ => AdmissionRefusal::Rejected,
                    });
                match read {
                    Ok(row) => break Ok(row),
                    Err(refusal) => {
                        if !budget.retries_unavailable(refusal).await {
                            break Err(refusal);
                        }
                    }
                }
            };
            let row = match row {
                Ok(row) => row,
                Err(AdmissionRefusal::Unavailable) => return UsedWeapons::Later,
                Err(_) => return UsedWeapons::Refused,
            };
            charges.with(session, item, |lane| {
                let stored = row
                    .and_then(|row| row.values)
                    .unwrap_or(lane.weapon.definition.full)
                    .charges();
                if let Some(stored) = stored {
                    lane.learn(marks, stored);
                }
            });
        }
        drop(budget);
        UsedWeapons::Read
    }

    /// The clock of the worn items asks once what a weapon has left, and ends one that is empty
    /// when its count is saved. True: the worn weapon is another one now. The caller holds the
    /// spell lane and no other guard than the clocks.
    pub async fn settle_weapon_charges(
        &self,
        fence: CurrentCharacterGameplayFence,
        equipment: &EquipmentSnapshot,
        content: &NativeGameplayState,
    ) -> Result<bool, ClockCheckpointError> {
        // Only a Channel admits the end of an item by its use.
        if !matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. }) {
            return Ok(false);
        }
        let session = fence.game_session_id;
        let charges = &self.states.timed_items.weapon_charges;
        // What the store does not take now is tried again after the same time.
        let _ = self
            .write_unlisted_charges(&fence.item_fence(), false)
            .await;
        let worn = charged_item(content, equipment)
            .and_then(|item| Some((item.item_instance_id, ChargedWeapon::of(content, item)?)));
        let request = match charges.due(session, worn) {
            Due::Nothing => return Ok(false),
            Due::End(request) => *request,
            Due::Read { item, marks } => {
                // The row is behind the count until its entry is saved.
                if let Some(journal) = self.states.journal.get()
                    && journal.unsaved_items().contains(&item)
                {
                    journal.save_early();
                    return Ok(false);
                }
                let row = self
                    .root
                    .read_timed_row(self.character, self.holder, fence, item)
                    .await?;
                let request = charges.with(session, item, |lane| {
                    let stored = row
                        .and_then(|row| row.values)
                        .unwrap_or(lane.weapon.definition.full)
                        .charges()?;
                    if !lane.learn(marks, stored) {
                        return None;
                    }
                    let revision = row.map_or(0, |row| row.revision);
                    let request =
                        self.end_of_weapon(&fence, item, revision, content.source_digest(), lane);
                    lane.ending = Some(request.clone());
                    Some(request)
                });
                let Some(Some(request)) = request else {
                    return Ok(false);
                };
                request
            }
        };
        let item = request.item;
        // The copy of the worn items is dropped with this guard, so the next swing reads them.
        let Some(_writing) =
            self.states
                .server_item_write(session, Part::Worn, Unsaved::RefuseItems(&[item]))
        else {
            return Ok(false);
        };
        let ended = match self
            .root
            .commit_timed_action(self.character, self.holder, fence, request)
            .await
        {
            Ok(result) => result.disposition == TimedDisposition::Ok,
            Err(error @ TimedWriteError::Unavailable(_)) => return Err(error.into()),
            // It is held no more, or the row is another. The next pass reads it again.
            Err(_) => false,
        };
        charges.forget(session, item);
        if ended {
            self.states.tutorial_sessions.inventory_changed(session);
        }
        Ok(ended)
    }

    /// The last charge of `item`. The same row gives the same ids, so an unknown outcome is asked
    /// for again and not repeated.
    pub fn end_of_weapon(
        &self,
        fence: &CurrentCharacterGameplayFence,
        item: [u8; 16],
        revision: u64,
        content_digest: [u8; 32],
        lane: &Lane,
    ) -> TimedRequest {
        let binding: [u8; 32] = Sha256::new()
            .chain_update(b"oteryn:weapon-charge-end:v1")
            .chain_update(fence.game_session_id.as_bytes())
            .chain_update(item)
            .chain_update(self.holder.fact().registration_revision().to_be_bytes())
            .chain_update(fence.connection_generation.get().to_be_bytes())
            .chain_update(revision.to_be_bytes())
            .finalize()
            .into();
        let mut transaction_id = [0; 16];
        transaction_id.copy_from_slice(&binding[..16]);
        transaction_id[6] = (transaction_id[6] & 15) | 0x70;
        transaction_id[8] = (transaction_id[8] & 63) | 0x80;
        let mut event_id = transaction_id;
        event_id[15] ^= 1;
        TimedRequest {
            transaction_id,
            content_digest,
            event_id,
            binding,
            item,
            expected_revision: revision,
            definition: lane.weapon.definition.clone(),
            target: lane.weapon.turns_into.clone(),
            operation: TimedOperation::Use { elapsed_ms: 0 },
            occurred_at_unix_ms:
                oteryn_gameplay_dispatch_core::gameplay_transport::npc_trade_command::unix_ms_now(),
        }
    }
}
