//! An NPC sale takes the item out of every bag inside the main backpack, in display order
//! (Crystal 201189f8 npc.cpp `onPlayerSellItem`, player.cpp `getInventoryItemsFromId`).

use super::npc_trade_postgres_cases::{
    REVISION, SWORD, commit, committed, equip, stackable, trade,
};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::item_fee_burn::test_support::{hex, item, uuid};
use crate::durability::npc_trade::{
    CommittedNpcTrade, NpcTradeError, NpcTradeLineKind, NpcTradeOutcome, NpcTradeRequest,
    NpcTradeSide,
};
use crate::item_transfer_postgres_cases::{
    CHARACTER, Harness, TestResult, WORLD, configured_admin, debug, fence, id, runtime,
};

const BAG: &str = "fixture:npc.bag";
const SHIELD: &str = "fixture:npc.shield";
/// The backpack holds bag 150 at 3 and the inner bag 160 lies in it at 1.
const OUTER: u8 = 150;
const INNER: u8 = 160;
/// Sword 170 in the outer bag, sword 180 in the inner one, sword 190 in the backpack itself.
const IN_OUTER: u8 = 170;
const IN_INNER: u8 = 180;
const DIRECT: u8 = 190;
/// Another character's backpack and the bag inside it.
const STRANGER: u8 = 90;
const STRANGER_BACKPACK: u8 = 91;
const STRANGER_BAG: u8 = 93;

fn on_a_large_stack(
    tag: &'static str,
    case: impl AsyncFnOnce(&Harness) -> TestResult + Send + 'static,
) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            runtime()
                .and_then(|runtime| {
                    runtime.block_on(async {
                        let harness = Harness::create(admin, tag).await?;
                        let result = case(&harness).await;
                        harness.cleanup().await?;
                        result
                    })
                })
                .map_err(|error| error.to_string())
        })?
        .join()
        .unwrap_or_else(|failure| std::panic::resume_unwind(failure))
        .map_err(Into::into)
}

/// Places rows as earlier item moves would have left them.
pub(super) async fn seed(pool: &sqlx::PgPool, statements: String) -> TestResult {
    let mut tx = pool.begin().await?;
    sqlx::raw_sql("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::raw_sql(sqlx::AssertSqlSafe(statements))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

pub(super) fn in_backpack(character: u8, backpack: [u8; 16], item: u8, ordinal: u64) -> String {
    format!(
        "INSERT INTO game_item_container_entries(item_instance_id,world_id,character_id, \
           parent_item_instance_id,placement_ordinal,placed_transaction_id) \
         VALUES({},{},{},'{}'::uuid,{ordinal},uuidv7());",
        uuid(item),
        uuid(WORLD),
        uuid(character),
        hex(&backpack),
    )
}

pub(super) fn in_bag(bag: u8, item: u8, ordinal: u64) -> String {
    format!(
        "INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id, \
           placement_ordinal,placed_transaction_id) VALUES({},{},{},{ordinal},uuidv7());",
        uuid(item),
        uuid(WORLD),
        uuid(bag),
    )
}

/// Every item row with its place, so that a refused command can be shown to change nothing.
pub(super) async fn stock(pool: &sqlx::PgPool) -> TestResult<serde_json::Value> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(jsonb_agg(jsonb_build_array(to_jsonb(i), to_jsonb(e), to_jsonb(n)) \
                                   ORDER BY i.item_instance_id), '[]') \
           FROM game_item_instances i \
           LEFT JOIN game_item_container_entries e USING (item_instance_id) \
           LEFT JOIN game_item_nested_entries n USING (item_instance_id)",
    )
    .fetch_one(pool)
    .await?)
}

/// Triggers of one table fire in the order of their names: this one before every guard.
pub(super) const FIRST_FORGE: &str = "aaa_nested_source_forge";

