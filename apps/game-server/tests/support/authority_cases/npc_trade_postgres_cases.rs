// NPC-TRADE-1 NPC BUY/SELL commit (migration 0082) on the B3 item-transfer harness: coins and
// items reach the equipped main backpack through the real MINT and TRANSFER paths, then
// `commit_npc_trade` runs under the complete Character item fence.

use crate::domain::currency::Coin;
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::{
    ItemDefinitionFacts, ItemStackClass, ItemTransferOutcome, ItemWeightLookup, ItemWeightRefused,
};
use crate::durability::item_weight_lookup::TEST_WEIGHTS;
use crate::durability::npc_trade::{
    CommittedNpcTrade, NpcTradeCause, NpcTradeCoins, NpcTradeError, NpcTradeLineKind,
    NpcTradeOutcome, NpcTradeReceipt, NpcTradeRequest, NpcTradeSide,
};
use crate::durability::npc_trade_audit::decode_npc_trade_envelope;
use crate::foundation::ConnectionGeneration;
use crate::item_transfer_postgres_cases::{
    BACKPACK, CHARACTER, Harness, TestResult, backpack_facts, command, configured_admin, debug,
    fence, id, runtime, to_backpack, to_slot,
};
use sqlx::Row;

const SWORD: &str = "fixture:npc.sword";
const REVISION: &str = "definition-r1";
const OCCURRED_AT: i64 = 1_790_000_000_000;

fn typed(key: &str) -> TypedDefinitionRef {
    TypedDefinitionRef {
        family: "Item".into(),
        production_key: key.into(),
        revision_ref: REVISION.into(),
    }
}

fn stackable(key: &str) -> ItemDefinitionFacts {
    ItemDefinitionFacts {
        weight: None,
        definition: typed(key),
        stack: ItemStackClass::Stackable {
            proven_maximum: None,
        },
        container_capacity: None,
        container_slot_equip_pattern: false,
    }
}

/// A trade of occurrence `seed`: TransactionId `seed + 1`, EventId `seed + 2`, outputs
/// `seed + 3..=seed + 5`, under command `seed`.
fn trade(
    seed: u8,
    side: NpcTradeSide,
    quantity: u32,
    unit_price: u64,
) -> TestResult<NpcTradeRequest> {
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
        quantity,
        unit_price,
        offer_count: 1,
        item: stackable(SWORD),
        transaction_id: id(seed + 1),
        event_id: id(seed + 2),
        occurred_at_unix_ms: OCCURRED_AT,
        output_item_instance_ids: [id(seed + 3), id(seed + 4), id(seed + 5)],
        coins: NpcTradeCoins {
            gold: typed(Coin::Gold.production_key()),
            platinum: typed(Coin::Platinum.production_key()),
            crystal: typed(Coin::Crystal.production_key()),
        },
        backpack: backpack_facts(),
    })
}

struct TradeFixtureWeights;

impl ItemWeightLookup for TradeFixtureWeights {
    fn generation_digest(&self) -> [u8; 32] {
        TEST_WEIGHTS.generation_digest()
    }

    fn weight_of(&self, definition: &TypedDefinitionRef) -> Result<u32, ItemWeightRefused> {
        if definition == &typed("oteryn:item.tibia.i8775") {
            return Ok(5);
        }
        TEST_WEIGHTS.weight_of(definition)
    }
}

/// MINT `quantity` of `key` on Ground and move it into the backpack (a new entry).
async fn give(
    harness: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    key: &str,
    quantity: u32,
    command_id: u64,
) -> TestResult<[u8; 16]> {
    let item = harness
        .mint_definition(authority, typed(key), quantity)
        .await?;
    // This positive bootstrap resolves the exact fixture catalogue; trade-only facts
    // remain weight-unknown because that writer does not enforce incoming capacity.
    let mut item_facts = stackable(key);
    item_facts.weight = match key {
        "oteryn:item.tibia.i8775" => Some(5),
        SWORD => Some(1),
        "oteryn:item.tibia.i3031" | "oteryn:item.tibia.i3035" | "oteryn:item.tibia.i3043" => {
            Some(10)
        }
        _ => None,
    };
    match harness
        .transfer_with_weights(
            authority,
            fence()?,
            to_backpack(command(command_id)?, item, item_facts),
            &TradeFixtureWeights,
        )
        .await
        .map_err(debug)?
    {
        ItemTransferOutcome::Committed(_) => Ok(item),
        other => Err(format!("unexpected TRANSFER outcome {other:?}").into()),
    }
}

async fn equip(
    harness: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
) -> TestResult<[u8; 16]> {
    let backpack = harness.mint(authority, BACKPACK, 1).await?;
    match harness
        .transfer(
            authority,
            fence()?,
            to_slot(command(200)?, backpack, backpack_facts()),
        )
        .await
        .map_err(debug)?
    {
        ItemTransferOutcome::Committed(_) => Ok(backpack),
        other => Err(format!("unexpected TRANSFER outcome {other:?}").into()),
    }
}

async fn commit(
    harness: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    request: NpcTradeRequest,
) -> Result<NpcTradeOutcome, NpcTradeError> {
    if request.cause.npc_key == "oteryn:npc.yasir" {
        return harness.root.commit_yasir_trade(
            authority, &harness.node,
            fence().map_err(|_| NpcTradeError::InvalidInput)?, request,
            oteryn_gameplay_world_change::daily::OrientalTraderTown::Ankrahmun.yasir_position(),
            false,
        ).await;
    }
    harness
        .root
        .commit_npc_trade(
            authority,
            &harness.node,
            fence().map_err(|_| NpcTradeError::InvalidInput)?,
            request,
        )
        .await
}

