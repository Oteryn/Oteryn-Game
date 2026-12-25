//! A shot out of a worn quiver hits without a holder pass, and its arrow is saved once, with the
//! list of the Channel.
use super::full_world_support::*;
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::memory_cast_fixtures::{Owner, prove, read_ground, receipts};
use super::owner_swing_fixtures::{
    Case, Fight, cold, copied_arrows, health, second_stack, seed_items, stored_arrows, swing,
};
use crate::durability::{observe_passes, with_single_stalled_commit_response};
use crate::gameplay_transport::channel_journal::{RunEnd, Unsaved};
use crate::gameplay_transport::item_use::from_memory::{Remembered, StoredItems};
use crate::gameplay_transport::owner_copy::Part;
use oteryn_foundation::CancellationToken;

#[test]
fn a_shot_out_of_the_quiver_makes_no_pass_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_with_stack(
        "shot-from-memory",
        scenario_thread::LARGE_STACK_BYTES,
        scenario,
    )
}

fn scenario() -> TestResult {
    world_scenario!(
        "shot_from_memory",
        |h,
         _request,
         seal,
         authority,
         world_id,
         native,
         world,
         cells,
         room,
         pin,
         deps,
         actor,
         session,
         owner,
         fence,
         admitted| {
            seed_items(&h, Case::Quiver).await?;
            step_west(&mut owner, actor, session).await?;
            assert_eq!(step_west(&mut owner, actor, session).await?, TRADE_CELL);
            owner.open_list(true).await.ok_or("a new list")?;
            let now = owner.owner_now();
            let rat = {
                let mut runtime = owner.runtime.lock().await;
                let rat = runtime
                    .realize_native_qualification_spawn(
                        pin.clone(),
                        "oteryn:creature.rat",
                        RAT_CELL,
                    )
                    .map_err(debug)?
                    .actor;
                runtime
                    .set_test_creature_health(rat, 1_000_000)
                    .map_err(debug)?;
                let target = EntityRef {
                    identity: rat.placement_identity(),
                    generation: rat.actor_local_generation(),
                };
                assert_eq!(
                    owner.states.attack.lock().await.set_target(
                        &runtime,
                        Some(&room),
                        actor,
                        session,
                        now,
                        Some(target),
                        1,
                    ),
                    AttackIntentDisposition::Ok
                );
                rat
            };
            let fight = Fight {
                actor,
                session,
                rat,
                fence,
            };
            let outcome = shoot(&h, &mut owner, fight).await;
            drop(owner);
            drop(authority);
            drop(seal);
            // A failed check still removes its database.
            let cleanup = h.cleanup().await;
            outcome?;
            cleanup
        }
    )
}

/// Runs `play` while the saver of the Channel works, and then stops the saver and the list.
async fn while_saving<T>(owner: &Owner<'_, '_, '_>, play: impl Future<Output = T>) -> T {
    let stop = CancellationToken::new();
    let (end, result) = tokio::join!(owner.run_list_saver(&stop), async {
        let result = play.await;
        stop.cancel();
        result
    });
    assert_eq!(end, RunEnd::Saved);
    result
}

