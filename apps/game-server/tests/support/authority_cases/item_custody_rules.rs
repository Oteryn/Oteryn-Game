//! Who may take from a corpse and drag it, how many items a Character carries, and which stacks
//! merge on a pickup and as loot (migrations 5336 and 5337), and where a depot
//! withdrawal goes.
use crate::corpse_transfer_postgres_cases::{
    OTHER_TOP, equip_backpack, in_corpse, mint_corpse, put_loot, put_loot_of, set_materialized_ago,
    take,
};
use crate::domain::premium::PremiumGate;
use crate::durability::item_loop_move::{
    DepotMove, LoopDestination, LoopMoveRefusal, LoopMoveRequest,
};
use crate::durability::item_transfer::{
    ItemTransferError, ItemTransferOutcome, ItemTransferRefusal,
};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::item_loop_postgres_cases::{
    BAG, CELL, COIN, Content, STONE, Stone, activate_and_initialize, carry, contents, ground,
    loop_move, moved, pickup, request, seed_nested, tree_size,
};
use crate::item_transfer_postgres_cases::{
    CHANNEL, CHARACTER, Harness, SESSION, STACKABLE, TestResult, WORLD, command, configured_admin,
    debug, facts, fence, id, refused, runtime, to_backpack,
};

const PARTY: u8 = 201;