async fn committed(
    harness: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    request: NpcTradeRequest,
) -> TestResult<CommittedNpcTrade> {
    match commit(harness, authority, request).await.map_err(debug)? {
        NpcTradeOutcome::Committed(result) => Ok(result),
        other => Err(format!("expected a fresh commit, got {other:?}").into()),
    }
}

/// Row counts of every relation a trade writes.
async fn footprint(harness: &Harness) -> TestResult<Vec<i64>> {
    let mut counts = Vec::new();
    for relation in [
        "game_npc_trades",
        "game_npc_trade_lines",
        "game_item_audit_outbox",
        "game_item_instances",
        "game_item_container_entries",
        "game_item_instances WHERE lifecycle <> 1",
    ] {
        counts.push(harness.count(relation).await?);
    }
    Ok(counts)
}

/// The backpack's direct entries, highest ordinal first: (item, ordinal, key, quantity).
async fn entries(
    harness: &Harness,
    backpack: [u8; 16],
) -> TestResult<Vec<([u8; 16], i64, String, i64)>> {
    let rows = sqlx::query(
        "SELECT decode(replace(e.item_instance_id::text, '-', ''), 'hex') AS item, \
                e.placement_ordinal::bigint AS ordinal, i.definition_production_key, i.quantity \
           FROM game_item_container_entries e \
           JOIN game_item_instances i USING (item_instance_id) \
          WHERE e.parent_item_instance_id = encode($1,'hex')::uuid \
          ORDER BY e.placement_ordinal DESC",
    )
    .bind(backpack.as_slice())
    .fetch_all(&harness.pool)
    .await?;
    rows.iter()
        .map(|row| {
            let item: Vec<u8> = row.try_get("item")?;
            Ok((
                <[u8; 16]>::try_from(item.as_slice())?,
                row.try_get("ordinal")?,
                row.try_get("definition_production_key")?,
                row.try_get("quantity")?,
            ))
        })
        .collect()
}

async fn character_revision(harness: &Harness) -> TestResult<String> {
    Ok(sqlx::query_scalar(
        "SELECT character_revision::text FROM game_character_roots \
          WHERE character_id = encode($1,'hex')::uuid",
    )
    .bind(id(CHARACTER).as_slice())
    .fetch_one(&harness.pool)
    .await?)
}

type LineShape = (NpcTradeLineKind, [u8; 16], u64, Option<Coin>, u32, u32);
type RefusalCase<'a> = (&'a str, NpcTradeRequest, fn(&NpcTradeError) -> bool);

fn shape(trade: &CommittedNpcTrade) -> Vec<LineShape> {
    trade
        .lines
        .iter()
        .map(|line| {
            (
                line.kind,
                line.item_instance_id,
                line.placement_ordinal,
                line.coin,
                line.quantity_before,
                line.quantity_after,
            )
        })
        .collect()
}

