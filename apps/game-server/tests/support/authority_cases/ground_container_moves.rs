//! One item between an opened container on the Ground and the carried containers, both ways
//! (migrations 5343 and 5344).
use crate::corpse_transfer_postgres_cases::{
    SECOND_CHARACTER, SECOND_SESSION, command_of, equip_backpack, fence_of, seed_second_character,
};
use crate::durability::DurabilityRoot;
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::character_equipment::{
    assert_equipment_authority_in_transaction, initialize_equipment_in_transaction,
};
use crate::durability::item_loop_move::{
    LoopDestination, LoopGround, LoopMoveReceipt, LoopMoveRefusal, LoopMoveRequest,
};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::item_loop_postgres_cases::{
    BAG, CELL, COIN, Content, STONE, Stone, activate_and_initialize, carry, contents, ground,
    loop_move, moved, pickup, request, seed_nested, tree_size,
};
use crate::item_transfer_postgres_cases::{
    CHARACTER, Harness, SESSION, TestResult, command, configured_admin, debug, fence, id, join_two,
    runtime, uuid_text,
};

/// A cell beside the container on [`CELL`].
const BESIDE: [u8; 10] = [0, 0, 0, 6, 0, 0, 0, 5, 0, 7];

fn on_large_stack(run: fn(String) -> TestResult) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || run(admin).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "ground container test thread panicked")?
        .map_err(Into::into)
}

fn at(cell: [u8; 10]) -> LoopGround {
    LoopGround {
        spatial_position: cell.to_vec(),
        ..ground()
    }
}

async fn move_there(
    harness: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    n: u64,
    content: &Content,
    (request, slot): (LoopMoveRequest, Option<u32>),
    at: &LoopGround,
) -> TestResult<Result<LoopMoveReceipt, LoopMoveRefusal>> {
    let fence = fence()?;
    let permit = SpellLanePermit::of_fresh_scope(fence.runtime_scope)
        .await
        .map_err(debug)?;
    Ok(harness
        .root
        .commit_ground_container_item_loop_move(
            &permit,
            authority,
            &harness.node,
            (&fence, command(n)?),
            content,
            (request, slot, at),
        )
        .await
        .map_err(debug)?)
}

/// The contents of any container as (item, quantity), newest first.
async fn inside(harness: &Harness, container: [u8; 16]) -> TestResult<Vec<(String, i64)>> {
    Ok(sqlx::query_as(
        "SELECT n.item_instance_id::text, i.quantity FROM game_item_nested_entries n \
           JOIN game_item_instances i USING(item_instance_id) \
          WHERE n.parent_item_instance_id=encode($1,'hex')::uuid AND i.lifecycle=1 \
          ORDER BY n.placement_ordinal DESC",
    )
    .bind(container.as_slice())
    .fetch_all(&harness.pool)
    .await?)
}