/// Lets a trigger rewrite the row that the server inserts.
pub(super) async fn forge(
    pool: &sqlx::PgPool,
    table: &str,
    trigger: &str,
    body: &str,
) -> TestResult {
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "CREATE OR REPLACE FUNCTION nested_source_forge() RETURNS trigger LANGUAGE plpgsql \
           SECURITY DEFINER SET search_path FROM CURRENT AS $forge$ BEGIN {body} RETURN NEW; END $forge$; \
         DROP TRIGGER IF EXISTS {trigger} ON {table}; \
         CREATE TRIGGER {trigger} BEFORE INSERT ON {table} \
           FOR EACH ROW EXECUTE FUNCTION nested_source_forge();"
    )))
    .execute(pool)
    .await?;
    Ok(())
}

pub(super) async fn stop_forging(pool: &sqlx::PgPool, table: &str, trigger: &str) -> TestResult {
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "DROP TRIGGER {trigger} ON {table}"
    )))
    .execute(pool)
    .await?;
    Ok(())
}

/// A trigger body that gives the item a state which no plain stack has.
pub(super) fn with_state(insert: &str) -> String {
    format!(
        "PERFORM set_config('session_replication_role','replica',true); {insert} \
         PERFORM set_config('session_replication_role','origin',true);"
    )
}

/// Runs `change` on `item` in a second transaction that a command is made to wait for: the
/// command has read its sources, and gets their row locks only after the change committed.
pub(super) async fn change_under_the_lock<T>(
    pool: &sqlx::PgPool,
    item: u8,
    change: String,
    command: impl Future<Output = T>,
) -> TestResult<T> {
    let mut other = pool.begin().await?;
    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *other)
        .await?;
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "SET LOCAL session_replication_role = replica; \
         SELECT 1 FROM game_item_instances WHERE item_instance_id = {} FOR UPDATE; {change}",
        uuid(item)
    )))
    .execute(&mut *other)
    .await?;
    let release = async move {
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            loop {
                let waiting: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM pg_stat_activity \
                      WHERE datname = current_database() AND $1 = ANY(pg_blocking_pids(pid)))",
                )
                .bind(pid)
                .fetch_one(pool)
                .await?;
                if waiting {
                    return Ok::<_, sqlx::Error>(());
                }
                tokio::task::yield_now().await;
            }
        })
        .await??;
        other.commit().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (outcome, released) = tokio::join!(command, release);
    released?;
    Ok(outcome)
}

fn bags(backpack: [u8; 16]) -> String {
    [
        item(OUTER, BAG, REVISION, 1),
        item(INNER, BAG, REVISION, 1),
        in_backpack(CHARACTER, backpack, OUTER, 3),
        in_bag(OUTER, INNER, 1),
    ]
    .concat()
}

/// Display order: the outer bag at 3 shows its sword at 2, then the inner bag at 1 with its
/// sword at 4; the direct sword at 2 comes last.
fn swords(backpack: [u8; 16], outer: u32, inner: u32, direct: u32) -> String {
    [
        bags(backpack),
        item(IN_OUTER, SWORD, REVISION, outer),
        in_bag(OUTER, IN_OUTER, 2),
        item(IN_INNER, SWORD, REVISION, inner),
        in_bag(INNER, IN_INNER, 4),
        item(DIRECT, SWORD, REVISION, direct),
        in_backpack(CHARACTER, backpack, DIRECT, 2),
    ]
    .concat()
}

/// A stranger whose bag holds 50 swords.
fn stranger() -> String {
    let sword = STRANGER_BAG + 2;
    [
        item(STRANGER_BACKPACK, BAG, REVISION, 1),
        item(STRANGER_BAG, BAG, REVISION, 1),
        item(sword, SWORD, REVISION, 50),
        format!(
            "INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id, \
               placed_transaction_id) VALUES({},{},{},uuidv7());",
            uuid(STRANGER),
            uuid(STRANGER_BACKPACK),
            uuid(WORLD)
        ),
        in_backpack(STRANGER, id(STRANGER_BACKPACK), STRANGER_BAG, 1),
        in_bag(STRANGER_BAG, sword, 1),
    ]
    .concat()
}