#[test]
fn buy_with_change_then_partial_and_whole_sell_replay_and_conflicts() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let harness = Harness::create(admin, "npctrade").await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let backpack = equip(&harness, &authority).await?;
        let gold = give(&harness, &authority, Coin::Gold.production_key(), 10, 201).await?;
        let platinum = give(
            &harness,
            &authority,
            Coin::Platinum.production_key(),
            3,
            202,
        )
        .await?;
        let revision = character_revision(&harness).await?;

        // BUY 5 swords at 47 (235): 10 gold (ordinal 1) and 3 platinum (ordinal 2) burned whole,
        // 75 gold change at ordinal 3, the swords at ordinal 4.
        let request = trade(10, NpcTradeSide::Buy, 5, 47)?;
        let bought = committed(&harness, &authority, request.clone()).await?;
        assert_eq!(
            shape(&bought),
            vec![
                (NpcTradeLineKind::CoinBurn, gold, 1, Some(Coin::Gold), 10, 0),
                (
                    NpcTradeLineKind::CoinBurn,
                    platinum,
                    2,
                    Some(Coin::Platinum),
                    3,
                    0
                ),
                (
                    NpcTradeLineKind::CoinMint,
                    id(14),
                    3,
                    Some(Coin::Gold),
                    0,
                    75
                ),
                (NpcTradeLineKind::ItemMint, id(15), 4, None, 0, 5),
            ]
        );
        assert_eq!(
            (
                bought.total_gold_units,
                bought.burned_gold_units,
                bought.minted_gold_units
            ),
            (235, 310, 75)
        );
        // NPC-TRADE-2 replay first: the receipt names what command 8 asked; another occurrence
        // has none; the occurrence read under another CommandRef conflicts.
        let character_id = fence()?.character_id;
        assert_eq!(
            harness
                .root
                .read_npc_trade(&authority, character_id, command(10)?, id(10))
                .await
                .map_err(debug)?,
            Some(NpcTradeReceipt {
                item_currency: false,
                packed: false,
                include_equipped: false,
                npc_key: "fixture:npc.trader".into(),
                catalogue_revision: 1,
                offer_index: 0,
                side: NpcTradeSide::Buy,
                quantity: 5,
                unit_price: 47,
                sell_all: false,
            })
        );
        assert_eq!(
            harness
                .root
                .read_npc_trade(&authority, character_id, command(90)?, id(90))
                .await
                .map_err(debug)?,
            None
        );
        assert!(matches!(
            harness
                .root
                .read_npc_trade(&authority, character_id, command(10)?, id(91))
                .await,
            Err(NpcTradeError::ConflictingOccurrence)
        ));
        assert_eq!(
            entries(&harness, backpack).await?,
            vec![
                (id(15), 4, SWORD.to_owned(), 5),
                (id(14), 3, Coin::Gold.production_key().to_owned(), 75),
            ]
        );
        for item in [gold, platinum] {
            assert_eq!(harness.item_state(item).await?, (0, 2));
        }
        // One pending event that both gates admit; no CharacterRevision advance.
        let envelope: Vec<u8> = sqlx::query_scalar(
            "SELECT envelope FROM game_item_audit_outbox WHERE event_id = encode($1,'hex')::uuid",
        )
        .bind(id(12).as_slice())
        .fetch_one(&harness.pool)
        .await?;
        let (_, payload) = decode_npc_trade_envelope(&envelope).map_err(debug)?;
        assert_eq!(payload.lines.len(), 4);
        assert_eq!(character_revision(&harness).await?, revision);

        // A retry of the occurrence returns the first outcome, even with new retry-local ids.
        let before = footprint(&harness).await?;
        let mut retry = trade(10, NpcTradeSide::Buy, 5, 47)?;
        retry.transaction_id = id(150);
        retry.event_id = id(151);
        retry.output_item_instance_ids = [id(152), id(153), id(154)];
        retry.occurred_at_unix_ms = OCCURRED_AT + 1;
        for request in [request.clone(), retry] {
            match commit(&harness, &authority, request).await.map_err(debug)? {
                NpcTradeOutcome::AlreadyCommitted(first) => assert_eq!(first, bought),
                other => return Err(format!("expected the first outcome, got {other:?}").into()),
            }
        }
        // The same occurrence with another binding, and another occurrence reusing the command
        // or an identity, conflict.
        let mut changed = request.clone();
        changed.quantity = 4;
        let mut same_command = trade(30, NpcTradeSide::Buy, 1, 1)?;
        same_command.command = request.command;
        let mut same_event = trade(30, NpcTradeSide::Buy, 1, 1)?;
        same_event.event_id = id(12);
        let mut same_output = trade(30, NpcTradeSide::Buy, 1, 1)?;
        same_output.output_item_instance_ids[2] = id(15);
        match commit(&harness, &authority, changed).await {
            Err(NpcTradeError::ConflictingOccurrence) => {}
            other => return Err(format!("expected ConflictingOccurrence, got {other:?}").into()),
        }
        for request in [same_command, same_event, same_output] {
            match commit(&harness, &authority, request).await {
                Err(NpcTradeError::ConflictingCandidate) => {}
                other => return Err(format!("expected ConflictingCandidate, got {other:?}").into()),
            }
        }
        assert_eq!(footprint(&harness).await?, before);

        // SELL 2 of the 5 swords at 12,345: 2 crystal, 46 platinum, 90 gold at 5..=7.
        let sold = committed(
            &harness,
            &authority,
            trade(40, NpcTradeSide::Sell, 2, 12_345)?,
        )
        .await?;
        assert_eq!(
            shape(&sold),
            vec![
                (NpcTradeLineKind::ItemBurn, id(15), 4, None, 5, 3),
                (
                    NpcTradeLineKind::CoinMint,
                    id(43),
                    5,
                    Some(Coin::Crystal),
                    0,
                    2
                ),
                (
                    NpcTradeLineKind::CoinMint,
                    id(44),
                    6,
                    Some(Coin::Platinum),
                    0,
                    46
                ),
                (
                    NpcTradeLineKind::CoinMint,
                    id(45),
                    7,
                    Some(Coin::Gold),
                    0,
                    90
                ),
            ]
        );
        assert_eq!(harness.item_state(id(15)).await?, (3, 1));
        // SELL the last 3 at 1: the stack retires and leaves its entry; 3 gold at ordinal 8.
        let sold = committed(&harness, &authority, trade(60, NpcTradeSide::Sell, 3, 1)?).await?;
        assert_eq!(
            shape(&sold),
            vec![
                (NpcTradeLineKind::ItemBurn, id(15), 4, None, 3, 0),
                (
                    NpcTradeLineKind::CoinMint,
                    id(65),
                    8,
                    Some(Coin::Gold),
                    0,
                    3
                ),
            ]
        );
        assert_eq!(harness.item_state(id(15)).await?, (0, 2));
        assert_eq!(
            entries(&harness, backpack)
                .await?
                .iter()
                .map(|(item, ordinal, _, quantity)| (*item, *ordinal, *quantity))
                .collect::<Vec<_>>(),
            vec![
                (id(65), 8, 3),
                (id(45), 7, 90),
                (id(44), 6, 46),
                (id(43), 5, 2),
                (id(14), 3, 75),
            ]
        );
        // Price 0 (NPC-0 §5.3, §5.4): a BUY burns no coin and mints only the item; a SELL burns
        // only the item. The coin stacks stay untouched.
        let free = committed(&harness, &authority, trade(70, NpcTradeSide::Buy, 1, 0)?).await?;
        assert_eq!(
            shape(&free),
            vec![(NpcTradeLineKind::ItemMint, id(75), 9, None, 0, 1)]
        );
        assert_eq!(
            (
                free.total_gold_units,
                free.burned_gold_units,
                free.minted_gold_units
            ),
            (0, 0, 0)
        );
        let given = committed(&harness, &authority, trade(90, NpcTradeSide::Sell, 1, 0)?).await?;
        assert_eq!(
            shape(&given),
            vec![(NpcTradeLineKind::ItemBurn, id(75), 9, None, 1, 0)]
        );
        assert_eq!(harness.item_state(id(75)).await?, (0, 2));
        assert_eq!(entries(&harness, backpack).await?.len(), 5);
        assert_eq!(harness.count("game_npc_trades").await?, 5);
        assert_eq!(
            harness.count("game_npc_trade_lines").await?,
            4 + 4 + 2 + 1 + 1
        );
        assert_eq!(character_revision(&harness).await?, revision);

        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

