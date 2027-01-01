//! Rings that run out by time, worn while nothing is saved. The clock in memory is right at any
//! moment, and each round of the saver takes what ran, so a crash gives back one round and no more.
//! A ring that is put on and taken off before any save pays for the time it was worn.
use super::full_world_support::*;
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::memory_cast_fixtures::{Owner, prove};
use super::unsaved_play_fixtures::{assert_custody, restart};
use super::worn_gear_fixtures::*;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::with_single_stalled_commit_response;
use crate::gameplay_transport::channel_journal::RunEnd;
use crate::gameplay_transport::connection::{AdmittedSession, LogoutReply};
use crate::gameplay_transport::equipment_move::move_equipment;
use crate::gameplay_transport::hotkey_equip::pressed;
use crate::gameplay_transport::item_move::{EquipmentMove, EquipmentMoveResult, LoopMoveResult};
use oteryn_foundation::CancellationToken;
use oteryn_protocol_oteryn::hotkey_equip::Request;
use oteryn_protocol_oteryn::item_view::{EquipmentSlot, ItemMoveOutcome};

const LIFE_RING: (u8, &str, i64) = (90, "oteryn:item.tibia.i3052", 20);
const SOFT_BOOTS: (u8, &str, i64) = (91, "oteryn:item.tibia.i6529", 21);
const FULL_MS: i64 = 1_200_000;
const RING: i16 = 8;

type Player = (ExactActorRef, CurrentCharacterItemFence);

#[derive(Clone, Copy)]
enum Case {
    Rounds,
    Two,
    Changes,
    Crash,
    Expiry,
}

#[test]
fn worn_time_is_saved_with_the_round_postgres() -> TestResult {
    run_case("timed-wear-from-memory", Case::Rounds)
}

#[test]
fn the_time_of_two_worn_items_is_one_save_postgres() -> TestResult {
    run_case("timed-wear-of-two", Case::Two)
}

#[test]
fn a_ring_worn_between_two_saves_pays_for_its_time_postgres() -> TestResult {
    run_case("timed-ring-changes", Case::Changes)
}

#[test]
fn a_crash_gives_a_ring_back_as_it_was_saved_postgres() -> TestResult {
    run_case("timed-ring-crash", Case::Crash)
}

#[test]
fn a_ring_that_ends_before_its_save_ends_after_it_postgres() -> TestResult {
    run_case("timed-ring-expiry", Case::Expiry)
}

fn run_case(name: &str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let stack = scenario_thread::LARGE_STACK_BYTES;
    scenario_thread::run_with_stack(name, stack, move || scenario(case))
}

