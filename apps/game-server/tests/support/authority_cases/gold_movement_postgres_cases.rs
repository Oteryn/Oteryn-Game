use crate::domain::CharacterRevision;
use crate::domain::charm::CharmKey;
use crate::domain::currency::Coin;
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::charm_state::CharmCommandOccurrence;
use crate::durability::item_fee_burn::{
    FeeBurnCause, FeeBurnOutcome, FeeBurnRequest, FeeChangeFacts, burn_fee_in_transaction,
};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_mint_audit::Type2Transaction;
use crate::durability::npc_trade::{
    NpcTradeCause, NpcTradeCoins, NpcTradeOutcome, NpcTradeRequest, NpcTradeSide,
};
use crate::item_transfer_postgres_cases::{
    BACKPACK, CHANNEL, CHARACTER, Harness, SESSION, STACKABLE, TestResult, WORLD, backpack_facts,
    command, configured_admin, debug, definition, facts, fence, id, runtime, to_backpack, to_slot,
};
use sqlx::{PgConnection, Postgres, Transaction, types::Uuid};

const ACCOUNT: u8 = 40;
const SWORD: &str = "fixture:npc.sword";
const OCCURRED_AT: i64 = 1_790_000_000_000;

fn run(
    name: &'static str,
    case: impl AsyncFnOnce(&Harness) -> TestResult + Send + 'static,
) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            (|| {
                runtime()?.block_on(async move {
                    let harness = Harness::create(admin, name).await?;
                    let result = case(&harness).await;
                    harness.cleanup().await?;
                    result
                })
            })()
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "gold movement scenario panicked")??;
    Ok(())
}

fn uuid(seed: u8) -> Uuid {
    Uuid::from_bytes(id(seed))
}

fn coin(coin: Coin) -> TypedDefinitionRef {
    definition("Item", coin.production_key())
}

async fn backpack_with_coins(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    denomination: Coin,
    quantity: u32,
) -> TestResult<([u8; 16], [u8; 16])> {
    let backpack = h.mint(authority, BACKPACK, 1).await?;
    h.committed(
        authority,
        to_slot(command(200)?, backpack, backpack_facts()),
    )
    .await?;
    let key = denomination.production_key();
    let cash = h
        .mint_definition(authority, coin(denomination), quantity)
        .await?;
    let mut cash_facts = facts(key, STACKABLE);
    cash_facts.weight = Some(10);
    h.committed(authority, to_backpack(command(201)?, cash, cash_facts))
        .await?;
    Ok((backpack, cash))
}

async fn seed(h: &Harness, script: String) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::raw_sql(sqlx::AssertSqlSafe(script))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

async fn seed_bank(h: &Harness, backpack: [u8; 16], amount: i64) -> TestResult {
    // Establish the prior deposit chain as fixture state. The debit uses the real writer.
    seed(h, format!(
        "INSERT INTO game_account_bank_operations(
           operation_occurrence_id, transaction_id, event_id, kind, request_binding,
           acting_character_id, account_id, world_id, channel_id, runtime_scope_ownership_generation,
           amount, outcome, occurred_at, envelope_sha256, committed_at, planned_platinum_item_instance_id,
           planned_gold_item_instance_id, backpack_item_instance_id)
         VALUES ('{occurrence}', '{operation}', '{event}', 1, sha256('seed'),
           '{character}', '{account}', '{world}', '{channel}', 1, {amount}, 0, 1,
           sha256('seed'), 1, '{platinum}', '{gold}', '{backpack}');
         INSERT INTO game_account_bank_entries(entry_id, transaction_id, account_id, world_id,
           kind, amount, balance_before, balance_after, acting_character_id)
         VALUES ('{entry}', '{operation}', '{account}', '{world}', 1, {amount}, 0, {amount}, '{character}');
         INSERT INTO game_account_bank_balances(account_id, world_id, balance, last_entry_id)
         VALUES ('{account}', '{world}', {amount}, '{entry}');",
        occurrence = uuid(101),
        operation = uuid(102),
        event = uuid(103),
        entry = uuid(104),
        platinum = uuid(105),
        gold = uuid(106),
        character = uuid(CHARACTER),
        account = uuid(ACCOUNT),
        world = uuid(WORLD),
        channel = uuid(CHANNEL),
        backpack = Uuid::from_bytes(backpack),
    ))
    .await
}

async fn bank_balance(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT balance::bigint FROM game_account_bank_balances WHERE account_id=$1 AND world_id=$2",
    )
    .bind(uuid(ACCOUNT))
    .bind(uuid(WORLD))
    .fetch_one(&h.pool)
    .await?)
}

type Movement = (String, String, Uuid, Uuid, Uuid, i64, i64);

async fn movements(conn: &mut PgConnection, operation: Uuid) -> TestResult<Vec<Movement>> {
    Ok(sqlx::query_as(
        "SELECT source, direction, world_id, account_id, character_id, total_gold_units, bank_debit_gold_units
         FROM game_gold_movements WHERE operation_id=$1 ORDER BY direction",
    )
    .bind(operation)
    .fetch_all(conn)
    .await?)
}