#[test]
fn refusals_write_nothing() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let harness = Harness::create(admin, "npcrefuse").await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;

        let before = footprint(&harness).await?;
        match commit(&harness, &authority, trade(10, NpcTradeSide::Buy, 1, 1)?).await {
            Err(NpcTradeError::NoBackpack) => {}
            other => return Err(format!("expected NoBackpack, got {other:?}").into()),
        }
        assert_eq!(footprint(&harness).await?, before);

        equip(&harness, &authority).await?;
        give(&harness, &authority, Coin::Gold.production_key(), 10, 201).await?;
        give(&harness, &authority, SWORD, 2, 202).await?;
        let before = footprint(&harness).await?;

        let mut small = trade(30, NpcTradeSide::Buy, 1, 1)?;
        small.backpack.container_capacity = Some(2);
        let mut other_backpack = trade(40, NpcTradeSide::Buy, 1, 1)?;
        other_backpack.backpack.definition.revision_ref = "definition-r2".into();
        let mut stale = trade(50, NpcTradeSide::Buy, 1, 1)?;
        stale.item.definition.production_key = "fixture:npc.shield".into();
        let mut coin_offer = trade(60, NpcTradeSide::Buy, 1, 1)?;
        coin_offer.item = stackable(Coin::Gold.production_key());
        let cases: Vec<RefusalCase> = vec![
            (
                "insufficient funds",
                trade(10, NpcTradeSide::Buy, 1, 11)?,
                |error| matches!(error, NpcTradeError::InsufficientFunds),
            ),
            (
                "nothing to sell",
                trade(20, NpcTradeSide::Sell, 3, 1)?,
                |error| matches!(error, NpcTradeError::ItemNotFound),
            ),
            ("does not fit", small, |error| {
                matches!(error, NpcTradeError::DoesNotFit)
            }),
            ("another backpack definition", other_backpack, |error| {
                matches!(error, NpcTradeError::InvalidInput)
            }),
            ("a coin offer", coin_offer, |error| {
                matches!(error, NpcTradeError::InvalidInput)
            }),
        ];
        for (name, request, expected) in cases {
            match commit(&harness, &authority, request).await {
                Err(error) if expected(&error) => {}
                other => return Err(format!("{name}: unexpected {other:?}").into()),
            }
            assert_eq!(footprint(&harness).await?, before, "{name}");
        }
        // A shield nobody holds cannot be sold either.
        let mut shield = trade(50, NpcTradeSide::Sell, 1, 1)?;
        shield.item = stale.item.clone();
        match commit(&harness, &authority, shield).await {
            Err(NpcTradeError::ItemNotFound) => {}
            other => return Err(format!("expected ItemNotFound, got {other:?}").into()),
        }
        // A stale Character item fence is rejected.
        let mut old = fence()?;
        old.connection_generation = ConnectionGeneration::new(2).map_err(debug)?;
        match harness
            .root
            .commit_npc_trade(
                &authority,
                &harness.node,
                old,
                trade(70, NpcTradeSide::Buy, 1, 1)?,
            )
            .await
        {
            Err(NpcTradeError::AuthorityRejected) => {}
            other => return Err(format!("expected AuthorityRejected, got {other:?}").into()),
        }
        assert_eq!(footprint(&harness).await?, before);

        // Exactly the 10 gold: the stack retires and the swords are minted.
        let bought = committed(&harness, &authority, trade(80, NpcTradeSide::Buy, 2, 5)?).await?;
        assert_eq!(bought.lines.len(), 2);
        assert_eq!(bought.minted_gold_units, 0);

        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

#[test]
fn the_database_refuses_an_unproven_trade() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let harness = Harness::create(admin, "npcguard").await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        equip(&harness, &authority).await?;
        let gold = give(&harness, &authority, Coin::Gold.production_key(), 10, 201).await?;

        // An item burn or a trade record without its lines and event never commits.
        let mut tx = harness.pool.begin().await?;
        let error = sqlx::query(
            "UPDATE game_item_instances SET quantity = 5 \
              WHERE item_instance_id = encode($1,'hex')::uuid",
        )
        .bind(gold.as_slice())
        .execute(&mut *tx)
        .await;
        let error = match error {
            Ok(_) => tx.commit().await.err(),
            Err(error) => {
                tx.rollback().await?;
                Some(error)
            }
        };
        assert!(error.is_some(), "an unproven coin change commits");
        assert_eq!(harness.item_state(gold).await?, (10, 1));

        // A coin stack that is not in its default state (a timed row) is never paid from.
        let mut seed = harness.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role = replica")
            .execute(&mut *seed)
            .await?;
        sqlx::query(
            "INSERT INTO game_item_timed_states \
             VALUES (encode($1,'hex')::uuid, 1, NULL, NULL, 1)",
        )
        .bind(gold.as_slice())
        .execute(&mut *seed)
        .await?;
        seed.commit().await?;
        let before = footprint(&harness).await?;
        match commit(&harness, &authority, trade(10, NpcTradeSide::Buy, 1, 1)?).await {
            Err(NpcTradeError::InvalidInput) => {}
            other => return Err(format!("expected InvalidInput, got {other:?}").into()),
        }
        assert_eq!(footprint(&harness).await?, before);
        assert_eq!(harness.item_state(gold).await?, (10, 1));
        // A free BUY pays from no coin, so that stack does not block it.
        let free = committed(&harness, &authority, trade(20, NpcTradeSide::Buy, 1, 0)?).await?;
        assert_eq!(free.lines.len(), 1);
        assert_eq!(harness.item_state(gold).await?, (10, 1));

        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