async fn shoot(h: &Harness, owner: &mut Owner<'_, '_, '_>, fight: Fight) -> TestResult {
    let session = fight.session;
    let player = (fight.actor, session);
    // The first shot knows no quiver and is paid before it hits. The second one found the copy.
    cold(owner, fight).await?;
    assert_eq!(stored_arrows(h).await?, 99);
    assert_eq!(copied_arrows(owner, session), Some(98));

    let journal = std::sync::Arc::clone(owner.states.journal.get().ok_or("the list is on")?);
    owner.record_positions(&journal).await;
    let shown = |owner: &Owner<'_, '_, '_>| {
        owner
            .states
            .tutorial_sessions
            .take_inventory_changed(session)
    };
    let _ = shown(owner);
    // Shots until two at least are fired and one of them hits.
    let whole = health(owner, fight).await?;
    let mut left = 98;
    while left > 96 || health(owner, fight).await? == whole {
        assert!(left > 20, "a shot from memory hits");
        read_ground(owner, player).await?;
        assert_eq!(swing(owner, fight).await?, (0, 0), "nothing is stored");
        left -= 1;
        assert_eq!(copied_arrows(owner, session), Some(left));
        assert!(shown(owner), "the client is told of the spent arrow");
        prove(owner).await?;
        assert_eq!(
            copied_arrows(owner, session),
            Some(left),
            "a proof before the save keeps the copy"
        );
    }
    assert_eq!(
        stored_arrows(h).await?,
        99,
        "a process that ends now loses the shots and their arrows"
    );
    assert_eq!(receipts(h).await?, 1);

    // The open quiver shows what is left, without a read and without an early save.
    let (view, passes) = observe_passes(owner.remembered_container(&fight.fence, id(72))).await;
    let Remembered::Known(view) = view else {
        return Err("memory shows the quiver".into());
    };
    assert_eq!(passes, 0);
    let counts: Vec<_> = view
        .entries
        .iter()
        .map(|entry| (entry.item.item_instance_id, entry.item.quantity))
        .collect();
    assert_eq!(counts, [(id(74), u32::try_from(left)?), (id(75), 7)]);

    // A writer of the server does not take what the shots hold.
    let write = |unsaved| {
        owner
            .states
            .server_item_write(session, Part::Quiver, unsaved)
            .is_some()
    };
    assert!(!write(Unsaved::RefuseAny));
    assert!(!write(Unsaved::OvertakeAllBut(&[id(74)])));

    // A stored command finds every shot saved, and no shot comes under it: it is paid first. The
    // saver is not stopped here, because a planned stop closes the list for the rest of the play.
    let never = CancellationToken::new();
    let stored = tokio::select! {
        end = owner.run_list_saver(&never) => return Err(format!("the saver ended: {end:?}").into()),
        stored = async {
            let stored = owner.save_before_stored_items(&fight.fence).await;
            journal.all_saved().await;
            stored
        } => stored,
    };
    assert_eq!(stored, StoredItems::Saved);
    assert_eq!(stored_arrows(h).await?, left, "each shot is saved once");
    assert_eq!(receipts(h).await?, 100 - left);
    prove(owner).await?;
    let (_, paid) = swing(owner, fight).await?;
    assert!(paid > 0, "this shot is paid by its transaction");
    assert_eq!(stored_arrows(h).await?, left - 1);
    journal.end_command(session);

    // The last arrow of a stack goes from memory too, and the next shot takes the other stack.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE game_item_instances SET quantity=1,state_revision=state_revision+1 \
         WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(74).as_slice())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    prove(owner).await?;
    assert_eq!(copied_arrows(owner, session), None);
    read_ground(owner, player).await?;
    assert_eq!(swing(owner, fight).await?.1, 0);
    assert!(owner.states.owner_copies.swing(session).is_some());
    assert_eq!(copied_arrows(owner, session), None, "the stack is used up");
    read_ground(owner, player).await?;
    assert_eq!(swing(owner, fight).await?, (0, 0));
    assert_eq!(stored_arrows(h).await?, 1);
    assert_eq!(second_stack(h).await?, (7, "1".to_owned()));

    // The end of the session saves both. The answer to the first COMMIT is lost, and the repeat
    // finds what was saved.
    let (released, lost) = with_single_stalled_commit_response(
        0,
        while_saving(owner, async {
            owner
                .leave_list([fight.fence], Duration::from_secs(60))
                .await
                .is_some()
        }),
    )
    .await;
    assert!(lost, "a save reached COMMIT");
    assert!(released, "every shot is saved");
    assert_eq!(stored_arrows(h).await?, 0);
    assert_eq!(second_stack(h).await?, (6, "2".to_owned()));
    assert_eq!(receipts(h).await?, 103 - left);
    Ok(())
}
