use super::npc_trade_postgres_cases::{
    REVISION, SWORD, TradeFixtureWeights, committed, entries, equip, footprint, give, stackable,
    trade,
};
use crate::domain::currency::Coin;
use crate::durability::npc_trade::{
    ItemCurrencyPayment, NpcTradeError, NpcTradeOutcome, NpcTradeSide,
};
use crate::durability::npc_trade_audit::decode_npc_trade_envelope;
use crate::item_transfer_postgres_cases::{
    Harness, TestResult, configured_admin, debug, fence, runtime,
};

#[test]
fn npc_item_currency_and_gold_receipts_preserve_denomination() -> TestResult {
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

#[test]
fn npc_item_currency_sell_mints_token_stacks_and_refuses_missing_goods() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            runtime()
                .map_err(debug)?
                .block_on(async {
                    let harness = Harness::create(admin, "npc_currency_sale").await?;
                    let result = item_currency_sale(&harness).await;
                    harness.cleanup().await?;
                    result
                })
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "NPC currency sale thread failed")??;
    Ok(())
}

async fn item_currency_sale(harness: &Harness) -> TestResult {
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let backpack = equip(harness, &authority).await?;
    let sword = give(harness, &authority, SWORD, 3, 201).await?;
    let gold = give(harness, &authority, Coin::Gold.production_key(), 10, 202).await?;

    let token = "oteryn:item.tibia.i8775";
    let mut currency = stackable(token);
    currency.weight = Some(5);
    let payment = || ItemCurrencyPayment {
        currency: currency.clone(),
        sell_all: false,
        weights: &TradeFixtureWeights,
        yasir_position: None,
    };
    let before = entries(harness, backpack).await?;
    let mut sale = trade(40, NpcTradeSide::Sell, 2, 60)?;
    sale.item.weight = Some(1);
    let outcome = harness
        .root
        .commit_npc_item_currency_trade(&authority, &harness.node, fence()?, sale, payment())
        .await
        .map_err(debug)?;
    let NpcTradeOutcome::Committed(receipt) = outcome else {
        return Err("expected a fresh item-currency sale".into());
    };
    assert_eq!(
        (
            receipt.total_gold_units,
            receipt.burned_gold_units,
            receipt.minted_gold_units
        ),
        (0, 0, 0)
    );
    assert_eq!(receipt.lines.len(), 3);
    let stored: (String, String, i64) = sqlx::query_as(
        "SELECT currency_key, currency_revision, bank_debit_gold_units FROM game_npc_trades",
    )
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(stored, (token.to_owned(), REVISION.to_owned(), 0));

    let after = entries(harness, backpack).await?;
    assert_eq!(after.len(), 4);
    assert!(
        after
            .iter()
            .any(|row| row.0 == sword && row.2 == SWORD && row.3 == 1)
    );
    assert_eq!(
        after.iter().find(|row| row.0 == gold),
        before.iter().find(|row| row.0 == gold)
    );
    let mut minted: Vec<_> = after
        .iter()
        .filter(|row| row.2 == token)
        .map(|row| row.3)
        .collect();
    minted.sort_unstable();
    assert_eq!(minted, [20, 100]);

    let envelope: Vec<u8> = sqlx::query_scalar(
        "SELECT a.envelope FROM game_item_audit_outbox a JOIN game_npc_trades t USING (event_id)",
    )
    .fetch_one(&harness.pool)
    .await?;
    let (_, event) = decode_npc_trade_envelope(&envelope).map_err(debug)?;
    assert_eq!(
        event
            .item_currency
            .as_ref()
            .map(|item| item.production_key.as_str()),
        Some(token)
    );

    let committed = footprint(harness).await?;
    let mut refused = trade(50, NpcTradeSide::Sell, 2, 60)?;
    refused.item.weight = Some(1);
    let result = harness
        .root
        .commit_npc_item_currency_trade(&authority, &harness.node, fence()?, refused, payment())
        .await;
    assert!(
        matches!(result, Err(NpcTradeError::ItemNotFound)),
        "{result:?}"
    );
    assert_eq!(footprint(harness).await?, committed);
    assert_eq!(entries(harness, backpack).await?, after);
    Ok(())
}