#[test]
fn sell_all_sells_every_stack_once_replays_and_then_finds_nothing() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let harness = Harness::create(admin, "npcsellall").await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let backpack = equip(&harness, &authority).await?;
        let gold = give(&harness, &authority, Coin::Gold.production_key(), 10, 201).await?;
        let first = give(&harness, &authority, SWORD, 100, 202).await?;
        let second = give(&harness, &authority, SWORD, 7, 203).await?;
        let commit_all = async |seed: u8| -> Result<NpcTradeOutcome, NpcTradeError> {
            harness
                .root
                .commit_npc_sell_all(
                    &authority,
                    &harness.node,
                    fence().map_err(|_| NpcTradeError::InvalidInput)?,
                    trade(seed, NpcTradeSide::Sell, 1, 4)
                        .map_err(|_| NpcTradeError::InvalidInput)?,
                )
                .await
        };
        let revision = character_revision(&harness).await?;

        // A full stack does not merge, so both sword stacks (107 units) burn whole, highest ordinal
        // first; 428 gold is minted as 4 platinum and 28 gold after the highest ordinal. The gold
        // stack stays.
        let sold = match commit_all(10).await.map_err(debug)? {
            NpcTradeOutcome::Committed(sold) => sold,
            other => return Err(format!("expected a fresh commit, got {other:?}").into()),
        };
        let expected = vec![
            (NpcTradeLineKind::ItemBurn, second, 3, None, 7, 0),
            (NpcTradeLineKind::ItemBurn, first, 2, None, 100, 0),
            (
                NpcTradeLineKind::CoinMint,
                id(14),
                4,
                Some(Coin::Platinum),
                0,
                4,
            ),
            (NpcTradeLineKind::CoinMint, id(15), 5, Some(Coin::Gold), 0, 28),
        ];
        assert_eq!(shape(&sold), expected);
        assert_eq!(
            (
                sold.total_gold_units,
                sold.burned_gold_units,
                sold.minted_gold_units
            ),
            (428, 0, 428)
        );
        for item in [first, second] {
            assert_eq!(harness.item_state(item).await?, (0, 2));
        }
        assert_eq!(
            entries(&harness, backpack)
                .await?
                .iter()
                .map(|(item, ordinal, _, quantity)| (*item, *ordinal, *quantity))
                .collect::<Vec<_>>(),
            vec![(id(15), 5, 28), (id(14), 4, 4), (gold, 1, 10)]
        );
        // The receipt names the sell-all and its units; the stored payload carries all lines.
        let character_id = fence()?.character_id;
        assert_eq!(
            harness
                .root
                .read_npc_trade(&authority, character_id, command(10)?, id(10))
                .await
                .map_err(debug)?,
            Some(NpcTradeReceipt {
                item_currency: false,
                packed: false,
                include_equipped: false,
                npc_key: "fixture:npc.trader".into(),
                catalogue_revision: 1,
                offer_index: 0,
                side: NpcTradeSide::Sell,
                quantity: 107,
                unit_price: 4,
                sell_all: true,
            })
        );
        let envelope: Vec<u8> = sqlx::query_scalar(
            "SELECT envelope FROM game_item_audit_outbox WHERE event_id = encode($1,'hex')::uuid",
        )
        .bind(id(12).as_slice())
        .fetch_one(&harness.pool)
        .await?;
        let (_, payload) = decode_npc_trade_envelope(&envelope).map_err(debug)?;
        assert_eq!(payload.lines.len(), 4);
        assert_eq!(character_revision(&harness).await?, revision);

        // The retry returns the first outcome and writes nothing; command 8 under the same
        // occurrence conflicts.
        let before = footprint(&harness).await?;
        match commit_all(10).await.map_err(debug)? {
            NpcTradeOutcome::AlreadyCommitted(replayed) => {
                assert_eq!(shape(&replayed), expected);
                assert_eq!(replayed.total_gold_units, 428);
            }
            other => return Err(format!("expected the first outcome, got {other:?}").into()),
        }
        let plain = commit(&harness, &authority, trade(10, NpcTradeSide::Sell, 1, 4)?).await;
        assert!(
            matches!(plain, Err(NpcTradeError::ConflictingOccurrence)),
            "{plain:?}"
        );
        // Another sell-all finds nothing to sell; a BUY or a quantity is not a sell-all.
        match commit_all(30).await {
            Err(NpcTradeError::ItemNotFound) => {}
            other => return Err(format!("expected ItemNotFound, got {other:?}").into()),
        }
        for (side, quantity) in [(NpcTradeSide::Buy, 1), (NpcTradeSide::Sell, 2)] {
            match harness
                .root
                .commit_npc_sell_all(
                    &authority,
                    &harness.node,
                    fence()?,
                    trade(40, side, quantity, 4)?,
                )
                .await
            {
                Err(NpcTradeError::InvalidInput) => {}
                other => return Err(format!("expected InvalidInput, got {other:?}").into()),
            }
        }
        assert_eq!(footprint(&harness).await?, before);
        Ok(())
    })
}