fn scenario(case: Case) -> TestResult {
    world_scenario!(
        "timed_wear_from_memory",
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
            match case {
                Case::Two => seed_in_the_backpack(&h, &[LIFE_RING, SOFT_BOOTS]).await?,
                _ => seed_in_the_backpack(&h, &[LIFE_RING]).await?,
            }
            let (ring, player) = (named(native, LIFE_RING)?, (actor, fence));
            let outcome = match case {
                Case::Rounds => wear(&h, &mut owner, player).await,
                Case::Two => wear_two(&h, &mut owner, player).await,
                Case::Changes => change(&h, &mut owner, player, (admitted, ring)).await,
                Case::Crash => crash(&h, &mut owner, player).await,
                Case::Expiry => expire(&h, &mut owner, player).await,
            };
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

/// The stored time of the ring and how often it was written.
async fn stored_time(h: &Harness) -> TestResult<(i64, i64)> {
    let row: Option<(i64, i64)> = sqlx::query_as(
        "SELECT remaining_ms, state_revision::bigint FROM game_item_timed_states \
          WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(LIFE_RING.0).as_slice())
    .fetch_optional(&h.pool)
    .await?;
    Ok(row.unwrap_or((FULL_MS, 0)))
}

/// The last round of the saver, as a planned stop makes it.
async fn save(owner: &Owner<'_, '_, '_>) -> RunEnd {
    let stop = CancellationToken::new();
    stop.cancel();
    owner.run_list_saver(&stop).await
}

async fn wear(h: &Harness, owner: &mut Owner<'_, '_, '_>, player: Player) -> TestResult {
    let (actor, fence) = player;
    let session = fence.game_session_id;
    let command = UseCommand {
        game_session_id: session,
        command_id: 1,
        item_fence: Some(fence),
    };
    let equip = EquipmentMove::Equip {
        item: ItemKey::Instance(id(LIFE_RING.0)),
        to: EquipmentSlot::Ring,
    };
    assert_eq!(
        move_equipment(owner, actor, command, equip).await,
        EquipmentMoveResult::Committed
    );
    remember(owner, session).await?;
    assert!(
        owner
            .checkpoint_timed_equipment(actor, session, false)
            .await
    );

    let before = stored_time(h).await?;

    // Six seconds of wear are one entry. The database does not answer the opening of the list, and
    // the stop comes meanwhile. The wear is saved all the same.
    owner.clock_origin -= Duration::from_secs(6);
    let (end, lost) = with_single_stalled_commit_response(0, save(owner)).await;
    assert_eq!(end, RunEnd::Saved);
    assert!(lost, "the list was opened with a COMMIT");
    let (left, writes) = stored_time(h).await?;
    assert_eq!(writes, before.1 + 1, "one write for one round");
    let ran = before.0 - left;
    assert!((6_000..60_000).contains(&ran), "{ran} ms");
    Ok(())
}

/// A ring and boots lose their time together. Migration 0058 took one timed write in a transaction,
/// migration 5283 takes one for each item.
async fn wear_two(h: &Harness, owner: &mut Owner<'_, '_, '_>, player: Player) -> TestResult {
    let (actor, fence) = player;
    let session = fence.game_session_id;
    let worn = [
        (1, LIFE_RING.0, EquipmentSlot::Ring),
        (2, SOFT_BOOTS.0, EquipmentSlot::Feet),
    ];
    for (command_id, item, to) in worn {
        let item = ItemKey::Instance(id(item));
        assert_eq!(
            move_equipment(
                owner,
                actor,
                command(fence, command_id),
                EquipmentMove::Equip { item, to },
            )
            .await,
            EquipmentMoveResult::Committed
        );
    }
    remember(owner, session).await?;
    assert!(
        owner
            .checkpoint_timed_equipment(actor, session, false)
            .await
    );
    let count = "SELECT count(*) FROM game_item_timed_state_writes";
    let before: i64 = sqlx::query_scalar(count).fetch_one(&h.pool).await?;

    owner.clock_origin -= Duration::from_secs(6);
    // The first COMMIT opens the list.
    let (end, lost) = with_single_stalled_commit_response(1, save(owner)).await;
    assert_eq!(end, RunEnd::Saved);
    assert!(lost, "a save reached COMMIT");
    let after: i64 = sqlx::query_scalar(count).fetch_one(&h.pool).await?;
    assert_eq!(after, before + 2, "one write for each item");
    let together: i64 = sqlx::query_scalar(
        "SELECT count(DISTINCT item_instance_id) FROM game_item_timed_state_writes \
          WHERE created_xact_id = (SELECT created_xact_id FROM game_item_timed_state_writes \
                                    ORDER BY created_xact_id::text::numeric DESC LIMIT 1)",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(together, 2, "both in one transaction");
    assert_custody(&h.pool).await
}

/// The ring is put on, or taken off. `None`: its owner has to read and write the rows.
async fn move_ring(
    owner: &Owner<'_, '_, '_>,
    (actor, fence): Player,
    command_id: u64,
    on: bool,
) -> Option<LoopMoveResult> {
    let item = ItemKey::Instance(id(LIFE_RING.0));
    let request = if on {
        EquipmentMove::Equip {
            item,
            to: EquipmentSlot::Ring,
        }
    } else {
        EquipmentMove::Unequip {
            item,
            from: EquipmentSlot::Ring,
        }
    };
    owner
        .equip_carried_from_memory(actor, command(fence, command_id), request)
        .await
}

fn command(fence: CurrentCharacterItemFence, command_id: u64) -> UseCommand {
    UseCommand {
        game_session_id: fence.game_session_id,
        command_id,
        item_fence: Some(fence),
    }
}

/// One beat of the clock, and `seconds` of play after it.
async fn play(owner: &mut Owner<'_, '_, '_>, (actor, fence): Player, seconds: u64) -> TestResult {
    let session = fence.game_session_id;
    assert!(
        owner
            .checkpoint_timed_equipment(actor, session, false)
            .await
    );
    prove(owner).await?;
    owner.clock_origin -= Duration::from_secs(seconds);
    Ok(())
}

/// What memory says that the ring in the backpack has left.
fn left_in_memory(owner: &Owner<'_, '_, '_>, (_, fence): Player) -> TestResult<i64> {
    let facts = owner
        .states
        .owner_copies
        .wear_facts(fence.game_session_id, id(LIFE_RING.0))
        .ok_or("the ring was worn")?;
    Ok(i64::try_from(facts.time.ok_or("a ring with a time")?)?)
}

/// `before` less what `seconds` of play cost. A slow machine may take a little more.
fn assert_paid(before: i64, after: i64, seconds: i64) {
    let paid = before - after;
    assert!(
        (seconds * 1_000..seconds * 1_000 + 60_000).contains(&paid),
        "{paid} ms"
    );
}

async fn change(
    h: &Harness,
    owner: &mut Owner<'_, '_, '_>,
    player: Player,
    (admitted, ring): (AdmittedSession, Request),
) -> TestResult {
    let (actor, fence) = player;
    let done = Some(LoopMoveResult::Committed);
    let moved = Some(ItemMoveOutcome::Moved);
    remember(owner, fence.game_session_id).await?;

    // By hand.
    assert_eq!(move_ring(owner, player, 1, true).await, done);
    play(owner, player, 6).await?;
    assert_eq!(move_ring(owner, player, 2, false).await, done);
    let first = left_in_memory(owner, player)?;
    assert_paid(FULL_MS, first, 6);
    // In the backpack it loses nothing.
    play(owner, player, 30).await?;
    assert_eq!(left_in_memory(owner, player)?, first);
    // By hotkey. It goes on from what it had left.
    let press = pressed(owner, actor, command(fence, 3), ring, true, None).await;
    assert_eq!(press, moved);
    play(owner, player, 5).await?;
    let press = pressed(owner, actor, command(fence, 4), ring, true, None).await;
    assert_eq!(press, moved);
    let second = left_in_memory(owner, player)?;
    assert_paid(first, second, 5);

    // All of it is one save. The answer to its COMMIT is lost, and the repeat finds the moves.
    assert_eq!(
        (saved(h).await?, stored_time(h).await?.0),
        ((0, 1), FULL_MS)
    );
    // The first COMMIT opens the list.
    let (played, lost) = with_single_stalled_commit_response(1, save_in_play(owner)).await;
    played?;
    assert!(lost, "a save reached COMMIT");
    assert_eq!(saved(h).await?, (4, 5), "each move once");
    assert_eq!(stored_time(h).await?.0, second, "the time of memory");
    assert_eq!(stored(h, LIFE_RING.0).await?.slot, None);
    assert_custody(&h.pool).await?;
    refused_moments(h).await?;

    // The player leaves with a ring that nothing has stored yet.
    prove(owner).await?;
    assert_eq!(move_ring(owner, player, 5, true).await, done);
    play(owner, player, 7).await?;
    let stop = CancellationToken::new();
    let (end, reply) = tokio::join!(owner.run_list_saver(&stop), async {
        let reply = owner.logout_session(admitted).await;
        stop.cancel();
        reply
    });
    assert_eq!(end, RunEnd::Saved);
    assert_eq!(reply, LogoutReply::Result(LogoutResult::Accepted));
    let third = stored_time(h).await?.0;
    assert_paid(second, third, 7);
    assert_eq!(stored(h, LIFE_RING.0).await?.slot, Some(RING));
    let _ = relogin_request(h).await?;
    assert_eq!(stored_time(h).await?.0, third, "a login changes no time");
    Ok(())
}

/// The database takes a moment of the last day that is not before the last one it knows. An outage
/// may last longer than the sessions that it ends.
async fn refused_moments(h: &Harness) -> TestResult {
    let (now, last): (i64, i64) = sqlx::query_as(
        "SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint, max(moved_at_unix_ms) \
           FROM game_character_equipment_receipts",
    )
    .fetch_one(&h.pool)
    .await?;
    assert!(last <= now);
    // An allowed moment gets as far as the columns that this row leaves out.
    for (character, moment, refusal) in [
        (41, now + 60_000, "23514"),
        (41, last - 1, "23514"),
        (41, last, "23502"),
        // Nothing is recorded for this one.
        (99, now - 90_000_000, "23514"),
        (99, now - 600_000, "23502"),
    ] {
        let Err(error) = sqlx::query(
            "INSERT INTO game_character_equipment_receipts(character_id,moved_at_unix_ms) \
             VALUES (encode($1,'hex')::uuid,$2)",
        )
        .bind(id(character).as_slice())
        .bind(moment)
        .execute(&h.pool)
        .await
        else {
            return Err("a receipt with two columns".into());
        };
        let code = error.as_database_error().and_then(|error| error.code());
        assert_eq!(code.as_deref(), Some(refusal), "{moment} at {now}");
    }
    Ok(())
}

/// The process ends with a ring that was taken off and not saved. The next one finds it worn, with
/// the time of the last save.
async fn crash(h: &Harness, owner: &mut Owner<'_, '_, '_>, player: Player) -> TestResult {
    let (_, fence) = player;
    let session = fence.game_session_id;
    let done = Some(LoopMoveResult::Committed);
    remember(owner, session).await?;
    assert_eq!(move_ring(owner, player, 1, true).await, done);
    play(owner, player, 8).await?;
    save_in_play(owner).await?;
    prove(owner).await?;
    let left = stored_time(h).await?;
    assert_paid(FULL_MS, left.0, 8);

    play(owner, player, 5).await?;
    assert_eq!(move_ring(owner, player, 2, false).await, done);
    assert_paid(left.0, left_in_memory(owner, player)?, 5);
    restart(owner).await?;
    assert_eq!(save(owner).await, RunEnd::Saved);
    assert_eq!((saved(h).await?, stored_time(h).await?), ((1, 2), left));

    // The old session ends without its Channel, and the player logs in again.
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let current = store.current_session(session).await?;
    let released = store
        .release_logout_session(
            session,
            &crate::gameplay_transport::canonical_uuid(&id(40)),
            current.current_transport().ok_or("the transport")?,
        )
        .await?;
    assert!(matches!(released, ExpiredLossReleaseV1::Released { .. }));
    let _ = relogin_request(h).await?;
    assert_eq!(stored(h, LIFE_RING.0).await?.slot, Some(RING));
    assert_eq!(stored_time(h).await?, left);
    assert_custody(&h.pool).await
}

/// The time of the ring is over before the database knows that it is worn.
async fn expire(h: &Harness, owner: &mut Owner<'_, '_, '_>, player: Player) -> TestResult {
    let (actor, fence) = player;
    let session = fence.game_session_id;
    remember(owner, session).await?;
    assert_eq!(
        move_ring(owner, player, 1, true).await,
        Some(LoopMoveResult::Committed)
    );
    play(owner, player, 1_201).await?;
    // It cannot be saved from its end by taking it off, and it does not end before its save.
    assert_eq!(move_ring(owner, player, 2, false).await, None);
    play(owner, player, 0).await?;
    assert_eq!(stored(h, LIFE_RING.0).await?.ordinal, Some(LIFE_RING.2));

    assert_eq!(save(owner).await, RunEnd::Saved);
    owner
        .states
        .tutorial_sessions
        .take_inventory_changed(session);
    play(owner, player, 0).await?;
    assert!(
        owner
            .states
            .tutorial_sessions
            .take_inventory_changed(session),
        "the player sees that the ring is gone"
    );
    let lifecycle: i16 = sqlx::query_scalar(
        "SELECT lifecycle FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(LIFE_RING.0).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(lifecycle, 2, "the spent ring is gone");
    let worn = owner.worn_equipment(actor, session).await.ok_or("worn")?;
    assert!(worn.items.is_empty());
    assert_custody(&h.pool).await
}
