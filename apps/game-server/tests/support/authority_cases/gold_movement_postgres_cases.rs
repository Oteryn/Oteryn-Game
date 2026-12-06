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

async fn seed_sell_offer(
    h: &Harness,
    offer: Uuid,
    seller: Uuid,
    seller_account: Uuid,
) -> TestResult {
    let world = uuid(WORLD);
    // Start with an existing sell offer and its one escrowed item.
    seed(h, format!(
        "INSERT INTO game_character_account_guards VALUES ('{seller_account}');
         INSERT INTO game_character_roots VALUES ('{seller}', '{seller_account}', '{world}',
            1, 1, 'profile-1', 'ruleset-1', 'content-1', 'starter-1', 'Market Seller');
         INSERT INTO game_account_bank_balances(account_id, world_id, balance)
            VALUES ('{seller_account}', '{world}', 0);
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
    .await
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
        seed_sell_offer(h, offer, seller, seller_account).await?;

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

#[test]
fn gold_coverage_uses_clock_after_the_migration_message_starts() -> TestResult {
    use crate::item_transfer_postgres_cases::Database;
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            (|| -> TestResult {
                runtime()?.block_on(async {
                    let (database, mut conn) = Database::create_unmigrated(admin, "coverage_clock").await?;
                    let result = async {
                        oteryn_gameplay_durability::GAME_MIGRATOR.run_to(3618, &mut conn).await?;
                        let batch = concat!(
                            "BEGIN; CREATE TEMP TABLE coverage_probe AS SELECT clock_timestamp() AS before_install;",
                            include_str!("../../../migrations/3620_gold_movements.sql"),
                            "COMMIT;"
                        );
                        sqlx::raw_sql(batch).execute(&mut conn).await?;
                        let coverage: (i64, bool, i64) = sqlx::query_as(
                            "SELECT count(*), bool_and(c.coverage_start > p.before_install),
                                    count(DISTINCT c.coverage_start)
                             FROM game_gold_movement_coverage c CROSS JOIN coverage_probe p",
                        ).fetch_one(&mut conn).await?;
                        assert_eq!(coverage, (3, true, 1));
                        Ok::<_, Box<dyn std::error::Error>>(())
                    }.await;
                    drop(conn);
                    database.cleanup().await?;
                    result
                })
            })().map_err(|e| e.to_string())
        })?.join().map_err(|_| "coverage clock test panicked")??;
    Ok(())
}

async fn market_buy_offer(
    h: &Harness,
    operation: Uuid,
    offer: Uuid,
    cmd: i64,
    kind: i16,
    units: i32,
    price: i64,
) -> TestResult {
    let mut tx = runtime_transaction(h).await?;
    let result: Vec<u8> = sqlx::query_scalar(
        "SELECT game_market_write($1,$2,$3,1::numeric,1::numeric,$4::bigint::numeric,
            $5,$6,$7,$8,'definition-r1',1::smallint,$9,$10,false,1,sha256(uuid_send($5)),
            CASE WHEN $6=1 THEN decode('32240a10','hex') || uuid_send($7) ||
                decode('1210','hex') || uuid_send($5) END)",
    )
    .bind(uuid(WORLD))
    .bind(uuid(CHARACTER))
    .bind(uuid(SESSION))
    .bind(cmd)
    .bind(operation)
    .bind(kind)
    .bind(offer)
    .bind(SWORD)
    .bind(units)
    .bind(price)
    .fetch_one(&mut *tx)
    .await?;
    assert_eq!(result, [&[1], offer.as_bytes().as_slice()].concat());
    tx.commit().await?;
    Ok(())
}