#[test]
fn the_first_trade_with_yasir_grants_si_ariki_once_and_other_npcs_grant_nothing() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let harness = Harness::create(admin, "npcsiariki").await?;
        let started = std::time::Instant::now();
        let world = fence()?.runtime_scope.world_id();
        // The achievement case must use the current reset owner's selected ship,
        // through the same placement-bound entry point as the production NPC caller.
        let epoch = (1..=256_u64).find(|epoch| {
            crate::durability::world_event::changes::roll(world, *epoch, 0)
                .is_ok_and(|day| day.oriental_trader == Some(
                    oteryn_gameplay_world_change::daily::OrientalTraderTown::Ankrahmun))
        }).ok_or("selected Ankrahmun trader day")?;
        sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,$2::text::numeric,$3,'map-1',$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp(0),'1970-01')")
            .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).bind([7_u8;32].as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,$2::text::numeric)")
            .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).execute(&harness.pool).await?;
        let day = harness.root.world_changes(world, epoch).await?.ok_or("trader day")?;
        assert_eq!(day.oriental_trader, Some(oteryn_gameplay_world_change::daily::OrientalTraderTown::Ankrahmun));
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        equip(&harness, &authority).await?;
        give(&harness, &authority, Coin::Gold.production_key(), 100, 201).await?;
        let with = |seed: u8, npc: &str| -> TestResult<NpcTradeRequest> {
            let mut request = trade(seed, NpcTradeSide::Buy, 1, 10)?;
            request.cause.npc_key = npc.into();
            Ok(request)
        };
        let granted = async || -> TestResult<(Vec<String>, i64)> {
            let keys = sqlx::query_scalar(
                "SELECT achievement_key FROM game_account_achievements ORDER BY achievement_key",
            )
            .fetch_all(&harness.pool)
            .await?;
            let requests =
                sqlx::query_scalar("SELECT count(*) FROM game_account_achievement_grant_requests")
                    .fetch_one(&harness.pool)
                    .await?;
            Ok((keys, requests))
        };

        committed(&harness, &authority, with(10, "fixture:npc.trader")?).await?;
        assert_eq!(granted().await?, (vec![], 0));
        let first = with(30, "oteryn:npc.yasir")?;
        assert!(matches!(harness.root.commit_npc_trade(
            &authority, &harness.node, fence()?, first.clone()).await,
            Err(NpcTradeError::RequirementNotMet)));
        committed(&harness, &authority, first.clone()).await?;
        let si_ariki = (vec!["oteryn:achievement/si_ariki".to_owned()], 1);
        assert_eq!(granted().await?, si_ariki);
        // The replay is the committed trade; a later trade finds the fact held.
        assert!(matches!(
            commit(&harness, &authority, first).await.map_err(debug)?,
            NpcTradeOutcome::AlreadyCommitted(_)
        ));
        committed(&harness, &authority, with(50, "oteryn:npc.yasir")?).await?;
        assert_eq!(granted().await?, si_ariki);
        drop(authority);
        drop(seal);
        harness.cleanup().await?;
        eprintln!("POSTGRES_CASE_COMPLETED first_yasir_trade duration={:?} success=true", started.elapsed());
        Ok(())
    })
}

#[test]
fn hireling_package_counts_all_nested_stacks_in_the_carried_tree() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            runtime().map_err(debug)?.block_on(async {
                let h = Harness::create(admin, "hireling_package_capacity").await?;
                let result = hireling_package_tree_case(&h).await;
                h.cleanup().await?;
                result
            }).map_err(debug)
        })?
        .join()
        .map_err(|_| "hireling package capacity thread failed")?
        .map_err(Into::into)
}