type Burn = (u8, Option<u8>, u64, u32, u32);

/// The sold stacks as the receipt and the database name them: item, bag, ordinal, before, after.
async fn burns(harness: &Harness, trade: &CommittedNpcTrade) -> TestResult<Vec<Burn>> {
    let bags: Vec<Option<Vec<u8>>> = sqlx::query_scalar(
        "SELECT decode(replace(source_parent_item_instance_id::text,'-',''),'hex') \
           FROM game_npc_trade_lines \
          WHERE transaction_id = encode($1,'hex')::uuid AND line_kind = 3 ORDER BY line_ordinal",
    )
    .bind(trade.transaction_id.as_slice())
    .fetch_all(&harness.pool)
    .await?;
    let lines: Vec<_> = trade
        .lines
        .iter()
        .filter(|line| line.kind == NpcTradeLineKind::ItemBurn)
        .collect();
    assert_eq!(lines.len(), bags.len());
    Ok(lines
        .iter()
        .zip(bags)
        .map(|(line, bag)| {
            (
                line.item_instance_id[0],
                bag.map(|bag| bag[0]),
                line.placement_ordinal,
                line.quantity_before,
                line.quantity_after,
            )
        })
        .collect())
}

async fn sell_all(
    harness: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    seed: u8,
) -> TestResult<Result<NpcTradeOutcome, NpcTradeError>> {
    Ok(harness
        .root
        .commit_npc_sell_all(
            authority,
            &harness.node,
            fence()?,
            trade(seed, NpcTradeSide::Sell, 1, 4)?,
        )
        .await)
}

fn fresh(outcome: Result<NpcTradeOutcome, NpcTradeError>) -> TestResult<CommittedNpcTrade> {
    match outcome.map_err(debug)? {
        NpcTradeOutcome::Committed(trade) => Ok(trade),
        other => Err(format!("expected a fresh commit, got {other:?}").into()),
    }
}

#[test]
fn a_sale_takes_whole_partial_and_split_stacks_out_of_bags_once() -> TestResult {
    on_a_large_stack("nestedsale", async |h: &Harness| {
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let backpack = equip(h, &authority).await?;
        seed(&h.pool, swords(backpack, 10, 100, 5)).await?;

        // The whole stack of the outer bag, then a part of the one in the inner bag.
        let sold = committed(h, &authority, trade(10, NpcTradeSide::Sell, 10, 1)?).await?;
        assert_eq!(burns(h, &sold).await?, [(IN_OUTER, Some(OUTER), 2, 10, 0)]);
        assert_eq!(sold.total_gold_units, 10);
        assert_eq!(h.item_state(id(IN_OUTER)).await?, (0, 2));
        let sold = committed(h, &authority, trade(20, NpcTradeSide::Sell, 97, 1)?).await?;
        assert_eq!(burns(h, &sold).await?, [(IN_INNER, Some(INNER), 4, 100, 3)]);
        assert_eq!(h.item_state(id(IN_INNER)).await?, (3, 1));

        // Seven units of 3 in the bag and 5 in the backpack: no stack holds them alone.
        let split = trade(30, NpcTradeSide::Sell, 7, 1)?;
        let sold = committed(h, &authority, split.clone()).await?;
        assert_eq!(
            burns(h, &sold).await?,
            [(IN_INNER, Some(INNER), 4, 3, 0), (DIRECT, None, 2, 5, 1)]
        );
        // Only the inner bag is left in a bag.
        assert_eq!(h.count("game_item_nested_entries").await?, 1);

        // The same command again returns the first result and takes nothing.
        let before = stock(&h.pool).await?;
        match commit(h, &authority, split).await.map_err(debug)? {
            NpcTradeOutcome::AlreadyCommitted(again) => assert_eq!(again, sold),
            other => return Err(format!("expected the retained result, got {other:?}").into()),
        }
        // One unit is left, so two are refused and nothing is taken.
        match commit(h, &authority, trade(40, NpcTradeSide::Sell, 2, 1)?).await {
            Err(NpcTradeError::ItemNotFound) => {}
            other => return Err(format!("expected ItemNotFound, got {other:?}").into()),
        }
        assert_eq!(stock(&h.pool).await?, before);
        assert_eq!(h.count("game_npc_trades").await?, 3);
        Ok(())
    })
}

