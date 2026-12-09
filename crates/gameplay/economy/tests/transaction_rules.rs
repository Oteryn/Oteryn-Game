use oteryn_gameplay_domain::domain::currency::{
    BACKPACK_ENTRIES_MAX, COIN_DEFINITION_FAMILY, Coin,
};
use oteryn_gameplay_domain::domain::item_definition::{
    ItemDefinitionFacts, ItemStackClass, TypedDefinitionRef,
};
use oteryn_gameplay_domain::domain::{AccountId, CharacterId};
use oteryn_gameplay_economy::bank::{BankResult, StarterIslandFact, transfer_party_refusal};
use oteryn_gameplay_economy::coin_exchange::CoinExchange;
use oteryn_gameplay_economy::market::{has_nonproduction_marker, valid_key_bytes};
use oteryn_gameplay_economy::npc_trade::{
    NPC_TRADE_BULK_QUANTITY_MAX, NPC_TRADE_SELL_GOLD_UNITS_MAX, NpcTradeCoins, NpcTradeLineKind,
    PlanError, PlanInput, annual_single_purchase, item_units_for, plan_buy_with_packaging,
    trade_total_for,
};
use oteryn_gameplay_economy::store::{
    CurrencyKind, PurchaseQuote, PurchaseRequestId, PurchaseStoreOffer,
};

#[test]
fn bank_receipt_codes_decode_to_their_registered_results() {
    use BankResult::*;
    for (code, result) in [
        (0, Ok),
        (1, BalanceLimit),
        (2, InsufficientBalance),
        (3, InsufficientCoins),
        (4, NoRoom),
        (5, JuniorAccount),
        (6, UnknownRecipient),
        (7, RecipientCannotReceiveTransfers),
        (8, SameAccount),
    ] {
        assert_eq!(BankResult::from_code(code), Some(result));
    }
    assert_eq!(BankResult::from_code(-1), None);
    assert_eq!(BankResult::from_code(9), None);
}

#[test]
fn junior_sender_refusal_takes_precedence_over_junior_recipient() {
    use StarterIslandFact::*;
    assert_eq!(
        transfer_party_refusal(OnIsland, OnIsland),
        Some(BankResult::JuniorAccount)
    );
    assert_eq!(
        transfer_party_refusal(Departed, OnIsland),
        Some(BankResult::RecipientCannotReceiveTransfers)
    );
    assert_eq!(transfer_party_refusal(NoStarterIsland, Departed), None);
}

#[test]
fn exchange_refusal_names_the_denomination_the_player_owes() {
    for (exchange, denomination) in [
        (CoinExchange::GoldToPlatinum, "gold"),
        (CoinExchange::PlatinumToGold, "platinum"),
        (CoinExchange::PlatinumToCrystal, "platinum"),
        (CoinExchange::CrystalToPlatinum, "crystal"),
    ] {
        assert_eq!(
            exchange.insufficient_coins(),
            format!("Sorry, you do not have enough {denomination} coins.")
        );
    }
}

#[test]
fn market_key_checks_allow_catalogue_keys_and_reject_test_names_and_bad_bytes() {
    let production = "oteryn:item.tibia.i3264";
    assert!(valid_key_bytes(production));
    assert!(!has_nonproduction_marker(production));
    assert!(!has_nonproduction_marker("oteryn:item.contest"));
    for marked in [
        "oteryn:Test/item",
        "oteryn:fixtures.sword",
        "oteryn:synthetic-sword",
        "oteryn:evidence/sword",
    ] {
        assert!(has_nonproduction_marker(marked), "{marked}");
    }
    for malformed in [
        "",
        "oteryn:item sword",
        "oteryn:item.sword?",
        "oteryn:item.épée",
    ] {
        assert!(!valid_key_bytes(malformed), "{malformed}");
    }
}

#[test]
fn valentinas_annual_limit_applies_only_to_the_two_seasonal_offers() {
    let valentina = "oteryn:npc.valentina";
    for seasonal in ["oteryn:item.tibia.i10202", "oteryn:item.tibia.i21953"] {
        assert!(annual_single_purchase(valentina, seasonal));
        assert!(!annual_single_purchase("oteryn:npc.rashid", seasonal));
    }
    assert!(!annual_single_purchase(
        valentina,
        "oteryn:item.tibia.i3264"
    ));
}