async fn hireling_package_tree_case(h: &Harness) -> TestResult {
    use crate::domain::hireling::catalogue::{PACKAGES, PRESENT_ITEM_ID};
    use crate::durability::item_transfer::{ItemWeightLookup, ItemWeightRefused};
    use crate::durability::npc_trade::HirelingPackageSelection;
    use crate::foundation::{ChannelId, CommandId, CommandRef};
    use crate::item_transfer_postgres_cases::{CHANNEL, WORLD};

    struct Weights;
    impl ItemWeightLookup for Weights {
        fn generation_digest(&self) -> [u8; 32] { [1; 32] }

        fn weight_of(&self, _: &TypedDefinitionRef) -> Result<u32, ItemWeightRefused> { Ok(1) }
    }

    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
    let backpack = equip(h, &authority).await?;
    give(h, &authority, Coin::Platinum.production_key(), 62, 201).await?;
    give(h, &authority, Coin::Gold.production_key(), 50, 202).await?;
    let f = super::player_death_item_primitives::enter_carried_test_house(h, &authority, &fence()?).await?;
    let hireling = id(225);
    let mut seed = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *seed).await?;
    sqlx::query("INSERT INTO game_house_hirelings(hireling_id,world_id,owner_character_id,name,active,house_key,x,y,floor) SELECT encode($1,'hex')::uuid,world_id,character_id,'Bash Seller',true,runtime_scope_house_key,100,100,-7 FROM game_durability_reconnect_sessions WHERE game_session_id=encode($2,'hex')::uuid")
        .bind(hireling.as_slice()).bind(f.game_session_id.as_bytes().as_slice()).execute(&mut *seed).await?;

    let tree_transaction = id(226);
    // One direct bag, with fan-out 10 and at most four levels below the backpack.
    sqlx::query("WITH nodes AS MATERIALIZED (SELECT n,uuidv7() AS item FROM generate_series(0,497) n),
        items AS (INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
            SELECT item,encode($1,'hex')::uuid,'Item',$4,'definition-r1',1,1,encode($5,'hex')::uuid FROM nodes),
        bag AS (INSERT INTO game_item_container_entries(item_instance_id,world_id,character_id,parent_item_instance_id,placement_ordinal,placed_transaction_id)
            SELECT item,encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,3,encode($5,'hex')::uuid FROM nodes WHERE n=0)
        INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id)
            SELECT child.item,encode($1,'hex')::uuid,parent.item,(child.n-1)%10+1,encode($5,'hex')::uuid FROM nodes child JOIN nodes parent ON parent.n=(child.n-1)/10 WHERE child.n>0")
        .bind(id(WORLD).as_slice()).bind(f.character_id.as_bytes().as_slice()).bind(backpack.as_slice())
        .bind(BACKPACK).bind(tree_transaction.as_slice()).execute(&mut *seed).await?;
    seed.commit().await?;

    let tree_size = || sqlx::query_scalar::<_, i64>("SELECT game_item_loop_tree_size(encode($1,'hex')::uuid)")
        .bind(f.character_id.as_bytes().as_slice()).fetch_one(&h.pool);
    assert_eq!(tree_size().await?, 500);
    let package = &PACKAGES[0];
    assert_eq!(package.name, "bash");
    let mut request = trade(230, NpcTradeSide::Buy, 1, package.gold)?;
    request.cause.npc_key = crate::durability::house_hireling::npc_key(hireling);
    request.command = CommandRef::new(f.game_session_id, CommandId::new(230).map_err(debug)?);
    request.item = backpack_facts();
    request.item.definition = typed(&format!("oteryn:item.tibia.i{PRESENT_ITEM_ID}"));
    request.item.container_slot_equip_pattern = false;
    request.item.weight = Some(1);
    let selection = HirelingPackageSelection {
        hireling_id: hireling,
        package: 0,
        origin_channel: ChannelId::decode(&id(CHANNEL)).map_err(debug)?,
        children: package.items.map(|(item, _)| {
            let mut facts = stackable(&format!("oteryn:item.tibia.i{item}"));
            facts.weight = Some(1);
            facts
        }),
        intent_binding: [1; 32],
        child_ids: [id(236), id(237), id(238)],
    };
    let result = h.root.commit_hireling_package(
        &authority, &h.node, f, request.clone(), selection.clone(), &Weights,
    ).await;
    assert!(matches!(result, Err(NpcTradeError::DoesNotFit)), "{result:?}");
    assert_eq!(tree_size().await?, 500);
    assert_eq!(h.count("game_hireling_package_receipts").await?, 0);

    let mut seed = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *seed).await?;
    sqlx::query("WITH removed AS (
        DELETE FROM game_item_nested_entries WHERE item_instance_id IN (
          SELECT n.item_instance_id FROM game_item_nested_entries n
          WHERE placed_transaction_id=encode($1,'hex')::uuid AND NOT EXISTS(
            SELECT 1 FROM game_item_nested_entries child WHERE child.parent_item_instance_id=n.item_instance_id)
          ORDER BY n.item_instance_id LIMIT 2
        ) RETURNING item_instance_id
      ) DELETE FROM game_item_instances USING removed WHERE game_item_instances.item_instance_id=removed.item_instance_id")
        .bind(tree_transaction.as_slice()).execute(&mut *seed).await?;
    seed.commit().await?;
    assert_eq!(tree_size().await?, 498);
    assert!(matches!(h.root.commit_hireling_package(
        &authority, &h.node, f, request, selection, &Weights,
    ).await.map_err(debug)?, NpcTradeOutcome::Committed(_)));
    assert_eq!(tree_size().await?, 500);
    Ok(())
}

#[test]
fn albinius_fenced_trade_requires_the_tome_contribution() -> TestResult {
    quest_locked_trade(
        "oteryn:npc.albinius",
        "oteryn:item.tibia.i51443",
        NpcTradeSide::Buy,
        30_000,
        "oteryn:quest.forgotten_knowledge_quest",
        "oteryn:quest-progress/quest/u11_02/forgotten_knowledge/tomes",
    )
}

#[test]
fn telas_fenced_trade_requires_door_final() -> TestResult {
    quest_locked_trade(
        "oteryn:npc.telas",
        "oteryn:item.tibia.i8775",
        NpcTradeSide::Sell,
        500,
        "oteryn:quest.shadows_of_yalahar_quest",
        "oteryn:quest-progress/crystalserver/quest/u8_5/shadows_of_yalahar/door_final",
    )
}

