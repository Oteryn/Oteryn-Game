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
use super::owner_copy::Part;
use super::timed_item_clock::ClockCheckpointError;
use super::{AdmissionRefusal, ComposedFreshAdmission, channel_journal::Unsaved};
use crate::content::native_gameplay::NativeGameplayState;
use crate::content::{ReferenceItemField, ReferenceWeaponType};
use crate::durability::character_equipment::{EquipmentSnapshot, EquippedItem};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::item_queue::QueuedItemError;
use crate::durability::item_timed_runtime::{TimedOperation, TimedRequest};
use crate::durability::item_timed_state::TimedWriteError;
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::item_timed_state::{TimedDefinitionFacts, TimedExpiryTarget};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::{GameSessionId, RuntimeScopeRefV1};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::weapon_charge::spell_uses_a_charge;
use oteryn_protocol_oteryn::timed_item::TimedDisposition;
use sha2::{Digest, Sha256};
#[cfg(test)]
use std::collections::{HashMap, HashSet};

#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::weapon_charge::WeaponCharges;
use oteryn_gameplay_dispatch_core::gameplay_transport::weapon_charge::{
    ChargedWeapon, Due, LOOK_AGAIN, Lane, UsedWeapons, WRITES_BEFORE_COMMAND,
};

/// The melee weapon that swings, when its definition has charges. The hands are asked as by
/// `resolution::swing_weapon`.
fn charged_item<'a>(
    content: &NativeGameplayState,
    equipment: &'a EquipmentSnapshot,
) -> Option<&'a EquippedItem> {
    for slot in [6, 5] {
        let Some(item) = equipment.items.iter().find(|item| item.slot == slot) else {
            continue;
        };
        let semantics = &content
            .item_policy(
                &item.definition.production_key,
                &item.definition.revision_ref,
            )?
            .record()
            .semantics;
        let weapon = match &semantics.weapon {
            ReferenceItemField::NotApplicable => continue,
            ReferenceItemField::Known(weapon) => weapon,
            ReferenceItemField::Unknown | ReferenceItemField::Conflict => return None,
        };
        let ReferenceItemField::Known(kind) = weapon.weapon_type else {
            return None;
        };
        match kind {
            ReferenceWeaponType::Shield
            | ReferenceWeaponType::Ammunition
            | ReferenceWeaponType::Spellbook => {}
            ReferenceWeaponType::Distance | ReferenceWeaponType::Wand => return None,
            ReferenceWeaponType::Club
            | ReferenceWeaponType::Sword
            | ReferenceWeaponType::Axe
            | ReferenceWeaponType::Fist => {
                return matches!(semantics.charges, ReferenceItemField::Known(_)).then_some(item);
            }
        }
    }
    None
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// One use of the worn weapon on one creature, or one cast that uses it. Reads only memory:
    /// while the copy of the worn items is dropped, a use is not counted.
    pub(super) fn spend_weapon_charge(&self, session: GameSessionId) {
        self.with_charged_weapon(session, |content, item| {
            self.states
                .timed_items
                .weapon_charges
                .spend(session, item.item_instance_id, || {
                    ChargedWeapon::of(content, item)
                });
        });
    }

    /// The worn weapon that pays for a swing, as the copy of the worn items knows it.
    fn with_charged_weapon<T>(
        &self,
        session: GameSessionId,
        with: impl FnOnce(&NativeGameplayState, &EquippedItem) -> T,
    ) -> Option<T> {
        let content = self.active_generation?.native_gameplay()?;
        let worn = self.states.owner_copies.worn(session)?;
        let equipment = worn.equipment();
        if equipment.content_digest != content.source_digest() {
            return None;
        }
        charged_item(content, equipment).map(|item| with(content, item))
    }

    pub(super) fn wears_charged_weapon(&self, session: GameSessionId) -> bool {
        self.with_charged_weapon(session, |_, _| ()).is_some()
    }

    /// Whether a swing has to wait: a command of its player may take the charged weapon out of the
    /// hand, and what is used after the count was saved would find no weapon to pay. The caller
    /// holds the runtime from here to [`Self::spend_weapon_charge`], and a command begins under it.
    pub(super) fn charged_weapon_may_move(&self, session: GameSessionId) -> bool {
        let listed = self.states.journal.get();
        (listed.is_some_and(|journal| journal.in_command(session))
            || self.states.timed_items.weapon_charges.in_command(session))
            && self.wears_charged_weapon(session)
    }

    /// Without a list, before a command that may move the weapon: write all that its swings used,
    /// and only when nothing is owed let the command begin. The write cannot run under the runtime,
    /// so a swing after it is written again. False: something is owed, and no command began.
    pub(super) async fn write_charges_before_command(
        &self,
        fence: &CurrentCharacterItemFence,
    ) -> bool {
        let session = fence.game_session_id;
        let charges = &self.states.timed_items.weapon_charges;
        for _ in 0..WRITES_BEFORE_COMMAND {
            if !self.write_unlisted_charges(fence, true).await {
                return false;
            }
            // A swing that already looked at the gate ends before the count is looked at.
            let _no_swing = if self.wears_charged_weapon(session) {
                Some(self.runtime.lock().await)
            } else {
                None
            };
            if charges.begin_command_if_paid(session) {
                return true;
            }
        }
        false
    }

    /// Before the Channel stops: every session that owes charges pays them, with a list and
    /// without one, also a session that the clock of the worn items does not know. What the list
    /// does not take is written here. The caller holds no guard of the runtime, and the list still
    /// runs. Returns how many sessions still owe something, for the caller to try again.
    pub(super) async fn settle_all_charges(&self) -> usize {
        let mut owing = 0;
        for session in self.states.timed_items.weapon_charges.debtors() {
            if !self.settle_charges_before_death(session).await {
                owing += 1;
            }
        }
        owing
    }

    /// Before the end of a session writes its count: learn whether its weapon is empty, as a
    /// command does, so the last clock of the session can end it. The written count would leave an
    /// empty weapon one charge that nobody knows of, so the end waits for a read that failed. The
    /// caller bounds the wait.
    pub(super) async fn learn_before_the_end(&self, fence: &CurrentCharacterItemFence) {
        let charges = &self.states.timed_items.weapon_charges;
        while charges.may_be_empty(fence.game_session_id)
            && self.look_at_used_weapons(fence).await == UsedWeapons::Later
        {
            tokio::time::sleep(LOOK_AGAIN).await;
        }
    }

    /// Without a list, write what the weapons of a session lost: with `force` all of it, else only
    /// what was owed long enough. False: something is still owed after `force`, and what would take
    /// the weapon away or end the session has to wait. With a list there is nothing to do here. A
    /// House or an Instance has no list. The caller holds no guard of the runtime.
    pub(super) async fn write_unlisted_charges(
        &self,
        fence: &CurrentCharacterItemFence,
        force: bool,
    ) -> bool {
        if self.journal_of(fence).is_some() {
            return true;
        }
        self.write_owed_charges(fence, force).await
    }

    /// As [`Self::write_unlisted_charges`], also beside a list that does not take the charges.
    pub(super) async fn write_owed_charges(
        &self,
        fence: &CurrentCharacterItemFence,
        force: bool,
    ) -> bool {
        let session = fence.game_session_id;
        let charges = &self.states.timed_items.weapon_charges;
        // An earlier write whose outcome is unknown goes first, then what was spent since.
        for _ in 0..3 {
            let spent = charges.begin_writes(session, force);
            if spent.is_empty() {
                break;
            }
            let ids: Vec<_> = spent
                .iter()
                .map(|one| (one.item, one.transaction))
                .collect();
            let written = self
                .root
                .write_spent_charges(self.character, self.holder, *fence, spent)
                .await;
            match written {
                Ok(()) => {}
                // As the list drops an entry that the store refuses: a repeat changes nothing.
                Err(QueuedItemError::Refused) => {
                    super::operator_event("event=weapon_charges_refused");
                }
                Err(QueuedItemError::Unavailable(_)) => return false,
            }
            for (item, transaction) in ids {
                charges.with(session, item, |lane| lane.end_write(transaction));
            }
        }
        !force || !charges.owes(session)
    }

    /// Before a death takes items: the store draws them out of what it knows, and a weapon that is
    /// lost pays no more. A planned stop pays the same way. False: try again.
    pub(super) async fn settle_charges_before_death(&self, session: GameSessionId) -> bool {
        let charges = &self.states.timed_items.weapon_charges;
        if !charges.owes(session) {
            return true;
        }
        let fence = match self.current_quest_fence(session).await {
            Ok(Some(fence)) => fence.item_fence(),
            // The session is over, and its end has settled this.
            Ok(None) => return true,
            Err(()) => return false,
        };
        if let Some((journal, _)) = self.journal_of(&fence) {
            // What the list does not take now is written here: no later round finds the weapon.
            charges.record(&fence, journal);
            return self.write_owed_charges(&fence, true).await;
        }
        self.write_unlisted_charges(&fence, true).await
    }

    /// Before a command counts the charges as saved: read what a weapon has that was used before
    /// the clock asked for its row. The row would keep one charge and nobody would know that the
    /// weapon is empty. False: try again.
    pub(super) async fn read_used_weapons(&self, fence: &CurrentCharacterItemFence) -> bool {
        self.look_at_used_weapons(fence).await == UsedWeapons::Read
    }

    async fn look_at_used_weapons(&self, fence: &CurrentCharacterItemFence) -> UsedWeapons {
        if !matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. }) {
            return UsedWeapons::Read;
        }
        let session = fence.game_session_id;
        let charges = &self.states.timed_items.weapon_charges;
        let unread = charges.unread(session);
        if unread.is_empty() {
            return UsedWeapons::Read;
        }
        #[cfg(test)]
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
        let budget = super::AdmissionRetryBudget::for_command(self.root);
        let fence = match self.current_quest_fence_within(&budget, session).await {
            Ok(Some(fence)) => fence,
            Ok(None) => return UsedWeapons::Refused,
            Err(()) => return UsedWeapons::Later,
        };
        for (item, marks) in unread {
            let row = budget
                .retry_unavailable(async || {
                    self.root
                        .read_timed_row(self.character, self.holder, fence, item)
                        .await
                        .map_err(|error| match error {
                            TimedWriteError::Unavailable(_) => AdmissionRefusal::Unavailable,
                            _ => AdmissionRefusal::Rejected,
                        })
                })
                .await;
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
        UsedWeapons::Read
    }

    /// Whether a weapon of this session is empty and the clock has not ended it yet. Nothing may
    /// move it until then. Only a Channel ends a weapon by its use.
    pub(super) fn waits_for_an_empty_weapon(&self, fence: &CurrentCharacterItemFence) -> bool {
        matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. })
            && self
                .states
                .timed_items
                .weapon_charges
                .has_empty(fence.game_session_id)
    }

    /// The clock of the worn items asks once what a weapon has left, and ends one that is empty
    /// when its count is saved. True: the worn weapon is another one now. The caller holds the
    /// spell lane and no other guard than the clocks.
    pub(super) async fn settle_weapon_charges(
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
    fn end_of_weapon(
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
            occurred_at_unix_ms: super::npc_trade_command::unix_ms_now(),
        }
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::domain::timed_item::TimedValues;
    use crate::durability::item_mint::TypedDefinitionRef;

    fn definition(key: &str) -> TypedDefinitionRef {
        TypedDefinitionRef {
            family: "Item".into(),
            production_key: key.into(),
            revision_ref: "definition-r1".into(),
        }
    }

    fn lane(turns_into: Option<&str>) -> Lane {
        Lane::new(ChargedWeapon {
            definition: TimedDefinitionFacts {
                definition: definition("oteryn:item.tibia.i660"),
                full: TimedValues::new(Some(1_000), None).unwrap(),
                lit_continuous: false,
            },
            turns_into: turns_into.map(|key| TimedExpiryTarget {
                definition: definition(key),
                full: None,
                lit_continuous: false,
            }),
        })
    }

    /// Every use counts before the row is known, and what the row holds is less by what the list
    /// has not taken yet.
    #[test]
    fn uses_count_from_the_first_one() {
        let mut lane = lane(Some("oteryn:item.tibia.i3271"));
        lane.spend();
        lane.spend();
        assert_eq!((lane.spent, lane.left), (2, None));
        assert!(lane.asks());
        assert!(!lane.learn(0, 1_000));
        assert_eq!(lane.left, Some(998));
        lane.spend();
        assert_eq!((lane.spent, lane.left), (3, Some(997)));
    }

    /// Without a list a repeated write has the same id and pays once, and uses since it began stay
    /// owed. Nothing is learned from the row meanwhile.
    #[test]
    fn an_unlisted_write_is_repeated_with_the_same_id() {
        let mut lane = lane(Some("oteryn:item.tibia.i3271"));
        assert_eq!(lane.begin_write(true), None, "nothing is owed");
        lane.spend();
        lane.spend();
        assert_eq!(lane.begin_write(false), None, "too soon");
        let (id, charges) = lane.begin_write(true).unwrap();
        assert_eq!(charges, 2);
        lane.spend();
        assert_eq!(lane.begin_write(true), Some((id, 2)));
        assert!(!lane.learn(0, 1_000));
        assert_eq!(lane.left, None);
        lane.end_write([0; 16]);
        assert_eq!(lane.spent, 3, "another write");
        lane.end_write(id);
        lane.end_write(id);
        assert_eq!((lane.spent, lane.marks), (1, 1));
        let (next, charges) = lane.begin_write(true).unwrap();
        assert!(next != id && charges == 1);
    }

    /// A write outside the list whose outcome is unknown enters the list with its own id, and only
    /// then what was used since.
    #[test]
    fn a_begun_write_enters_the_list_with_its_id() {
        let mut lane = lane(Some("oteryn:item.tibia.i3271"));
        lane.spend();
        let begun = lane.begin_write(true).unwrap();
        lane.spend();
        lane.spend();
        assert_eq!(lane.next_entry(), Some(begun));
        lane.entered(begun.1);
        let (next, charges) = lane.next_entry().unwrap();
        assert!(next != begun.0 && charges == 2);
        lane.entered(charges);
        lane.end_write(begun.0);
        assert_eq!((lane.spent, lane.marks), (0, 2));
    }

    fn session() -> GameSessionId {
        let mut bytes = [7; 16];
        (bytes[6], bytes[8]) = (0x70, 0x80);
        GameSessionId::decode(&bytes).unwrap()
    }

    /// Swings before the read count without a limit, and the row then says how many were real.
    #[test]
    fn uses_before_the_read_are_not_more_than_the_weapon_had() {
        let mut keeps_one = lane(None);
        let mut ends = lane(Some("oteryn:item.tibia.i3271"));
        for lane in [&mut keeps_one, &mut ends] {
            for _ in 0..5 {
                lane.spend();
            }
            assert!(!lane.learn(0, 2));
            lane.spend();
        }
        assert_eq!((keeps_one.spent, keeps_one.left), (1, Some(1)));
        assert_eq!((ends.spent, ends.left), (2, Some(0)));

        let mut nothing_to_lose = lane(None);
        nothing_to_lose.spend();
        assert!(!nothing_to_lose.learn(0, 1));
        assert!(nothing_to_lose.spent == 0 && nothing_to_lose.owed.is_none());
    }

    /// Without a list a command begins only when nothing is owed, and then its weapon waits until
    /// the command ends or the player goes on in another session.
    #[test]
    fn an_unlisted_command_begins_when_its_charges_are_paid() {
        let session = session();
        let charges = WeaponCharges::default();
        let mut used = lane(None);
        used.spend();
        charges
            .lock()
            .insert(session, HashMap::from([([1; 16], used)]));
        assert_eq!(charges.debtors(), [session]);
        assert!(!charges.begin_command_if_paid(session));
        assert!(!charges.in_command(session), "a swing came after the write");

        charges.with(session, [1; 16], |lane| lane.paid(1));
        assert!(charges.debtors().is_empty());
        assert!(charges.begin_command_if_paid(session));
        assert!(charges.in_command(session));
        charges.end_command(session);
        assert!(!charges.in_command(session));

        assert!(charges.begin_command_if_paid(session));
        charges.follow(session, &charges, session);
        assert!(!charges.in_command(session));
        assert!(charges.begin_command_if_paid(session));
        charges.retain(&HashSet::new());
        assert!(!charges.in_command(session));
    }

    /// Only a weapon that turns into another one has to be read before its session ends.
    #[test]
    fn the_end_of_a_session_reads_a_weapon_that_may_be_empty() {
        let session = session();
        let charges = WeaponCharges::default();
        let of = |turns_into| {
            let mut lane = lane(turns_into);
            lane.spend();
            HashMap::from([([1; 16], lane)])
        };
        charges.lock().insert(session, of(None));
        assert!(!charges.may_be_empty(session));
        let ends = of(Some("oteryn:item.tibia.i3271"));
        charges.lock().insert(session, ends);
        assert!(charges.may_be_empty(session));
        charges.with(session, [1; 16], |lane| lane.learn(0, 1));
        assert!(!charges.may_be_empty(session) && charges.has_empty(session));
    }

    /// An empty weapon that left the hand is still ended, and one with charges is forgotten.
    #[test]
    fn an_empty_weapon_is_ended_out_of_the_hand_too() {
        let session = session();
        let charges = WeaponCharges::default();
        let mut empty = lane(Some("oteryn:item.tibia.i3271"));
        empty.left = Some(0);
        let mut used = lane(Some("oteryn:item.tibia.i3271"));
        used.left = Some(5);
        charges
            .lock()
            .insert(session, HashMap::from([([1; 16], empty), ([2; 16], used)]));
        assert!(charges.has_empty(session));
        assert!(matches!(
            charges.due(session, None),
            Due::Read { item, .. } if item == [1; 16]
        ));
        assert!(!charges.lock()[&session].contains_key(&[2; 16]));
        charges.forget(session, [1; 16]);
        assert!(!charges.has_empty(session));
    }

    /// The list never takes the last charge of a row, so an empty weapon has one there.
    #[test]
    fn an_empty_weapon_ends_when_its_count_is_saved() {
        let mut lane = lane(Some("oteryn:item.tibia.i3271"));
        assert!(!lane.learn(0, 2));
        lane.spend();
        lane.spend();
        lane.spend();
        assert_eq!((lane.spent, lane.left), (2, Some(0)));
        assert!(!lane.asks());
        lane.spent = 0;
        lane.marks = 1;
        assert!(lane.asks());
        assert!(!lane.learn(0, 2), "read before the count was recorded");
        assert!(lane.learn(1, 1));
    }

    #[test]
    fn a_weapon_that_turns_into_nothing_keeps_its_last_charge() {
        let mut lane = lane(None);
        assert!(!lane.learn(0, 2));
        lane.spend();
        lane.spend();
        assert_eq!((lane.spent, lane.left), (1, Some(1)));
        lane.spent = 0;
        lane.marks = 1;
        assert!(!lane.asks());

        let mut hit_before_the_read = self::lane(None);
        hit_before_the_read.spend();
        assert!(!hit_before_the_read.learn(0, 1));
        assert_eq!(hit_before_the_read.left, Some(1));
    }

    #[test]
    fn a_weapon_with_more_in_its_row_goes_on() {
        let mut lane = lane(Some("oteryn:item.tibia.i3271"));
        lane.left = Some(0);
        assert!(!lane.learn(0, 5));
        assert_eq!(lane.left, Some(5));
    }

    #[test]
    fn only_the_spells_of_the_weapon_use_a_charge() {
        assert!(spell_uses_a_charge("candidate:spell/berserk"));
        assert!(!spell_uses_a_charge("candidate:spell/inflict_wound"));
        assert!(!spell_uses_a_charge("candidate:spell/shield_slam"));
    }
}
