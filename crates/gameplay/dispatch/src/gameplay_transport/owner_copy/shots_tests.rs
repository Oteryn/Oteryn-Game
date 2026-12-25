//! The quiver of a session whose shots are not saved yet.
use super::*;

fn fire(copies: &OwnerCopies, quantity: u32, state_revision: u64) -> bool {
    copies.shoot(session(1), &shot(quantity, state_revision), || true)
}

/// A stored read of the quiver as the next swing takes it.
fn reread(copies: &OwnerCopies, quantity: u32, state_revision: u64) -> Vec<(u32, u64)> {
    copies
        .after_shots(session(1), vec![arrows(quantity, state_revision)])
        .iter()
        .map(|stack| (stack.quantity, stack.state_revision))
        .collect()
}

#[tokio::test(start_paused = true)]
async fn an_unsaved_shot_leaves_the_quiver_and_every_read_of_it() {
    let copies = armed(10);
    let reading = copies.note(session(1));
    assert!(fire(&copies, 10, 5) && fire(&copies, 9, 6));
    assert_eq!(quiver(&copies), Some((8, 7)));
    assert!(!copies.unmoved(reading), "a read during the shots is old");
    // The store has neither, one, or both of them.
    assert_eq!(reread(&copies, 10, 5), [(8, 7)]);
    assert_eq!(reread(&copies, 9, 6), [(8, 7)]);
    assert_eq!(reread(&copies, 8, 7), [(8, 7)]);
    // A later stored write is newer than the shots.
    assert_eq!(reread(&copies, 30, 8), [(30, 8)]);
}

#[tokio::test(start_paused = true)]
async fn a_proof_of_the_store_before_the_save_drops_no_copy() {
    let copies = armed(10);
    assert!(fire(&copies, 10, 5) && fire(&copies, 9, 6));
    for stored in [(10, 5), (9, 6), (8, 7), (8, 7)] {
        tokio::time::advance(Duration::from_millis(100)).await;
        let mut row = armed_row(10);
        row.quiver = vec![arrows(stored.0, stored.1).quiver_stamp()];
        prove(&copies, vec![row]);
        assert_eq!(quiver(&copies), Some((8, 7)), "{stored:?} is stored");
    }
    // Both shots are saved. Another count is somebody else's write now.
    let mut row = armed_row(10);
    row.quiver = vec![arrows(7, 8).quiver_stamp()];
    tokio::time::advance(Duration::from_millis(100)).await;
    prove(&copies, vec![row]);
    assert_eq!(quiver(&copies), None);
}

#[tokio::test(start_paused = true)]
async fn the_last_arrow_takes_its_stack_out_of_the_quiver() {
    let copies = armed(1);
    assert!(fire(&copies, 1, 5));
    let empty = |copies: &OwnerCopies| {
        copies
            .swing(session(1))
            .is_some_and(|held| held.quiver.is_empty())
    };
    assert!(empty(&copies));
    assert_eq!(reread(&copies, 1, 5), []);
    tokio::time::advance(Duration::from_millis(100)).await;
    prove(&copies, vec![armed_row(1)]);
    assert!(empty(&copies), "the store still has the arrow");
    let mut row = armed_row(1);
    row.quiver.clear();
    tokio::time::advance(Duration::from_millis(100)).await;
    prove(&copies, vec![row]);
    assert!(empty(&copies));
    assert!(!fire(&copies, 1, 5), "nothing is left to shoot");
}

#[tokio::test(start_paused = true)]
async fn a_shot_that_the_list_refuses_or_the_copy_does_not_hold_changes_nothing() {
    let copies = armed(10);
    let mut asked = 0;
    let mut refuse = |spent: &DurableInventoryConsumption| {
        copies.shoot(session(1), spent, || {
            asked += 1;
            false
        })
    };
    assert!(!refuse(&shot(10, 5)));
    assert!(!refuse(&shot(9, 5)));
    assert!(!refuse(&shot(10, 6)));
    assert_eq!(asked, 1, "a shot of another state is not recorded");
    assert_eq!(quiver(&copies), Some((10, 5)));
    assert_eq!(reread(&copies, 10, 5), [(10, 5)]);
}

/// The copy goes with a stored command. The shots before it are saved then, so what the command
/// put into the quiver is what the next swing reads, also at an older revision.
#[tokio::test(start_paused = true)]
async fn the_shots_are_forgotten_once_a_command_finds_them_saved() {
    let copies = armed(10);
    assert!(fire(&copies, 10, 5));
    drop(copies.writing(Whose::Session(session(1)), Part::Quiver));
    assert_eq!(
        reread(&copies, 10, 5),
        [(9, 6)],
        "a dropped copy forgets nothing"
    );
    copies.shots_saved(session(1));
    assert_eq!(reread(&copies, 10, 5), [(10, 5)]);
}

#[tokio::test(start_paused = true)]
async fn an_open_quiver_is_shown_from_the_copy() {
    const QUIVER: [u8; 16] = [8; 16];
    let copies = filled(1);
    let holder = EquippedItem {
        item_instance_id: QUIVER,
        quantity: 1,
        ..arrows(1, 3)
    };
    let fence = fence(1, 1).item_fence();
    let plain = worn(fence, 1);
    let equipment = EquipmentSnapshot {
        items: vec![holder],
        ..plain.equipment().clone()
    };
    copies.install_swing(
        copies.note(session(1)),
        &Arc::new(MovementEquipmentSnapshot::for_test(
            fence,
            equipment,
            Vec::new(),
        )),
        QuiverCopy {
            entries: Arc::new(vec![arrows(2, 5)]),
            slots: vec![QUIVER_SLOT],
            places: Arc::new([(ARROWS, (QUIVER, 4))].into()),
        },
        None,
        None,
    );
    let shown = || {
        let view = copies.worn_quiver(session(1), QUIVER)?;
        assert_eq!(view.container.item_instance_id, QUIVER);
        Some(
            view.entries
                .iter()
                .map(|entry| (entry.item.quantity, entry.placement_ordinal))
                .collect::<Vec<_>>(),
        )
    };
    assert_eq!(shown(), Some(vec![(2, 4)]));
    assert_eq!(
        copies.quiver_place(session(1), &arrows(2, 5)),
        Some((QUIVER, 4))
    );
    assert!(fire(&copies, 2, 5));
    assert_eq!(shown(), Some(vec![(1, 4)]));
    assert_eq!(copies.quiver_place(session(1), &arrows(2, 5)), None);
    assert!(fire(&copies, 1, 6));
    assert_eq!(shown(), Some(Vec::new()));
    assert!(copies.worn_quiver(session(1), ARROWS).is_none());
    drop(copies.writing(Whose::Session(session(1)), Part::Quiver));
    assert_eq!(shown(), None, "without a copy the store answers");
}