#[test]
fn market_custody_records_placement_match_refund_cancel_expiry_and_release() -> TestResult {
    run("gold_market_custody", async |h| {
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let backpack = h.mint(&authority, BACKPACK, 1).await?;
        seed_bank(h, backpack, 200).await?;
        seed_sell_offer(h, uuid(70), uuid(71), uuid(72)).await?;

        let first = uuid(80);
        for _ in 0..2 {
            market_buy_offer(h, uuid(81), first, 1, 1, 2, 35).await?;
        }
        for _ in 0..2 {
            sqlx::query("SELECT game_market_match($1,$2)")
                .bind(uuid(WORLD))
                .bind(first)
                .execute(&h.pool)
                .await?;
        }
        market_buy_offer(h, uuid(82), first, 2, 3, 0, 0).await?;

        let second = uuid(83);
        market_buy_offer(h, uuid(84), second, 3, 1, 1, 20).await?;
        seed(
            h,
            format!(
                "UPDATE game_market_offers SET created_at_us=1, expires_at_us=2592000000001
            WHERE offer_id='{second}'"
            ),
        )
        .await?;
        sqlx::query(
            "SELECT game_market_write($1,NULL,NULL,NULL,NULL,NULL,$2,4::smallint,$3,
            NULL,NULL,NULL,NULL,NULL,NULL,NULL,sha256(uuid_send($3)),NULL)",
        )
        .bind(uuid(WORLD))
        .bind(uuid(85))
        .bind(second)
        .execute(&h.pool)
        .await?;

        // Start the release with an already-held buy credit, as after a capped return.
        let held = uuid(86);
        seed(
            h,
            format!(
            "INSERT INTO game_market_offers(offer_id,world_id,definition_key,definition_revision,
             side,account_id,character_id,piece_price,amount,remaining,created_at_us,expires_at_us,
             state,ended_as,escrow_gold,held_credit_gold,ended_at_us,end_sequence)
             VALUES('{held}','{world}','{SWORD}','definition-r1',1,'{account}','{character}',12,1,1,
             1,2592000000001,5,3,0,12,2,nextval('game_market_end_sequence'))",
            world=uuid(WORLD), account=uuid(ACCOUNT), character=uuid(CHARACTER),
        ),
        )
        .await?;
        for _ in 0..2 {
            sqlx::query("SELECT game_market_release($1,$2)")
                .bind(uuid(WORLD))
                .bind(held)
                .execute(&h.pool)
                .await?;
        }

        let ledger: Vec<(i16, String, String, i64, i64)> = sqlx::query_as(
            "SELECT s.kind,coalesce(to_jsonb(m)->>'movement_kind','VALUE') AS movement_kind,
                    m.direction,m.total_gold_units,m.bank_debit_gold_units
             FROM game_gold_movements m JOIN game_market_settlements s ON s.transaction_id=m.operation_id
             WHERE m.character_id=$1
             ORDER BY s.kind,movement_kind,m.total_gold_units",
        ).bind(uuid(CHARACTER)).fetch_all(&h.pool).await?;
        assert_eq!(
            ledger,
            vec![
                (1, "BANK_TO_ESCROW".into(), "TRANSFER_OUT".into(), 20, 20),
                (1, "BANK_TO_ESCROW".into(), "TRANSFER_OUT".into(), 70, 70),
                (1, "VALUE".into(), "SINK".into(), 20, 20),
                (1, "VALUE".into(), "SINK".into(), 20, 20),
                (3, "ESCROW_TO_BANK".into(), "TRANSFER_IN".into(), 35, 0),
                (4, "ESCROW_TO_BANK".into(), "TRANSFER_IN".into(), 20, 0),
                (5, "ESCROW_TO_BANK".into(), "TRANSFER_IN".into(), 10, 0),
                (5, "VALUE".into(), "TRANSFER_OUT".into(), 25, 0),
                (6, "HELD_TO_BANK".into(), "TRANSFER_IN".into(), 12, 0),
            ]
        );
        assert_eq!(bank_balance(h).await?, 147);
        Ok(())
    })
}