#[test]
fn sell_all_empties_the_bags_and_leaves_a_forged_item() -> TestResult {
    on_a_large_stack("nestedsellall", async |h: &Harness| {
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let backpack = equip(h, &authority).await?;
        let tiered = 200;
        seed(
            &h.pool,
            [
                swords(backpack, 10, 100, 5),
                item(tiered, SWORD, REVISION, 1),
                in_bag(OUTER, tiered, 9),
                format!("INSERT INTO game_item_tiers VALUES({},1);", uuid(tiered)),
            ]
            .concat(),
        )
        .await?;
        let sold = fresh(sell_all(h, &authority, 10).await?)?;
        assert_eq!(
            burns(h, &sold).await?,
            [
                (IN_OUTER, Some(OUTER), 2, 10, 0),
                (IN_INNER, Some(INNER), 4, 100, 0),
                (DIRECT, None, 2, 5, 0),
            ]
        );
        assert_eq!(sold.total_gold_units, 115 * 4);
        assert_eq!(h.item_state(id(tiered)).await?, (1, 1));
        let before = stock(&h.pool).await?;
        assert!(matches!(
            sell_all(h, &authority, 20).await?,
            Err(NpcTradeError::ItemNotFound)
        ));
        assert_eq!(stock(&h.pool).await?, before);
        Ok(())
    })
}

#[test]
fn sell_all_takes_twenty_stacks_and_then_the_rest() -> TestResult {
    on_a_large_stack("nestedtwenty", async |h: &Harness| {
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let backpack = equip(h, &authority).await?;
        let mut rows = bags(backpack);
        for step in 0_u8..22 {
            rows.push_str(&item(200 + step, SWORD, REVISION, 1));
            rows.push_str(&in_bag(OUTER, 200 + step, 10 + u64::from(step)));
        }
        seed(&h.pool, rows).await?;
        let sold = burns(h, &fresh(sell_all(h, &authority, 10).await?)?).await?;
        assert_eq!(
            sold,
            (2_u8..22)
                .rev()
                .map(|step| (200 + step, Some(OUTER), 10 + u64::from(step), 1, 0))
                .collect::<Vec<_>>()
        );
        let sold = burns(h, &fresh(sell_all(h, &authority, 20).await?)?).await?;
        assert_eq!(
            sold,
            [(201, Some(OUTER), 11, 1, 0), (200, Some(OUTER), 10, 1, 0)]
        );
        Ok(())
    })
}

#[test]
fn a_bag_of_another_character_is_no_source() -> TestResult {
    on_a_large_stack("nestedstranger", async |h: &Harness| {
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let backpack = equip(h, &authority).await?;
        seed(&h.pool, bags(backpack) + &stranger()).await?;
        let before = stock(&h.pool).await?;
        let single = commit(h, &authority, trade(10, NpcTradeSide::Sell, 1, 1)?).await;
        assert!(
            matches!(single, Err(NpcTradeError::ItemNotFound)),
            "{single:?}"
        );
        let all = sell_all(h, &authority, 20).await?;
        assert!(matches!(all, Err(NpcTradeError::ItemNotFound)), "{all:?}");
        assert_eq!(stock(&h.pool).await?, before);
        Ok(())
    })
}