#[test]
fn an_item_moves_out_of_and_into_a_bag_on_the_ground() -> TestResult {
    on_large_stack(|admin| {
        runtime()?.block_on(async move {
            let harness = Harness::create(admin, "ground_bag").await?;
            let seal = harness.recovery.seal_current().map_err(debug)?;
            let authority = harness
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let backpack = equip_backpack(&harness, &authority, fence()?, SESSION).await?;
            let bag = carry(&harness, &authority, 2, BAG, 1).await?;
            let coin = carry(&harness, &authority, 3, COIN, 50).await?;
            let stone = carry(&harness, &authority, 4, STONE, 1).await?;
            activate_and_initialize(&harness, &authority).await?;
            let light = Content(Stone::Light);
            let into_bag = |item| request(item, LoopDestination::Container(bag));
            moved(&harness, &authority, 10, &light, into_bag(coin)).await?;
            let drop_bag = request(bag, LoopDestination::Ground(ground()));
            moved(&harness, &authority, 11, &light, drop_bag).await?;

            // The carried writer alone never reaches into it.
            let refusal = loop_move(&harness, &authority, 12, &light, into_bag(stone)).await?;
            assert_eq!(refusal.err(), Some(LoopMoveRefusal::Stale));
            // Two cells away, and under other pins, nothing moves.
            let mut far = CELL;
            far[3] += 2;
            let out = || request(coin, LoopDestination::MainBackpack);
            let refusal =
                move_there(&harness, &authority, 13, &light, (out(), None), &at(far)).await?;
            assert_eq!(refusal.err(), Some(LoopMoveRefusal::Rejected));
            let old = LoopGround {
                content_revision: "content-0".into(),
                ..at(BESIDE)
            };
            let refusal = move_there(&harness, &authority, 14, &light, (out(), None), &old).await?;
            assert_eq!(refusal.err(), Some(LoopMoveRefusal::Stale));
            assert_eq!(inside(&harness, bag).await?, [(uuid_text(coin), 50)]);

            // Into the bag, behind the coins that were there first.
            let here = at(BESIDE);
            let put = (into_bag(stone), Some(1));
            let receipt = move_there(&harness, &authority, 15, &light, put.clone(), &here)
                .await?
                .map_err(debug)?;
            let replay = move_there(&harness, &authority, 15, &light, put, &here)
                .await?
                .map_err(debug)?;
            assert!(replay.replayed);
            assert_eq!(replay.transaction_id, receipt.transaction_id);
            assert_eq!(
                inside(&harness, bag).await?,
                [(uuid_text(coin), 50), (uuid_text(stone), 1)]
            );
            assert!(contents(&harness, &authority, backpack).await?.is_empty());

            // What comes out counts against the capacity of the Character.
            let stone_out = || (request(stone, LoopDestination::MainBackpack), None);
            let heavy = Content(Stone::Heavy);
            let refusal = move_there(&harness, &authority, 16, &heavy, stone_out(), &here).await?;
            assert_eq!(refusal.err(), Some(LoopMoveRefusal::Overweight));
            assert_eq!(inside(&harness, bag).await?.len(), 2);

            // A part of the stack, then the rest, which tops the part up again.
            let part = LoopMoveRequest {
                count: Some(20),
                ..out()
            };
            move_there(&harness, &authority, 18, &light, (part, None), &here)
                .await?
                .map_err(debug)?;
            let carried = contents(&harness, &authority, backpack).await?;
            let [(fresh, 20)] = carried[..] else {
                return Err(format!("expected the split stack, got {carried:?}").into());
            };
            assert_eq!(harness.item_state(coin).await?, (30, 1));
            move_there(&harness, &authority, 19, &light, (out(), None), &here)
                .await?
                .map_err(debug)?;
            assert_eq!(
                contents(&harness, &authority, backpack).await?,
                [(fresh, 50)]
            );
            assert_eq!(harness.item_state(coin).await?.1, 2);

            moved(&harness, &authority, 20, &light, pickup(bag, &CELL)).await?;
            assert_eq!(contents(&harness, &authority, bag).await?, [(stone, 1)]);
            drop(authority);
            drop(seal);
            harness.cleanup().await
        })
    })
}

#[test]
fn a_bag_on_the_ground_stops_at_500_items() -> TestResult {
    on_large_stack(|admin| {
        runtime()?.block_on(async move {
            let harness = Harness::create(admin, "ground_bag_ceiling").await?;
            let seal = harness.recovery.seal_current().map_err(debug)?;
            let authority = harness
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            equip_backpack(&harness, &authority, fence()?, SESSION).await?;
            let bag = carry(&harness, &authority, 2, BAG, 1).await?;
            let full = carry(&harness, &authority, 3, BAG, 1).await?;
            let free = carry(&harness, &authority, 4, BAG, 1).await?;
            let last = carry(&harness, &authority, 5, STONE, 1).await?;
            let over = carry(&harness, &authority, 6, STONE, 1).await?;
            let spare = carry(&harness, &authority, 7, BAG, 1).await?;
            activate_and_initialize(&harness, &authority).await?;
            let light = Content(Stone::Light);
            for (n, inner) in [(10, full), (11, free)] {
                let nest = request(inner, LoopDestination::Container(bag));
                moved(&harness, &authority, n, &light, nest).await?;
            }
            let drop_bag = request(bag, LoopDestination::Ground(ground()));
            moved(&harness, &authority, 12, &light, drop_bag).await?;
            // The three bags and these make 499.
            seed_nested(&harness, last, full, 496).await?;

            let here = at(BESIDE);
            let into = |item| (request(item, LoopDestination::Container(free)), None);
            move_there(&harness, &authority, 13, &light, into(last), &here)
                .await?
                .map_err(debug)?;
            let refusal = move_there(&harness, &authority, 14, &light, into(over), &here).await?;
            assert_eq!(refusal.err(), Some(LoopMoveRefusal::NoRoom));
            assert_eq!(inside(&harness, free).await?, [(uuid_text(last), 1)]);
            // Out of it the carried tree has the same ceiling.
            seed_nested(&harness, over, spare, 498).await?;
            let out = (request(last, LoopDestination::MainBackpack), None);
            let refusal = move_there(&harness, &authority, 15, &light, out, &here).await?;
            assert_eq!(refusal.err(), Some(LoopMoveRefusal::NoRoom));
            assert_eq!(inside(&harness, free).await?, [(uuid_text(last), 1)]);
            let drop_spare = request(spare, LoopDestination::Ground(at(BESIDE)));
            moved(&harness, &authority, 16, &light, drop_spare).await?;
            // What lies there can still be picked up whole by who carries nothing else.
            let drop_over = request(over, LoopDestination::Ground(at(BESIDE)));
            moved(&harness, &authority, 17, &light, drop_over).await?;
            moved(&harness, &authority, 18, &light, pickup(bag, &CELL)).await?;
            assert_eq!(tree_size(&harness).await?, 500);
            drop(authority);
            drop(seal);
            harness.cleanup().await
        })
    })
}