#[test]
fn capped_market_returns_record_escrow_to_held_credit() -> TestResult {
    run("gold_market_held", async |h| {
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let backpack = h.mint(&authority, BACKPACK, 1).await?;
        seed_bank(h, backpack, 200).await?;
        seed_sell_offer(h, uuid(70), uuid(71), uuid(72)).await?;
        let crossing = uuid(80);
        let cancel = uuid(83);
        market_buy_offer(h, uuid(81), crossing, 1, 1, 2, 35).await?;
        market_buy_offer(h, uuid(84), cancel, 2, 1, 1, 12).await?;

        // Simulate the bank reaching its current cap after both offers reserved funds.
        const CAP: i64 = 9_000_000_000_000_000;
        seed(h, format!(
            "UPDATE game_account_bank_balances SET balance={CAP} WHERE account_id='{account}' AND world_id='{world}'",
            account=uuid(ACCOUNT), world=uuid(WORLD),
        )).await?;
        sqlx::query("SELECT game_market_match($1,$2)")
            .bind(uuid(WORLD))
            .bind(crossing)
            .execute(&h.pool)
            .await?;
        market_buy_offer(h, uuid(82), cancel, 3, 3, 0, 0).await?;

        let ledger: Vec<(i16, String, String, i64, i64)> = sqlx::query_as(
            "SELECT s.kind,coalesce(to_jsonb(m)->>'movement_kind','VALUE') AS movement_kind,
                    m.direction,m.total_gold_units,m.bank_debit_gold_units
             FROM game_gold_movements m JOIN game_market_settlements s ON s.transaction_id=m.operation_id
             WHERE m.character_id=$1 AND s.kind IN (3,5)
             ORDER BY s.kind,movement_kind",
        ).bind(uuid(CHARACTER)).fetch_all(&h.pool).await?;
        assert_eq!(
            ledger,
            vec![
                (3, "ESCROW_TO_HELD".into(), "TRANSFER_IN".into(), 12, 0),
                (5, "ESCROW_TO_HELD".into(), "TRANSFER_IN".into(), 45, 0),
                (5, "VALUE".into(), "TRANSFER_OUT".into(), 25, 0),
            ]
        );
        assert_eq!(bank_balance(h).await?, CAP);
        Ok(())
    })
}

#[test]
fn gold_ledger_append_does_not_lock_live_account_or_character_rows() -> TestResult {
    run("gold_ledger_lock_order", async |h| {
        let mut closure = h.pool.begin().await?;
        sqlx::query(
            "SELECT account_id FROM game_character_account_guards WHERE account_id=$1 FOR UPDATE",
        )
        .bind(uuid(ACCOUNT))
        .fetch_one(&mut *closure)
        .await?;
        let mut writer = h.pool.begin().await?;
        sqlx::query("SET LOCAL lock_timeout = '100ms'")
            .execute(&mut *writer)
            .await?;
        sqlx::query(
            "SELECT character_id FROM game_character_roots WHERE character_id=$1 FOR UPDATE",
        )
        .bind(uuid(CHARACTER))
        .fetch_one(&mut *writer)
        .await?;
        sqlx::query(
            "INSERT INTO game_gold_movements(world_id,source,direction,operation_id,character_id,
                       account_id,total_gold_units,bank_debit_gold_units)
                     VALUES($1,'FEE','SINK',$2,$3,$4,15,0)",
        )
        .bind(uuid(WORLD))
        .bind(uuid(70))
        .bind(uuid(CHARACTER))
        .bind(uuid(ACCOUNT))
        .execute(&mut *writer)
        .await?;
        writer.rollback().await?;
        sqlx::query(
            "SELECT character_id FROM game_character_roots WHERE character_id=$1 FOR UPDATE",
        )
        .bind(uuid(CHARACTER))
        .fetch_one(&mut *closure)
        .await?;
        let mut next_writer = h.pool.begin().await?;
        sqlx::query("SET LOCAL lock_timeout = '100ms'")
            .execute(&mut *next_writer)
            .await?;
        sqlx::query(
            "INSERT INTO game_gold_movements(world_id,source,direction,operation_id,character_id,
                       account_id,total_gold_units,bank_debit_gold_units)
                     VALUES($1,'MARKET','TRANSFER_IN',$2,$3,$4,15,0)",
        )
        .bind(uuid(WORLD))
        .bind(uuid(71))
        .bind(uuid(CHARACTER))
        .bind(uuid(ACCOUNT))
        .execute(&mut *next_writer)
        .await?;
        next_writer.commit().await?;
        closure.rollback().await?;
        Ok(())
    })
}