async fn runtime_transaction(h: &Harness) -> TestResult<Transaction<'static, Postgres>> {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
        .execute(&mut *tx)
        .await?;
    Ok(tx)
}

fn npc_trade(seed: u8, side: NpcTradeSide, price: u64) -> TestResult<NpcTradeRequest> {
    Ok(NpcTradeRequest {
        shopping_bag: None,
        include_equipped: false,
        fluid_subtype: None,
        full_charges: None,
        cause: NpcTradeCause {
            npc_key: "fixture:npc.trader".into(),
            catalogue_revision: 1,
            offer_index: 0,
            side,
            occurrence: id(seed),
        },
        command: command(u64::from(seed))?,
        quantity: 1,
        unit_price: price,
        offer_count: 1,
        item: facts(SWORD, STACKABLE),
        transaction_id: id(seed + 1),
        event_id: id(seed + 2),
        occurred_at_unix_ms: OCCURRED_AT,
        output_item_instance_ids: [id(seed + 3), id(seed + 4), id(seed + 5)],
        coins: NpcTradeCoins {
            gold: coin(Coin::Gold),
            platinum: coin(Coin::Platinum),
            crystal: coin(Coin::Crystal),
        },
        backpack: backpack_facts(),
    })
}

#[test]
fn npc_sale_and_purchase_write_one_ledger_row_each_with_cash_bank_split() -> TestResult {
    run("gold_npc", async |h| {
        sqlx::query("INSERT INTO game_type2_audit_activation VALUES (1, now())")
            .execute(&h.pool)
            .await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let (backpack, _) = backpack_with_coins(h, &authority, Coin::Gold, 10).await?;
        seed_bank(h, backpack, 100).await?;

        for (request, direction, total, bank_debit) in [
            (npc_trade(10, NpcTradeSide::Buy, 35)?, "SINK", 35, 25),
            (npc_trade(20, NpcTradeSide::Sell, 15)?, "SOURCE", 15, 0),
        ] {
            let operation = Uuid::from_bytes(request.transaction_id);
            let trade = h
                .root
                .commit_npc_trade(&authority, &h.node, fence()?, request.clone())
                .await
                .map_err(debug)?;
            assert!(matches!(trade, NpcTradeOutcome::Committed(_)));
            let replay = h
                .root
                .commit_npc_trade(&authority, &h.node, fence()?, request)
                .await
                .map_err(debug)?;
            assert!(matches!(replay, NpcTradeOutcome::AlreadyCommitted(_)));
            assert_eq!(
                movements(&mut *h.pool.acquire().await?, operation).await?,
                vec![(
                    "NPC_TRADE".into(),
                    direction.into(),
                    uuid(WORLD),
                    uuid(ACCOUNT),
                    uuid(CHARACTER),
                    total,
                    bank_debit,
                )]
            );
        }
        assert_eq!(bank_balance(h).await?, 75);
        Ok(())
    })
}

#[test]
fn fee_writer_appends_in_the_same_transaction_and_rollback_leaves_no_row() -> TestResult {
    run("gold_fee", async |h| {
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let (_, cash) = backpack_with_coins(h, &authority, Coin::Platinum, 1).await?;
        let item_fence = fence()?;
        let fee_fence = CurrentCharacterGameplayFence {
            character_id: item_fence.character_id,
            game_session_id: item_fence.game_session_id,
            connection_generation: item_fence.connection_generation,
            character_lease_generation: item_fence.character_lease_generation,
            runtime_scope: item_fence.runtime_scope,
            scope_ownership_generation: item_fence.scope_ownership_generation,
            expected_character_revision: CharacterRevision::new(
                h.character_revision().await?.parse()?,
            )
            .map_err(debug)?,
        };
        let request = FeeBurnRequest {
            cause: FeeBurnCause::CharmUnassign {
                charm: CharmKey::new("oteryn:charm.test").map_err(debug)?,
                occurrence: CharmCommandOccurrence::from_bytes(id(60)).map_err(debug)?,
            },
            fee_gold_units: 35,
            transaction_id: id(61),
            event_id: id(62),
            occurred_at_unix_ms: OCCURRED_AT,
            server_build_id: "gold-movement-test".into(),
            change: FeeChangeFacts {
                item_instance_ids: [id(63), id(64)],
                platinum: coin(Coin::Platinum),
                gold: coin(Coin::Gold),
                crystal: coin(Coin::Crystal),
                backpack: backpack_facts(),
            },
        };
        let mut tx = Type2Transaction::open(runtime_transaction(h).await?).await?;
        let result = burn_fee_in_transaction(&mut tx, &fee_fence, &request).await?;
        let FeeBurnOutcome::Burned(burn) = result else {
            return Err("expected a fresh fee burn".into());
        };
        assert_eq!(burn.change_gold_units, 65);
        assert_eq!(
            movements(&mut tx, uuid(61)).await?,
            vec![(
                "FEE".into(),
                "SINK".into(),
                uuid(WORLD),
                uuid(ACCOUNT),
                uuid(CHARACTER),
                35,
                0,
            )]
        );
        assert_eq!(h.count("game_gold_movements").await?, 0);
        tx.into_inner().rollback().await?;
        assert_eq!(h.count("game_gold_movements").await?, 0);
        assert_eq!(h.count("game_item_fee_burns").await?, 0);
        assert_eq!(h.item_state(cash).await?, (1, 1));
        Ok(())
    })
}