/// Write past the runtime guards: the killer of these cases has no Character of its own.
async fn seed(harness: &Harness, statement: &'static str, ids: [[u8; 16]; 3]) -> TestResult {
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    let mut query = sqlx::query(statement);
    for id in &ids {
        query = query.bind(id.as_slice());
    }
    query.execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn join_party(harness: &Harness) -> TestResult {
    seed(
        harness,
        "INSERT INTO game_parties(party_id,world_id,leader_character_id,revision,next_seq) \
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,3)",
        [id(PARTY), id(WORLD), id(OTHER_TOP)],
    )
    .await?;
    seed(
        harness,
        "INSERT INTO game_party_members(party_id,character_id,seq,presence_state) \
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,2), \
               (encode($1,'hex')::uuid,encode($3,'hex')::uuid,2,2)",
        [id(PARTY), id(OTHER_TOP), id(CHARACTER)],
    )
    .await
}

#[test]
fn a_fresh_corpse_is_open_to_the_party_of_its_killer_only() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let harness = Harness::create(admin, "corpse_party").await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        equip_backpack(&harness, &authority, fence()?, SESSION).await?;
        let corpse = mint_corpse(&harness, &authority, 1000, id(OTHER_TOP)).await?;
        let entry = put_loot(&harness, corpse, 1000, 1, 100).await?;
        set_materialized_ago(&harness, corpse, 0).await?;
        refused(
            harness
                .transfer(&authority, fence()?, take(SESSION, 2, entry)?)
                .await,
            ItemTransferRefusal::CorpseExclusiveWindow,
        )?;

        activate_and_initialize(&harness, &authority).await?;
        let cell: Vec<u8> = sqlx::query_scalar(
            "SELECT spatial_position FROM game_item_ground_locations \
              WHERE item_instance_id=encode($1,'hex')::uuid",
        )
        .bind(corpse.as_slice())
        .fetch_one(&harness.pool)
        .await?;
        let drag = || LoopMoveRequest {
            pickup_cell: Some(cell.clone()),
            ..request(corpse, LoopDestination::Ground(ground()))
        };
        let light = Content(Stone::Light);
        set_materialized_ago(&harness, corpse, 0).await?;
        assert_eq!(
            loop_move(&harness, &authority, 10, &light, drag())
                .await?
                .err(),
            Some(LoopMoveRefusal::Rejected)
        );

        // The fixture corpse has no drag rule, so a member is told that instead.
        join_party(&harness).await?;
        set_materialized_ago(&harness, corpse, 0).await?;
        assert_ne!(
            loop_move(&harness, &authority, 11, &light, drag())
                .await?
                .err(),
            Some(LoopMoveRefusal::Rejected)
        );
        set_materialized_ago(&harness, corpse, 0).await?;
        let outcome = harness
            .transfer(&authority, fence()?, take(SESSION, 12, entry)?)
            .await
            .map_err(debug)?;
        assert!(matches!(outcome, ItemTransferOutcome::Committed(_)));
        assert!(!in_corpse(&harness, entry).await?);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

#[test]
fn corpse_loot_stops_at_500_carried_items() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let harness = Harness::create(admin, "corpse_ceiling").await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        equip_backpack(&harness, &authority, fence()?, SESSION).await?;
        let bag = carry(&harness, &authority, 2, BAG, 1).await?;
        let stone = harness.mint(&authority, STONE, 1).await?;
        seed_nested(&harness, stone, bag, 498).await?;
        let corpse = mint_corpse(&harness, &authority, 1000, id(CHARACTER)).await?;
        let last = put_loot(&harness, corpse, 1000, 1, 100).await?;
        let over = put_loot(&harness, corpse, 1000, 2, 104).await?;

        let outcome = harness
            .transfer(&authority, fence()?, take(SESSION, 3, last)?)
            .await
            .map_err(debug)?;
        assert!(matches!(outcome, ItemTransferOutcome::Committed(_)));
        assert_eq!(tree_size(&harness).await?, 500);
        let outcome = harness
            .transfer(&authority, fence()?, take(SESSION, 4, over)?)
            .await;
        assert!(
            matches!(outcome, Err(ItemTransferError::CapacityExceeded)),
            "{outcome:?}"
        );
        assert!(in_corpse(&harness, over).await?);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

#[test]
fn a_pickup_does_not_merge_into_a_bound_stack() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let harness = Harness::create(admin, "pickup_binding").await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let backpack = equip_backpack(&harness, &authority, fence()?, SESSION).await?;
        let coin = carry(&harness, &authority, 2, COIN, 50).await?;
        activate_and_initialize(&harness, &authority).await?;
        let light = Content(Stone::Light);
        let split = LoopMoveRequest {
            count: Some(10),
            ..request(coin, LoopDestination::Ground(ground()))
        };
        moved(&harness, &authority, 10, &light, split).await?;
        let part: Vec<u8> = sqlx::query_scalar(
            "SELECT uuid_send(item_instance_id) FROM game_item_ground_locations \
              WHERE spatial_position=$1 AND channel_id=encode($2,'hex')::uuid",
        )
        .bind(CELL.as_slice())
        .bind(id(CHANNEL).as_slice())
        .fetch_one(&harness.pool)
        .await?;
        let part = <[u8; 16]>::try_from(part.as_slice())?;
        seed(
            &harness,
            "INSERT INTO game_item_bindings(item_instance_id,world_id,character_id,cause) \
             VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,'DAILY_REWARD')",
            [coin, id(WORLD), id(CHARACTER)],
        )
        .await?;

        moved(&harness, &authority, 11, &light, pickup(part, &CELL)).await?;
        assert_eq!(
            contents(&harness, &authority, backpack).await?,
            vec![(part, 10), (coin, 40)]
        );
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

#[test]
fn corpse_loot_does_not_merge_into_a_bound_stack() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let harness = Harness::create(admin, "loot_binding").await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let backpack = equip_backpack(&harness, &authority, fence()?, SESSION).await?;
        let coin = carry(&harness, &authority, 2, COIN, 50).await?;
        seed(
            &harness,
            "INSERT INTO game_item_bindings(item_instance_id,world_id,character_id,cause) \
             VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,'DAILY_REWARD')",
            [coin, id(WORLD), id(CHARACTER)],
        )
        .await?;
        let corpse = mint_corpse(&harness, &authority, 1000, id(CHARACTER)).await?;
        let loot = facts(COIN, STACKABLE);
        let first = put_loot_of(&harness, &loot.definition, corpse, 1000, 1, 100).await?;
        let second = put_loot_of(&harness, &loot.definition, corpse, 1000, 2, 104).await?;
        for (n, entry) in [(3, first), (4, second)] {
            let outcome = harness
                .transfer(
                    &authority,
                    fence()?,
                    to_backpack(command(n)?, entry, loot.clone()),
                )
                .await
                .map_err(debug)?;
            assert!(matches!(outcome, ItemTransferOutcome::Committed(_)));
        }
        activate_and_initialize(&harness, &authority).await?;
        // The second coin joins the first one, which nobody is bound to either.
        assert_eq!(
            contents(&harness, &authority, backpack).await?,
            vec![(first, 2), (coin, 50)]
        );
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

#[test]
fn a_premium_depot_withdrawal_goes_where_obtain_says() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let harness = Harness::create(admin, "depot_obtain").await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        equip_backpack(&harness, &authority, fence()?, SESSION).await?;
        let bag = carry(&harness, &authority, 2, BAG, 1).await?;
        let stone = carry(&harness, &authority, 3, STONE, 1).await?;
        activate_and_initialize(&harness, &authority).await?;
        seed(
            &harness,
            "INSERT INTO game_character_quick_loot_obtain(character_id,category,container_id,gold_pouch) \
             SELECT encode($1,'hex')::uuid,-1,encode($2,'hex')::uuid,false WHERE $3::bytea IS NOT NULL",
            [id(CHARACTER), bag, stone],
        )
        .await?;
        let fence = fence()?;
        let permit = SpellLanePermit::of_fresh_scope(fence.runtime_scope)
            .await
            .map_err(debug)?;
        // Obtain is a Premium feature: without it the item goes to the main backpack.
        for (premium, first, inside) in [(false, 10, 0), (true, 12, 1)] {
            for deposit in [true, false] {
                let access = DepotMove {
                    town: 1,
                    box_number: 1,
                    deposit,
                    request_digest: [u8::from(deposit); 32],
                    premium: PremiumGate::from_fence_read(premium),
                };
                let moved = harness
                    .root
                    .commit_depot_move(
                        &permit,
                        &authority,
                        &harness.node,
                        &fence,
                        command(first + u64::from(!deposit))?,
                        &Content(Stone::Light),
                        access,
                        stone,
                    )
                    .await
                    .map_err(debug)?;
                assert!(moved.is_ok(), "{moved:?}");
            }
            assert_eq!(contents(&harness, &authority, bag).await?.len(), inside);
        }
        drop(permit);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}