#[test]
fn a_child_and_its_bag_taken_at_once_stay_one_of_each() -> TestResult {
    on_large_stack(|admin| {
        runtime()?.block_on(async move {
            let harness = Harness::create(admin, "ground_bag_race").await?;
            seed_second_character(&harness.pool).await?;
            let second_root = DurabilityRoot::connect_test_runtime(&harness.database.url)?;
            assert!(second_root.maintain_ready_once().await?);
            let seal = harness.recovery.seal_current().map_err(debug)?;
            let authority = harness
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let second_authority = second_root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let other = fence_of(SECOND_CHARACTER, SECOND_SESSION)?;
            equip_backpack(&harness, &authority, fence()?, SESSION).await?;
            equip_backpack(&harness, &authority, other, SECOND_SESSION).await?;
            let bag = carry(&harness, &authority, 2, BAG, 1).await?;
            let first = carry(&harness, &authority, 3, STONE, 1).await?;
            let child = carry(&harness, &authority, 4, STONE, 1).await?;
            activate_and_initialize(&harness, &authority).await?;
            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
                .execute(&mut *tx)
                .await?;
            let equipment = assert_equipment_authority_in_transaction(
                &mut tx,
                &harness.root,
                &authority,
                &harness.node,
                &other,
                command_of(SECOND_SESSION, 90)?,
                [1; 32],
            )
            .await
            .map_err(debug)?;
            initialize_equipment_in_transaction(&mut tx, &equipment)
                .await
                .map_err(debug)?;
            tx.commit().await?;
            let light = Content(Stone::Light);
            for (n, item) in [(10, first), (11, child)] {
                let nest = request(item, LoopDestination::Container(bag));
                moved(&harness, &authority, n, &light, nest).await?;
            }
            let drop_bag = request(bag, LoopDestination::Ground(ground()));
            moved(&harness, &authority, 12, &light, drop_bag).await?;
            let here = at(BESIDE);
            let out = |item| (request(item, LoopDestination::MainBackpack), None);
            move_there(&harness, &authority, 13, &light, out(first), &here)
                .await?
                .map_err(debug)?;

            let permit = SpellLanePermit::of_fresh_scope(other.runtime_scope)
                .await
                .map_err(debug)?;
            let (taken, lifted) = join_two(
                move_there(&harness, &authority, 14, &light, out(child), &here),
                second_root.commit_item_loop_move(
                    &permit,
                    &second_authority,
                    &harness.node,
                    &other,
                    command_of(SECOND_SESSION, 10)?,
                    &light,
                    pickup(bag, &CELL),
                ),
            )
            .await;
            lifted.map_err(debug)?.map_err(debug)?;
            let owner = match taken? {
                Ok(_) => CHARACTER,
                Err(LoopMoveRefusal::Stale) => SECOND_CHARACTER,
                Err(other) => return Err(format!("unexpected refusal {other:?}").into()),
            };
            for (item, owner) in [(child, owner), (bag, SECOND_CHARACTER), (first, CHARACTER)] {
                let (places, holder): (i64, Option<String>) = sqlx::query_as(
                    "SELECT (SELECT count(*) FROM game_item_ground_locations WHERE item_instance_id=i.item) \
                          + (SELECT count(*) FROM game_item_container_entries WHERE item_instance_id=i.item) \
                          + (SELECT count(*) FROM game_item_nested_entries WHERE item_instance_id=i.item), \
                            (SELECT owner_character::text FROM game_item_loop_owner(i.item)) \
                       FROM (SELECT encode($1,'hex')::uuid AS item) i",
                )
                .bind(item.as_slice())
                .fetch_one(&harness.pool)
                .await?;
                assert_eq!((places, holder), (1, Some(uuid_text(id(owner)))));
                assert_eq!(harness.item_state(item).await?, (1, 1));
            }
            drop(permit);
            drop(second_authority);
            drop(authority);
            drop(seal);
            drop(second_root);
            harness.cleanup().await
        })
    })
}