#[test]
fn market_fill_writes_both_ledger_sides_once_on_replay() -> TestResult {
    run("gold_market", async |h| {
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let backpack = h.mint(&authority, BACKPACK, 1).await?;
        seed_bank(h, backpack, 100).await?;
        let offer = uuid(70);
        let seller = uuid(71);
        let seller_account = uuid(72);
        let world = uuid(WORLD);
        // Start with an existing sell offer and its one escrowed item.
        seed(h, format!(
            "INSERT INTO game_character_account_guards VALUES ('{seller_account}');
             INSERT INTO game_character_roots VALUES ('{seller}', '{seller_account}', '{world}',
                1, 1, 'profile-1', 'ruleset-1', 'content-1', 'starter-1', 'Market Seller');
             INSERT INTO game_market_books VALUES ('{world}', '{SWORD}');
             INSERT INTO game_character_inbox_counters(character_id, market_reserved)
                VALUES ('{seller}', 1);
             INSERT INTO game_market_offers(offer_id, world_id, definition_key, definition_revision,
                side, account_id, character_id, piece_price, amount, remaining, created_at_us,
                expires_at_us, state, escrow_gold, held_credit_gold, inbox_reservation)
             SELECT '{offer}', '{world}', '{SWORD}', 'definition-r1', 2, '{seller_account}', '{seller}',
                25, 1, 1, us, us + 2592000000000, 1, 0, 0, 1
             FROM (SELECT floor(extract(epoch FROM clock_timestamp())*1000000)::bigint AS us) clock;
             INSERT INTO game_item_instances(item_instance_id, world_id, definition_family,
                definition_production_key, definition_revision_ref, quantity, lifecycle, minted_transaction_id)
             VALUES ('{item}', '{world}', 'Item', '{SWORD}', 'definition-r1', 1, 1, '{mint}');
             INSERT INTO game_item_market_escrow_locations VALUES ('{item}', '{world}', '{offer}', 1);",
            item = uuid(73),
            mint = uuid(74),
        ))
        .await?;

        let operation = uuid(75);
        for _ in 0..2 {
            let mut tx = runtime_transaction(h).await?;
            let result: Vec<u8> = sqlx::query_scalar(
                "SELECT game_market_write($1,$2,$3,1::numeric,1::numeric,76::numeric,
                   $4,2::smallint,$5,$6,'definition-r1',0::smallint,1,0::bigint,false,1,
                   sha256('gold-ledger-fill'),NULL)",
            )
            .bind(world)
            .bind(uuid(CHARACTER))
            .bind(uuid(SESSION))
            .bind(operation)
            .bind(offer)
            .bind(SWORD)
            .fetch_one(&mut *tx)
            .await?;
            assert_eq!(result, [&[1], offer.as_bytes().as_slice()].concat());
            tx.commit().await?;
        }
        assert_eq!(bank_balance(h).await?, 75);
        assert_eq!(
            movements(&mut *h.pool.acquire().await?, operation).await?,
            vec![
                (
                    "MARKET".into(),
                    "TRANSFER_IN".into(),
                    world,
                    seller_account,
                    seller,
                    25,
                    0
                ),
                (
                    "MARKET".into(),
                    "TRANSFER_OUT".into(),
                    world,
                    uuid(ACCOUNT),
                    uuid(CHARACTER),
                    25,
                    25
                ),
            ]
        );

        let mut export = h.pool.begin().await?;
        sqlx::query("SET LOCAL ROLE oteryn_game_control")
            .execute(&mut *export)
            .await?;
        let first: (String, i64) = sqlx::query_as(
            "SELECT occurred_at::text,id FROM game_gold_movement_export_page($1,NULL,NULL,1)",
        )
        .bind(world)
        .fetch_one(&mut *export)
        .await?;
        let remainder: Vec<(String, i64)> = sqlx::query_as(
            "SELECT occurred_at::text,id FROM game_gold_movement_export_page($1,$2::text::timestamptz,$3,10)",
        )
        .bind(world)
        .bind(&first.0)
        .bind(first.1)
        .fetch_all(&mut *export)
        .await?;
        assert_eq!(remainder.len(), 1);
        assert_eq!(remainder[0].0, first.0);
        assert!(remainder[0].1 > first.1);
        export.commit().await?;
        Ok(())
    })
}