/// The guards refuse each false source, whatever wrote it. Every request is the valid one of
/// the end of the case, so only the forged row can be the reason.
#[test]
fn the_database_refuses_a_false_source_of_a_sale() -> TestResult {
    on_a_large_stack("nestedforged", async |h: &Harness| {
        const LINES: &str = "game_npc_trade_lines";
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let backpack = equip(h, &authority).await?;
        let shield = 200;
        seed(
            &h.pool,
            [
                bags(backpack),
                item(IN_OUTER, SWORD, REVISION, 10),
                in_bag(OUTER, IN_OUTER, 2),
                item(shield, SHIELD, REVISION, 10),
                in_backpack(CHARACTER, backpack, shield, 2),
                stranger(),
            ]
            .concat(),
        )
        .await?;
        let before = stock(&h.pool).await?;
        let from = |bag: String| format!("NEW.source_parent_item_instance_id := {bag};");
        let backpack = format!("'{}'::uuid", hex(&backpack));
        let nested = [
            ("a bag of a stranger", from(uuid(STRANGER_BAG))),
            ("another own bag", from(uuid(INNER))),
            ("the backpack as a bag", from(backpack.clone())),
            ("no bag", from("NULL".into())),
            (
                "another place in the bag",
                "NEW.placement_ordinal := NEW.placement_ordinal + 1;".into(),
            ),
            (
                "a forged item",
                with_state("INSERT INTO game_item_tiers VALUES(NEW.item_instance_id,1);"),
            ),
            (
                "an imbued item",
                with_state(
                    "INSERT INTO game_item_imbuements VALUES(NEW.item_instance_id,0,1,'k','r',1, \
                       1000,uuidv7(),uuidv7());",
                ),
            ),
            (
                "used charges",
                with_state(
                    "INSERT INTO game_item_timed_states(item_instance_id,charges,state_revision) \
                     VALUES(NEW.item_instance_id,5,1);",
                ),
            ),
            (
                "a bound item",
                with_state(&format!(
                    "INSERT INTO game_item_bindings(item_instance_id,world_id,character_id,cause) \
                     VALUES(NEW.item_instance_id,{},{},'DAILY_REWARD');",
                    uuid(WORLD),
                    uuid(CHARACTER)
                )),
            ),
            (
                "an item with contents",
                with_state(&format!(
                    "{}UPDATE game_item_nested_entries \
                       SET parent_item_instance_id = NEW.item_instance_id \
                     WHERE item_instance_id = {};",
                    item(210, SHIELD, REVISION, 1) + &in_bag(OUTER, 210, 30),
                    uuid(210)
                )),
            ),
        ];
        let direct = [
            ("a direct item out of a bag", from(uuid(OUTER))),
            ("a direct item out of the backpack as a bag", from(backpack)),
        ];
        let refused = async |request: NpcTradeRequest, name: &str| -> TestResult {
            let result = commit(h, &authority, request).await;
            assert!(
                matches!(result, Err(NpcTradeError::Unavailable(_))),
                "{name}: {result:?}"
            );
            assert_eq!(stock(&h.pool).await?, before, "{name}");
            Ok(())
        };
        let of_shield = |quantity| -> TestResult<NpcTradeRequest> {
            let mut request = trade(10, NpcTradeSide::Sell, quantity, 0)?;
            request.item = stackable(SHIELD);
            Ok(request)
        };
        for quantity in [10, 4] {
            for (name, body) in &nested {
                forge(&h.pool, LINES, FIRST_FORGE, body).await?;
                refused(trade(10, NpcTradeSide::Sell, quantity, 0)?, name).await?;
            }
            for (name, body) in &direct {
                forge(&h.pool, LINES, FIRST_FORGE, body).await?;
                refused(of_shield(quantity)?, name).await?;
            }
        }
        // A sell-all that took a bag's stack may not leave another one behind.
        let left = with_state(&(item(210, SWORD, REVISION, 1) + &in_bag(INNER, 210, 30)));
        forge(
            &h.pool,
            LINES,
            FIRST_FORGE,
            &format!("IF NEW.line_kind = 3 THEN {left} END IF;"),
        )
        .await?;
        let result = sell_all(h, &authority, 10).await?;
        assert!(
            matches!(result, Err(NpcTradeError::Unavailable(_))),
            "{result:?}"
        );
        assert_eq!(stock(&h.pool).await?, before);
        assert_eq!(h.count("game_npc_trades").await?, 0);

        stop_forging(&h.pool, LINES, FIRST_FORGE).await?;
        let sold = committed(h, &authority, trade(10, NpcTradeSide::Sell, 10, 0)?).await?;
        assert_eq!(burns(h, &sold).await?, [(IN_OUTER, Some(OUTER), 2, 10, 0)]);
        let mut request = of_shield(4)?;
        request.cause.occurrence = id(20);
        request.command = trade(20, NpcTradeSide::Sell, 4, 0)?.command;
        (request.transaction_id, request.event_id) = (id(21), id(22));
        request.output_item_instance_ids = [id(23), id(24), id(25)];
        let sold = committed(h, &authority, request).await?;
        assert_eq!(burns(h, &sold).await?, [(shield, None, 2, 10, 6)]);
        Ok(())
    })
}

