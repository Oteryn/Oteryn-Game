//! What a session wears whose last changes of gear are not saved yet.
use super::*;

const HELMET: [u8; 16] = [0x31; 16];
const ARMOR: [u8; 16] = [0x32; 16];

fn item(item_instance_id: [u8; 16], slot: u8) -> EquippedItem {
    EquippedItem {
        tier: 0,
        slot,
        item_instance_id,
        definition: TypedDefinitionRef {
            family: "Item".into(),
            production_key: format!("item.{slot}"),
            revision_ref: "1".into(),
        },
        quantity: 1,
        state_revision: 3,
        wear: None,
    }
}

/// The worn rows at `revision`, as a store or a planner has them.
fn gear(revision: u64, items: Vec<EquippedItem>) -> EquipmentSnapshot {
    EquipmentSnapshot {
        revision,
        items,
        ..worn(fence(1, 1).item_fence(), 1).equipment().clone()
    }
}

fn stamp(equipment: EquipmentSnapshot) -> String {
    worn(fence(1, 1).item_fence(), 1)
        .wearing(equipment)
        .watch_stamp()
}

fn put_on(copies: &OwnerCopies, after: &EquipmentSnapshot, moved: [u8; 16]) -> bool {
    let from = copies.worn(session(1)).expect("worn copy");
    copies.equip(&from, after, (&[moved], None), || Ok::<_, ()>(())) == Some(Ok(()))
}

/// The helmet goes on, then the armor.
fn dressed() -> OwnerCopies {
    let copies = armed(10);
    assert!(put_on(&copies, &gear(2, vec![item(HELMET, 1)]), HELMET));
    assert!(put_on(&copies, &both(), ARMOR));
    copies
}

fn both() -> EquipmentSnapshot {
    gear(3, vec![item(HELMET, 1), item(ARMOR, 4)])
}

fn proof(copies: &OwnerCopies, equipment: EquipmentSnapshot) {
    let mut row = armed_row(10);
    row.worn = Some(stamp(equipment));
    prove(copies, vec![row]);
}

#[tokio::test(start_paused = true)]
async fn a_swing_after_an_equip_sees_it_and_every_stored_read_is_settled() {
    let copies = armed(10);
    let late = copies.note(session(1));
    let mark = copies.gear_of(late).expect("mark");
    assert!(put_on(&copies, &gear(2, vec![item(HELMET, 1)]), HELMET));
    assert!(put_on(&copies, &both(), ARMOR));
    let held = copies.swing(session(1)).expect("swing copy");
    assert_eq!(held.worn.equipment(), &both());
    assert!(held.talisman.is_some() && held.proficiency);
    // The weapon of the next swing is taken anew, and a read that ran meanwhile is old.
    assert_eq!(copies.gear_state(session(1), mark), GearState::Moved);
    assert!(!copies.unmoved(late));
    for stored in [gear(1, Vec::new()), gear(2, vec![item(HELMET, 1)]), both()] {
        assert_eq!(copies.wears(session(1), stored), both());
    }
    // Neither the end of a command nor another writer takes the gear off again.
    copies.drop_part(Whose::Session(session(1)), Part::All);
    assert!(copies.worn(session(1)).is_none());
    assert_eq!(copies.wears(session(1), gear(1, Vec::new())), both());
    assert_eq!(copies.wears(session(2), gear(1, Vec::new())).items, []);
}

#[tokio::test(start_paused = true)]
async fn a_proof_before_the_save_drops_no_copy_and_one_after_it_judges_again() {
    let copies = dressed();
    for stored in [gear(1, Vec::new()), gear(2, vec![item(HELMET, 1)])] {
        tokio::time::advance(Duration::from_millis(100)).await;
        proof(&copies, stored);
        assert_eq!(swing(&copies), (true, true, true, true));
        assert!(copies.owes_worn(session(1)));
    }
    tokio::time::advance(Duration::from_millis(100)).await;
    proof(&copies, both());
    assert_eq!(swing(&copies), (true, true, true, true));
    assert!(!copies.owes_worn(session(1)));
    // Another writer takes the armor. It is newer than what was saved.
    let bare = gear(4, vec![item(HELMET, 1)]);
    tokio::time::advance(Duration::from_millis(100)).await;
    proof(&copies, bare.clone());
    assert!(copies.worn(session(1)).is_none());
    assert_eq!(copies.wears(session(1), bare.clone()), bare);
}

#[tokio::test(start_paused = true)]
async fn an_equip_that_the_list_refuses_or_that_was_planned_from_an_older_gear_changes_nothing() {
    let copies = armed(10);
    let from = copies.worn(session(1)).expect("worn copy");
    let after = gear(2, vec![item(HELMET, 1)]);
    assert_eq!(
        copies.equip(&from, &after, (&[HELMET], None), || Err("full")),
        Some(Err("full"))
    );
    assert_eq!(
        copies
            .worn(session(1))
            .expect("worn copy")
            .equipment()
            .items,
        []
    );
    assert!(!copies.owes_worn(session(1)));
    assert!(put_on(&copies, &after, HELMET));
    assert_eq!(
        copies.equip(&from, &both(), (&[ARMOR], None), || -> Result<(), ()> {
            unreachable!("the plan is old")
        }),
        None
    );
    assert_eq!(copies.wears(session(1), gear(1, Vec::new())), after);
}

/// A helmet that was taken off can go on again without a read, until a command that memory did not
/// answer may have changed it.
#[tokio::test(start_paused = true)]
async fn an_item_that_was_taken_off_is_known_until_a_stored_command() {
    let copies = dressed();
    let facts = |copies: &OwnerCopies, item| copies.wear_facts(session(1), item);
    assert_eq!(facts(&copies, HELMET), None, "it is worn");
    assert!(put_on(&copies, &gear(4, vec![item(ARMOR, 4)]), HELMET));
    assert_eq!(
        facts(&copies, HELMET),
        Some(WearFacts {
            tier: 0,
            state_revision: 4,
            bare: true,
            time: None,
        })
    );
    assert_eq!(facts(&copies, ARMOR), None);
    copies.drop_part(Whose::Session(session(1)), Part::Commanded);
    assert_eq!(facts(&copies, HELMET), None);
}

/// The stored row still has the time from before the wear, so only this says what is left.
#[tokio::test(start_paused = true)]
async fn what_ran_out_while_it_was_worn_keeps_its_time() {
    let copies = dressed();
    let from = copies.worn(session(1)).expect("worn copy");
    let moved = [HELMET, ARMOR];
    let after = gear(4, Vec::new());
    let taken = copies.equip(&from, &after, (&moved, Some((HELMET, 700))), || {
        Ok::<_, ()>(())
    });
    assert_eq!(taken, Some(Ok(())));
    let facts = |item| {
        let facts = copies.wear_facts(session(1), item).expect("known");
        (facts.bare, facts.time)
    };
    assert_eq!(facts(HELMET), (false, Some(700)));
    assert_eq!(facts(ARMOR), (true, None));
}

#[tokio::test(start_paused = true)]
async fn imbuement_time_runs_on_the_gear_from_memory() {
    let copies = dressed();
    copies
        .writing(Whose::Session(session(1)), Part::Worn)
        .imbuements_debited(&[debit(5_000, 4_000)]);
    let held = copies.worn(session(1)).expect("worn copy");
    assert_eq!(held.equipment(), &both());
    assert_eq!(held.imbuements()[0].remaining_ms, 4_000);
    proof(&copies, gear(1, Vec::new()));
    assert!(copies.worn(session(1)).is_some());
}