#[test]
fn bulk_shop_totals_keep_operation_caps_and_refuse_overflow() {
    assert_eq!(
        trade_total_for(true, NPC_TRADE_BULK_QUANTITY_MAX, 7),
        Ok(70_000)
    );
    assert_eq!(
        trade_total_for(true, NPC_TRADE_BULK_QUANTITY_MAX + 1, 7),
        Err(PlanError::InvalidInput)
    );
    assert_eq!(
        trade_total_for(true, NPC_TRADE_BULK_QUANTITY_MAX, u64::MAX),
        Err(PlanError::InvalidInput)
    );
    let price = NPC_TRADE_SELL_GOLD_UNITS_MAX / u64::from(NPC_TRADE_BULK_QUANTITY_MAX);
    assert_eq!(
        trade_total_for(false, NPC_TRADE_BULK_QUANTITY_MAX, price),
        Ok(1_000_000)
    );
    assert_eq!(
        trade_total_for(false, NPC_TRADE_BULK_QUANTITY_MAX, price + 1),
        Err(PlanError::InvalidInput)
    );
}

#[test]
fn bulk_shop_units_can_span_stacks_only_for_stackable_items() {
    assert_eq!(item_units_for(30, 4, 100, true), Ok(120));
    assert_eq!(
        item_units_for(30, 4, 1, false),
        Err(PlanError::InvalidInput)
    );
    assert_eq!(
        item_units_for(u32::MAX, 2, 100, true),
        Err(PlanError::InvalidInput)
    );
    assert_eq!(
        item_units_for(101, 100, 100, true),
        Err(PlanError::InvalidInput)
    );
}

fn definition(family: &str, key: &str) -> TypedDefinitionRef {
    TypedDefinitionRef {
        family: family.into(),
        production_key: key.into(),
        revision_ref: "oteryn:rev.1".into(),
    }
}

#[test]
fn packed_purchase_needs_a_second_bag_when_one_more_stack_is_added() -> Result<(), PlanError> {
    let item = ItemDefinitionFacts {
        definition: definition("Item", "oteryn:item.tibia.i3264"),
        stack: ItemStackClass::NonStackable,
        weight: None,
        container_capacity: None,
        container_slot_equip_pattern: false,
    };
    let coin = |kind: Coin| definition(COIN_DEFINITION_FAMILY, kind.production_key());
    let coins = NpcTradeCoins {
        gold: coin(Coin::Gold),
        platinum: coin(Coin::Platinum),
        crystal: coin(Coin::Crystal),
    };
    let request = PlanInput {
        item: &item,
        coins: &coins,
        output_item_instance_ids: [[1; 16], [2; 16], [3; 16]],
    };
    let one_bag = u32::try_from(BACKPACK_ENTRIES_MAX).map_err(|_| PlanError::InvalidInput)?;
    let fits = plan_buy_with_packaging(&request, 0, one_bag, 1, &[], false, true)?;
    assert_eq!(fits.lines.len(), BACKPACK_ENTRIES_MAX);
    assert!(matches!(
        plan_buy_with_packaging(&request, 0, one_bag + 1, 1, &[], false, true),
        Err(PlanError::DoesNotFit)
    ));

    let two_bags = plan_buy_with_packaging(&request, 0, one_bag + 1, 2, &[], false, true)?;
    assert_eq!(two_bags.lines.len(), BACKPACK_ENTRIES_MAX + 1);
    assert!(
        two_bags
            .lines
            .iter()
            .all(|line| line.kind == NpcTradeLineKind::ItemMint && line.quantity_after == 1)
    );
    Ok(())
}

#[test]
fn purchase_quote_is_bound_to_the_exact_request_actor_and_terms() -> Result<(), String> {
    let mut request_bytes = [1; 16];
    request_bytes[6] = 0x70;
    request_bytes[8] = 0x80;
    let mut account_bytes = request_bytes;
    account_bytes[15] = 2;
    let mut character_bytes = request_bytes;
    character_bytes[15] = 3;
    let request =
        PurchaseRequestId::from_bytes(request_bytes).map_err(|error| format!("{error:?}"))?;
    let account = AccountId::from_bytes(account_bytes).map_err(|error| format!("{error:?}"))?;
    let character =
        CharacterId::from_bytes(character_bytes).map_err(|error| format!("{error:?}"))?;
    let purchase = PurchaseStoreOffer::from_quote(
        request,
        account,
        character,
        PurchaseQuote {
            catalog_revision: "revision-42".into(),
            offer_key: "rename".into(),
            price: 250,
            currency: CurrencyKind::TransferableTibiaCoin,
        },
    );
    assert_eq!(purchase.purchase_request_id.as_bytes(), &request_bytes);
    assert_eq!(purchase.account_id, account);
    assert_eq!(purchase.character_id, character);
    assert_eq!(purchase.catalog_revision, "revision-42");
    assert_eq!(purchase.offer_key, "rename");
    assert_eq!(purchase.price, 250);
    assert_eq!(purchase.currency, CurrencyKind::TransferableTibiaCoin);
    Ok(())
}