fn quest_locked_trade(
    npc: &'static str,
    item: &'static str,
    side: NpcTradeSide,
    price: u64,
    quest: &'static str,
    track: &'static str,
) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            runtime().map_err(|error| error.to_string())?.block_on(async move {
                let tag = match side {
                    NpcTradeSide::Buy => "npctrade_gate_albinius",
                    NpcTradeSide::Sell => "npctrade_gate_telas",
                    _ => return Err("expected a sale or purchase".into()),
                };
                let harness = Harness::create(admin, tag).await?;
                let version: String = sqlx::query_scalar("SHOW server_version").fetch_one(&harness.pool).await?;
                eprintln!("NPC_TRADE_GATE_POSTGRES={version} npc={npc}");
                let seal = harness.recovery.seal_current().map_err(debug)?;
                let authority = harness.root.open_character_authority(&seal).await.map_err(debug)?;
                equip(&harness, &authority).await?;
                match side {
                    NpcTradeSide::Buy => {
                        give(&harness, &authority, Coin::Crystal.production_key(), 3, 201).await?;
                    }
                    NpcTradeSide::Sell => {
                        give(&harness, &authority, item, 1, 201).await?;
                    }
                    _ => return Err("expected a sale or purchase".into()),
                }
                let mut request = trade(10, side, 1, price)?;
                request.cause.npc_key = npc.into();
                request.item = stackable(item);
                request.item.stack = match side {
                    NpcTradeSide::Buy => ItemStackClass::NonStackable,
                    _ => ItemStackClass::Stackable { proven_maximum: Some(100) },
                };
                let before = footprint(&harness).await?;
                let result = commit(&harness, &authority, request.clone()).await;
                let after = footprint(&harness).await?;
                let unlocked = if matches!(result, Err(NpcTradeError::RequirementNotMet)) {
                    // Install the fixture's committed quest state. The trade uses the ordinary writer.
                    let mut tx = harness.pool.begin().await?;
                    sqlx::query("SET LOCAL session_replication_role = replica")
                        .execute(&mut *tx)
                        .await?;
                    sqlx::query(
                        "INSERT INTO game_character_quest_tracks \
                         (character_id, track_key, quest_key, value, committed_character_revision) \
                         VALUES (encode($1,'hex')::uuid, $2, $3, 1, 2)",
                    )
                    .bind(id(CHARACTER).as_slice())
                    .bind(track)
                    .bind(quest)
                    .execute(&mut *tx)
                    .await?;
                    tx.commit().await?;
                    Some(commit(&harness, &authority, request).await)
                } else {
                    None
                };
                drop(authority);
                drop(seal);
                harness.cleanup().await?;
                assert!(matches!(result, Err(NpcTradeError::RequirementNotMet)), "{result:?}");
                assert_eq!(after, before);
                assert!(matches!(unlocked, Some(Ok(NpcTradeOutcome::Committed(_)))), "{unlocked:?}");
                Ok::<_, Box<dyn std::error::Error>>(())
            }).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "NPC trade case panicked")??;
    Ok(())
}

#[test]
fn npc_item_currency_and_gold_receipts_preserve_denomination() -> TestResult {
    use crate::durability::npc_trade::ItemCurrencyPayment;

    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
        let run = || -> TestResult { runtime()?.block_on(async move {
            let harness = Harness::create(admin, "npc_currency").await?;
            let seal = harness.recovery.seal_current().map_err(debug)?;
            let authority = harness.root.open_character_authority(&seal).await.map_err(debug)?;
            let backpack = equip(&harness, &authority).await?;
            let gold = give(&harness, &authority, Coin::Gold.production_key(), 10, 201).await?;
            let receipt = committed(&harness, &authority, trade(10, NpcTradeSide::Buy, 1, 2)?).await?;
            assert_eq!(receipt.total_gold_units, 2);
            let legacy: (Option<String>, Option<String>, i64) = sqlx::query_as(
                "SELECT currency_key, currency_revision, total_gold_units FROM game_npc_trades WHERE offer_index=0",
            ).fetch_one(&harness.pool).await?;
            assert_eq!(legacy, (None, None, 2));

            let token_key = "oteryn:item.tibia.i8775";
            let mut currency = stackable(token_key);
            currency.weight = Some(5);
            let mut buy = trade(40, NpcTradeSide::Buy, 2, 3)?;
            buy.item.weight = Some(1);
            let current = fence()?;
            let before = entries(&harness, backpack).await?;
            let writes_before = footprint(&harness).await?;
            assert!(matches!(
                harness.root.commit_npc_item_currency_trade(&authority, &harness.node, current, buy.clone(),
                    ItemCurrencyPayment { currency: currency.clone(), sell_all: false, weights: &TradeFixtureWeights, yasir_position: None },
                ).await,
                Err(NpcTradeError::InsufficientFunds)
            ));
            assert_eq!(entries(&harness, backpack).await?, before);
            assert_eq!(footprint(&harness).await?, writes_before);

            let tokens = give(&harness, &authority, token_key, 10, 202).await?;
            let before = entries(&harness, backpack).await?;
            let writes_before = footprint(&harness).await?;
            let mut wrong = currency.clone();
            wrong.definition.revision_ref = "definition-r2".into();
            assert!(matches!(
                harness.root.commit_npc_item_currency_trade(&authority, &harness.node, current, buy.clone(),
                    ItemCurrencyPayment { currency: wrong, sell_all: false, weights: &TradeFixtureWeights, yasir_position: None },
                ).await,
                Err(NpcTradeError::InsufficientFunds)
            ));
            assert_eq!(entries(&harness, backpack).await?, before);
            assert_eq!(footprint(&harness).await?, writes_before);

            let outcome = harness.root.commit_npc_item_currency_trade(&authority, &harness.node, current, buy,
                ItemCurrencyPayment { currency, sell_all: false, weights: &TradeFixtureWeights, yasir_position: None },
            ).await.map_err(debug)?;
            let NpcTradeOutcome::Committed(receipt) = outcome else {
                return Err("expected a fresh item-currency settlement".into());
            };
            assert_eq!(receipt.total_gold_units, 0);
            let stored: (String, String, i64) = sqlx::query_as(
                "SELECT currency_key, currency_revision, total_gold_units FROM game_npc_trades WHERE currency_key IS NOT NULL",
            ).fetch_one(&harness.pool).await?;
            assert_eq!(stored, (token_key.into(), REVISION.into(), 0));
            let after = entries(&harness, backpack).await?;
            assert!(after.iter().any(|(id, _, key, qty)| *id == tokens && key == token_key && *qty == 4));
            assert_eq!(after.iter().find(|row| row.0 == gold), before.iter().find(|row| row.0 == gold));
            assert!(after.iter().any(|(_, _, key, qty)| key == SWORD && *qty == 2));
            drop(authority);
            drop(seal);
            harness.cleanup().await
        }) };
        run().map_err(|error| error.to_string())
    })?.join().map_err(|_| "NPC currency test panicked")??;
    Ok(())
}
