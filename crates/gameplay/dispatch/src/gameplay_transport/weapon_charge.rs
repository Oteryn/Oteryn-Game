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
//! session, a command on stored items and a death.
use super::owner_copy::Part;
use super::timed_item_clock::ClockCheckpointError;
use super::{ComposedFreshAdmission, channel_journal::Unsaved};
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

use oteryn_gameplay_dispatch_core::gameplay_transport::weapon_charge::{ChargedWeapon, Due, Lane};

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
        self.states
            .journal
            .get()
            .is_some_and(|journal| journal.in_command(session))
            && self.wears_charged_weapon(session)
    }

    /// Without a list, write what the weapons of a session lost: with `force` all of it, else only
    /// what was owed long enough. False: something is still owed after `force`, and what would take
    /// the weapon away or end the session has to wait. With a list, and outside a Channel, there is
    /// nothing to do here. The caller holds no guard of the runtime.
    pub(super) async fn write_unlisted_charges(
        &self,
        fence: &CurrentCharacterItemFence,
        force: bool,
    ) -> bool {
        if !matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. })
            || self.journal_of(fence).is_some()
        {
            return true;
        }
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
    /// lost pays no more. False: try again.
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
            charges.record(&fence, journal);
            return true;
        }
        self.write_unlisted_charges(&fence, true).await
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