/// A source that another transaction moves or splits after the sale read it is never sold from
/// its old place or with its old count. The next attempt sells what is there.
#[test]
fn a_source_changed_under_the_sale_is_refused_and_then_read_again() -> TestResult {
    let moved = || {
        format!(
            "UPDATE game_item_nested_entries SET parent_item_instance_id = {}, \
               placement_ordinal = 7 WHERE item_instance_id = {};",
            uuid(INNER),
            uuid(IN_OUTER)
        )
    };
    let split = format!(
        "UPDATE game_item_instances SET quantity = 4 WHERE item_instance_id = {};{}{}",
        uuid(IN_OUTER),
        item(200, SWORD, REVISION, 6),
        in_bag(INNER, 200, 7)
    );
    let cases: Vec<(&str, String, u32, Vec<Burn>)> = vec![
        (
            "whole",
            moved(),
            10,
            vec![(IN_OUTER, Some(INNER), 7, 10, 0)],
        ),
        ("part", moved(), 3, vec![(IN_OUTER, Some(INNER), 7, 10, 7)]),
        (
            "split",
            split,
            10,
            vec![
                (IN_OUTER, Some(OUTER), 2, 4, 0),
                (200, Some(INNER), 7, 6, 0),
            ],
        ),
    ];
    for (name, change, quantity, expected) in cases {
        on_a_large_stack("nestedrace", async move |h: &Harness| {
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let backpack = equip(h, &authority).await?;
            seed(
                &h.pool,
                [
                    bags(backpack),
                    item(IN_OUTER, SWORD, REVISION, 10),
                    in_bag(OUTER, IN_OUTER, 2),
                ]
                .concat(),
            )
            .await?;
            let request = trade(10, NpcTradeSide::Sell, quantity, 1)?;
            let raced = change_under_the_lock(
                &h.pool,
                IN_OUTER,
                change,
                commit(h, &authority, request.clone()),
            )
            .await?;
            assert!(raced.is_err(), "{name}: {raced:?}");
            assert_eq!(h.count("game_npc_trades").await?, 0, "{name}");
            let units: i64 = sqlx::query_scalar(
                "SELECT sum(quantity)::bigint FROM game_item_instances \
                  WHERE definition_production_key = $1 AND lifecycle = 1",
            )
            .bind(SWORD)
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(units, 10, "{name}");
            let sold = committed(h, &authority, request).await?;
            assert_eq!(burns(h, &sold).await?, expected, "{name}");
            Ok(())
        })?;
    }
    Ok(())
}
