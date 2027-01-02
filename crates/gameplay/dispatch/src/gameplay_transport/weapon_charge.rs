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
use super::ComposedFreshAdmission;
use super::timed_item_clock::ClockCheckpointError;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::character_equipment::EquipmentSnapshot;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::item_timed_state::{TimedDefinitionFacts, TimedExpiryTarget};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::GameSessionId;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::weapon_charge::spell_uses_a_charge;
#[cfg(test)]
use std::collections::{HashMap, HashSet};

#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::weapon_charge::WeaponCharges;
#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::weapon_charge::{ChargedWeapon, Due, Lane};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn wears_charged_weapon(&self, session: GameSessionId) -> bool {
        self.combat().wears_charged_weapon(session)
    }

    #[cfg(test)]
    pub(super) fn charged_weapon_may_move(&self, session: GameSessionId) -> bool {
        self.combat().charged_weapon_may_move(session)
    }

    pub(super) async fn write_charges_before_command(
        &self,
        fence: &CurrentCharacterItemFence,
    ) -> bool {
        self.combat().write_charges_before_command(fence).await
    }

    pub(super) async fn settle_all_charges(&self) -> usize {
        self.combat().settle_all_charges().await
    }

    pub(super) async fn learn_before_the_end(&self, fence: &CurrentCharacterItemFence) {
        self.combat().learn_before_the_end(fence).await;
    }

    pub(super) async fn write_unlisted_charges(
        &self,
        fence: &CurrentCharacterItemFence,
        force: bool,
    ) -> bool {
        self.combat().write_unlisted_charges(fence, force).await
    }

    pub(super) async fn write_owed_charges(
        &self,
        fence: &CurrentCharacterItemFence,
        force: bool,
    ) -> bool {
        self.combat().write_owed_charges(fence, force).await
    }

    pub(super) async fn settle_charges_before_death(&self, session: GameSessionId) -> bool {
        self.combat().settle_charges_before_death(session).await
    }

    pub(super) async fn read_used_weapons(&self, fence: &CurrentCharacterItemFence) -> bool {
        self.combat().read_used_weapons(fence).await
    }

    pub(super) fn waits_for_an_empty_weapon(&self, fence: &CurrentCharacterItemFence) -> bool {
        self.combat().waits_for_an_empty_weapon(fence)
    }

    pub(super) async fn settle_weapon_charges(
        &self,
        fence: CurrentCharacterGameplayFence,
        equipment: &EquipmentSnapshot,
        content: &NativeGameplayState,
    ) -> Result<bool, ClockCheckpointError> {
        self.combat()
            .settle_weapon_charges(fence, equipment, content)
            .await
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
