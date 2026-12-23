#![allow(clippy::expect_used, clippy::unwrap_used)]
use super::*;

#[test]
fn coin_outputs_follow_the_decision() {
    assert_eq!(
        sell_coins(1_009_999),
        Some(vec![
            (Coin::Crystal, 100),
            (Coin::Platinum, 99),
            (Coin::Gold, 99)
        ])
    );
    assert_eq!(sell_coins(1_010_000), None);
    assert_eq!(sell_coins(10_000), Some(vec![(Coin::Crystal, 1)]));
    assert_eq!(sell_coins(7), Some(vec![(Coin::Gold, 7)]));
    assert_eq!(
        buy_change_coins(9_999),
        vec![(Coin::Platinum, 99), (Coin::Gold, 99)]
    );
    assert_eq!(buy_change_coins(200), vec![(Coin::Platinum, 2)]);
    assert!(buy_change_coins(0).is_empty());
}

use oteryn_gameplay_domain::domain::item_definition::ItemStackClass;

#[derive(Clone, Copy)]
enum Type2EventTuple {
    V1,
    V2,
}

struct Request {
    item: ItemDefinitionFacts,
    coins: NpcTradeCoins,
    output_item_instance_ids: [[u8; 16]; 3],
}
fn input(request: &Request) -> PlanInput<'_> {
    PlanInput {
        item: &request.item,
        coins: &request.coins,
        output_item_instance_ids: request.output_item_instance_ids,
    }
}
fn plan_buy(
    request: &Request,
    total: u64,
    units: u32,
    capacity: usize,
    entries: &[Entry],
    tuple: Type2EventTuple,
    junior: bool,
) -> Result<Plan, PlanError> {
    super::plan_buy(
        &input(request),
        total,
        units,
        capacity,
        entries,
        matches!(tuple, Type2EventTuple::V2) && !junior,
    )
}
fn plan_sell(
    request: &Request,
    total: u64,
    units: u32,
    capacity: usize,
    entries: &[Entry],
) -> Result<Plan, PlanError> {
    super::plan_sell(&input(request), total, units, capacity, entries, entries)
}
#[derive(Clone, Copy)]
enum NpcTradeSide {
    Buy,
    Sell,
}
fn request(_side: NpcTradeSide, _quantity: u32, _unit_price: u64) -> Request {
    Request {
        item: facts(
            sword(),
            ItemStackClass::Stackable {
                proven_maximum: None,
            },
        ),
        output_item_instance_ids: [id(90), id(91), id(92)],
        coins: NpcTradeCoins {
            gold: coin(Coin::Gold),
            platinum: coin(Coin::Platinum),
            crystal: coin(Coin::Crystal),
        },
    }
}
fn id(tag: u8) -> [u8; 16] {
    let mut bytes = [0; 16];
    bytes[5] = 1;
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes[15] = tag;
    bytes
}

fn definition(family: &str, key: &str) -> TypedDefinitionRef {
    TypedDefinitionRef {
        family: family.into(),
        production_key: key.into(),
        revision_ref: "oteryn:rev.1".into(),
    }
}

fn coin(coin: Coin) -> TypedDefinitionRef {
    definition(COIN_DEFINITION_FAMILY, coin.production_key())
}

fn facts(definition: TypedDefinitionRef, stack: ItemStackClass) -> ItemDefinitionFacts {
    ItemDefinitionFacts {
        weight: None,
        definition,
        stack,
        container_capacity: None,
        container_slot_equip_pattern: false,
    }
}

fn sword() -> TypedDefinitionRef {
    definition("Item", "oteryn:item.tibia.i3264")
}

fn entry(tag: u8, ordinal: u64, definition: TypedDefinitionRef, quantity: u32) -> Entry {
    Entry {
        item_instance_id: id(tag),
        placement_ordinal: ordinal,
        definition,
        quantity,
        live: true,
        not_default: false,
    }
}

#[test]
fn a_buy_burns_the_fee_plan_and_mints_change_then_the_item() {
    // Entries highest ordinal first: 3 platinum (6), a sword (5), 10 gold (4), 1 crystal (2).
    let entries = [
        entry(1, 6, coin(Coin::Platinum), 3),
        entry(2, 5, sword(), 1),
        entry(3, 4, coin(Coin::Gold), 10),
        entry(4, 2, coin(Coin::Crystal), 1),
    ];
    let value = request(NpcTradeSide::Buy, 1, 235);
    let plan = plan_buy(&value, 235, 1, 20, &entries, Type2EventTuple::V1, false).unwrap();
    // Gold whole (10), platinum 3 whole (300): change 75 as 75 gold, then the item.
    assert_eq!(
        plan.lines,
        vec![
            NpcTradeLine {
                kind: NpcTradeLineKind::CoinBurn,
                item_instance_id: id(3),
                placement_ordinal: 4,
                coin: Some(Coin::Gold),
                quantity_before: 10,
                quantity_after: 0,
            },
            NpcTradeLine {
                kind: NpcTradeLineKind::CoinBurn,
                item_instance_id: id(1),
                placement_ordinal: 6,
                coin: Some(Coin::Platinum),
                quantity_before: 3,
                quantity_after: 0,
            },
            NpcTradeLine {
                kind: NpcTradeLineKind::CoinMint,
                item_instance_id: id(91),
                placement_ordinal: 7,
                coin: Some(Coin::Gold),
                quantity_before: 0,
                quantity_after: 75,
            },
            NpcTradeLine {
                kind: NpcTradeLineKind::ItemMint,
                item_instance_id: id(92),
                placement_ordinal: 8,
                coin: None,
                quantity_before: 0,
                quantity_after: 1,
            },
        ]
    );
    assert_eq!(
        (
            plan.burned_gold_units,
            plan.minted_gold_units,
            plan.item_instance_id
        ),
        (310, 75, id(92))
    );
    // Exactly enough: no change line.
    let plan = plan_buy(&value, 10, 1, 20, &entries, Type2EventTuple::V1, false).unwrap();
    assert_eq!(plan.lines.len(), 2);
    assert_eq!(plan.lines[1].placement_ordinal, 7);
    // A crystal paying 9,999 mints 99 platinum and 99 gold.
    let plan = plan_buy(&value, 311, 1, 20, &entries, Type2EventTuple::V1, false).unwrap();
    assert_eq!(plan.minted_gold_units, 9_999);
    assert_eq!(
        plan.lines
            .iter()
            .filter(|line| line.kind == NpcTradeLineKind::CoinMint)
            .map(|line| (line.coin, line.quantity_after, line.item_instance_id))
            .collect::<Vec<_>>(),
        vec![
            (Some(Coin::Platinum), 99, id(90)),
            (Some(Coin::Gold), 99, id(91))
        ]
    );
    assert!(matches!(
        plan_buy(&value, 10_311, 1, 20, &entries, Type2EventTuple::V1, false),
        Err(PlanError::InsufficientFunds)
    ));
    // 4 entries, none burned whole by a 1-gold price (partial), change 0, the item: 5 > 4.
    assert!(matches!(
        plan_buy(&value, 1, 1, 4, &entries, Type2EventTuple::V1, false),
        Err(PlanError::DoesNotFit)
    ));
    assert!(plan_buy(&value, 1, 1, 5, &entries, Type2EventTuple::V1, false).is_ok());
    // Price 0: no BURN and no change, only the item.
    let plan = plan_buy(&value, 0, 1, 20, &entries, Type2EventTuple::V1, false).unwrap();
    assert_eq!(
        plan.lines
            .iter()
            .map(|line| (line.kind, line.placement_ordinal))
            .collect::<Vec<_>>(),
        vec![(NpcTradeLineKind::ItemMint, 7)]
    );
    assert_eq!((plan.burned_gold_units, plan.minted_gold_units), (0, 0));
    assert!(matches!(
        plan_buy(&value, 0, 1, 4, &entries, Type2EventTuple::V1, false),
        Err(PlanError::DoesNotFit)
    ));
    // A coin stack at another revision is never paid from.
    let mut stale = entries.clone();
    stale[2].definition.revision_ref = "oteryn:rev.0".into();
    assert!(matches!(
        plan_buy(&value, 1, 1, 20, &stale, Type2EventTuple::V1, false),
        Err(PlanError::InvalidInput)
    ));
    // A coin stack with contents or a timed state is never paid from, nor skipped.
    let mut held = entries.clone();
    held[2].not_default = true;
    assert!(matches!(
        plan_buy(&value, 1, 1, 20, &held, Type2EventTuple::V1, false),
        Err(PlanError::InvalidInput)
    ));
    // A free BUY pays from no coin: neither stack blocks it.
    for blocked in [&stale, &held] {
        let plan = plan_buy(&value, 0, 1, 20, blocked, Type2EventTuple::V1, false).unwrap();
        assert_eq!(plan.lines.len(), 1);
    }
    // 21 one-gold stacks for 21 gold: more than 20 inputs.
    let many: Vec<Entry> = (0..21)
        .map(|n| entry(100 + n, 30 - u64::from(n), coin(Coin::Gold), 1))
        .collect();
    assert!(matches!(
        plan_buy(&value, 21, 1, 30, &many, Type2EventTuple::V1, false),
        Err(PlanError::CapacityExceeded)
    ));
}

#[test]
fn a_sell_burns_the_first_eligible_entry_and_mints_the_price() {
    let mut contained = entry(1, 9, sword(), 5);
    contained.not_default = true;
    let entries = [
        contained,
        entry(2, 8, sword(), 1),
        entry(3, 7, sword(), 5),
        entry(4, 3, coin(Coin::Gold), 4),
    ];
    let value = request(NpcTradeSide::Sell, 2, 12_345);
    let plan = plan_sell(&value, 24_690, 2, 20, &entries).unwrap();
    assert_eq!(
        plan.lines
            .iter()
            .map(|line| (
                line.kind,
                line.item_instance_id,
                line.placement_ordinal,
                line.coin,
                line.quantity_before,
                line.quantity_after
            ))
            .collect::<Vec<_>>(),
        vec![
            (NpcTradeLineKind::ItemBurn, id(3), 7, None, 5, 3),
            (
                NpcTradeLineKind::CoinMint,
                id(90),
                10,
                Some(Coin::Crystal),
                0,
                2
            ),
            (
                NpcTradeLineKind::CoinMint,
                id(91),
                11,
                Some(Coin::Platinum),
                0,
                46
            ),
            (
                NpcTradeLineKind::CoinMint,
                id(92),
                12,
                Some(Coin::Gold),
                0,
                90
            ),
        ]
    );
    assert_eq!(
        (plan.burned_gold_units, plan.minted_gold_units),
        (0, 24_690)
    );
    // A whole burn frees its entry: 4 - 1 + 3 = 6 fits 6.
    let value = request(NpcTradeSide::Sell, 5, 12_345);
    assert!(plan_sell(&value, 61_725, 5, 6, &entries).is_ok());
    let value = request(NpcTradeSide::Sell, 2, 12_345);
    assert!(matches!(
        plan_sell(&value, 24_690, 2, 6, &entries),
        Err(PlanError::DoesNotFit)
    ));
    assert!(matches!(
        plan_sell(&value, 24_690, 6, 20, &entries),
        Err(PlanError::ItemNotFound)
    ));
    let mut other = request(NpcTradeSide::Sell, 1, 1);
    other.item.definition.revision_ref = "oteryn:rev.2".into();
    assert!(matches!(
        plan_sell(&other, 1, 1, 20, &entries),
        Err(PlanError::ItemNotFound)
    ));
    // Price 0: only the item BURN.
    let free = request(NpcTradeSide::Sell, 2, 0);
    let plan = plan_sell(&free, 0, 2, 20, &entries).unwrap();
    assert_eq!(plan.lines.len(), 1);
    assert_eq!(plan.lines[0].kind, NpcTradeLineKind::ItemBurn);
    assert_eq!((plan.burned_gold_units, plan.minted_gold_units), (0, 0));
    assert_eq!(first_mint_ordinal(&[]).unwrap(), 1);
    assert!(matches!(
        first_mint_ordinal(&[entry(1, u64::MAX, sword(), 1)]),
        Err(PlanError::DoesNotFit)
    ));
}

#[test]
fn buy_bank_fallback_burns_every_coin_and_never_changes_junior_or_v1_rules() {
    let value = request(NpcTradeSide::Buy, 1, 250);
    let entries = vec![
        entry(10, 3, coin(Coin::Gold), 10),
        entry(11, 2, coin(Coin::Platinum), 2),
    ];
    let plan = plan_buy(&value, 250, 1, 20, &entries, Type2EventTuple::V2, false)
        .expect("coins then bank");
    assert_eq!(plan.bank_debit_gold_units, 40);
    assert_eq!(plan.burned_gold_units, 210);
    assert_eq!(plan.minted_gold_units, 0);
    assert!(
        plan.lines
            .iter()
            .filter(|l| l.kind == NpcTradeLineKind::CoinBurn)
            .all(|l| l.quantity_after == 0)
    );
    for (tuple, junior) in [(Type2EventTuple::V1, false), (Type2EventTuple::V2, true)] {
        assert!(matches!(
            plan_buy(&value, 250, 1, 20, &entries, tuple, junior),
            Err(PlanError::InsufficientFunds)
        ));
    }
    let bank_only = plan_buy(&value, 250, 1, 1, &[], Type2EventTuple::V2, false)
        .expect("bank only still fits bag");
    assert_eq!(bank_only.bank_debit_gold_units, 250);
    assert_eq!(bank_only.lines.len(), 1);
    assert_eq!(bank_only.burned_gold_units, 0);
    assert!(matches!(
        plan_buy(&value, 250, 1, 0, &[], Type2EventTuple::V2, false),
        Err(PlanError::DoesNotFit)
    ));
}

#[test]
fn scalar_price_and_item_units_keep_the_request_limits() {
    for buy in [true, false] {
        assert_eq!(trade_total(buy, 3, 0), Ok(0));
        assert_eq!(trade_total(buy, 100, 1), Ok(100));
        for (quantity, price) in [(0, 1), (101, 1), (2, u64::MAX)] {
            assert_eq!(
                trade_total(buy, quantity, price),
                Err(PlanError::InvalidInput)
            );
        }
    }
    for (buy, cap) in [
        (true, NPC_TRADE_BUY_GOLD_UNITS_MAX),
        (false, NPC_TRADE_SELL_GOLD_UNITS_MAX),
    ] {
        assert_eq!(trade_total(buy, 1, cap), Ok(cap));
        assert_eq!(trade_total(buy, 1, cap + 1), Err(PlanError::InvalidInput));
    }
    assert_eq!(item_units(20, 5, 100, true), Ok(100));
    assert_eq!(item_units(1, 1, 1, false), Ok(1));
    for (quantity, count, maximum, stackable) in [
        (2, 1, 1, false),
        (20, 6, 100, true),
        (0, 1, 100, true),
        (u32::MAX, 2, 100, true),
    ] {
        assert_eq!(
            item_units(quantity, count, maximum, stackable),
            Err(PlanError::InvalidInput)
        );
    }
}

#[test]
fn a_sell_all_burns_every_eligible_stack_whole_and_mints_their_price() {
    let mut contained = entry(1, 9, sword(), 5);
    contained.not_default = true;
    let mut gone = entry(5, 6, sword(), 7);
    gone.live = false;
    let mut other_revision = sword();
    other_revision.revision_ref = "oteryn:rev.2".into();
    let entries = [
        contained,
        entry(2, 8, sword(), 1),
        entry(3, 7, sword(), 100),
        gone,
        entry(6, 5, other_revision, 9),
        entry(4, 3, coin(Coin::Gold), 4),
    ];
    let value = request(NpcTradeSide::Sell, 1, 99);
    let (plan, units) = super::plan_sell_all(&input(&value), 99, 20, &entries, &entries).unwrap();
    assert_eq!(units, 101);
    assert_eq!(plan.minted_gold_units, 9_999);
    assert_eq!(plan.item_instance_id, id(2));
    assert_eq!(
        plan.lines
            .iter()
            .map(|line| (
                line.kind,
                line.item_instance_id,
                line.placement_ordinal,
                line.coin,
                line.quantity_before,
                line.quantity_after
            ))
            .collect::<Vec<_>>(),
        vec![
            (NpcTradeLineKind::ItemBurn, id(2), 8, None, 1, 0),
            (NpcTradeLineKind::ItemBurn, id(3), 7, None, 100, 0),
            (
                NpcTradeLineKind::CoinMint,
                id(91),
                10,
                Some(Coin::Platinum),
                0,
                99
            ),
            (
                NpcTradeLineKind::CoinMint,
                id(92),
                11,
                Some(Coin::Gold),
                0,
                99
            ),
        ]
    );
    // Nothing eligible, a price over the SELL maximum and no room for the coins are refused.
    assert_eq!(
        super::plan_sell_all(&input(&value), 99, 20, &entries[3..], &entries[3..]).err(),
        Some(PlanError::ItemNotFound)
    );
    assert_eq!(
        super::plan_sell_all(&input(&value), 10_000, 20, &entries, &entries).err(),
        Some(PlanError::InvalidInput)
    );
    assert_eq!(
        super::plan_sell_all(&input(&value), u64::MAX, 20, &entries, &entries).err(),
        Some(PlanError::InvalidInput)
    );
    assert_eq!(
        super::plan_sell_all(&input(&value), 99, 5, &entries, &entries).err(),
        Some(PlanError::DoesNotFit)
    );
    assert!(super::plan_sell_all(&input(&value), 99, 6, &entries, &entries).is_ok());
    // A price of 0 burns the stacks and mints nothing.
    let (free, units) = super::plan_sell_all(&input(&value), 0, 20, &entries, &entries).unwrap();
    assert_eq!(
        (units, free.minted_gold_units, free.lines.len()),
        (101, 0, 2)
    );
}

#[test]
fn npc_trade_bulk_buy_splits_stacks_and_sell_spans_stacks() {
    let value = request(NpcTradeSide::Buy, 150, 1);
    let bought = plan_buy(&value, 0, 150, 20, &[], Type2EventTuple::V2, false).unwrap();
    let items: Vec<_> = bought
        .lines
        .iter()
        .filter(|line| line.kind == NpcTradeLineKind::ItemMint)
        .collect();
    assert_eq!(
        items
            .iter()
            .map(|line| line.quantity_after)
            .collect::<Vec<_>>(),
        vec![100, 50]
    );
    assert_ne!(items[0].item_instance_id, items[1].item_instance_id);
    let entries = vec![entry(1, 2, sword(), 100), entry(2, 1, sword(), 100)];
    let sold = super::plan_sell_for(&input(&value), 150, 150, 20, &entries, &entries).unwrap();
    let burns: Vec<_> = sold
        .lines
        .iter()
        .filter(|line| line.kind == NpcTradeLineKind::ItemBurn)
        .collect();
    assert_eq!(
        burns
            .iter()
            .map(|line| line.quantity_before - line.quantity_after)
            .collect::<Vec<_>>(),
        vec![100, 50]
    );
    assert_eq!(burns[1].quantity_after, 50);
    let last_entry = [entry(11, u64::MAX - 1, sword(), 1)];
    let last = plan_buy(
        &request(NpcTradeSide::Buy, 1, 0),
        0,
        1,
        20,
        &last_entry,
        Type2EventTuple::V2,
        false,
    )
    .unwrap();
    assert_eq!(last.lines[0].placement_ordinal, u64::MAX);
}

#[test]
fn npc_trade_bulk_quantity_and_packed_capacity_boundaries() {
    assert_eq!(NPC_PACKED_STACKS_MAX, 40);
    for (stacks, bags) in [(0, 0), (1, 1), (20, 1), (21, 2), (40, 2)] {
        assert_eq!(packed_backpacks(stacks), bags);
    }
    for units in [101, 9_999, 10_000] {
        assert_eq!(trade_total_for(true, units, 1), Ok(u64::from(units)));
        assert_eq!(item_units_for(units, 1, 100, true), Ok(units));
    }
    for result in [
        trade_total_for(true, 10_001, 1).map(|_| ()),
        item_units_for(10_001, 1, 100, true).map(|_| ()),
        item_units_for(101, 1, 100, false).map(|_| ()),
    ] {
        assert_eq!(result, Err(PlanError::InvalidInput));
    }

    let mut purchase = request(NpcTradeSide::Buy, 0, 0);
    for units in [0, 10_001] {
        assert!(matches!(
            plan_buy_with_packaging(&input(&purchase), 0, units, 100, &[], false, true),
            Err(PlanError::InvalidInput)
        ));
    }
    assert!(matches!(
        plan_buy_with_packaging(&input(&purchase), 0, 10_000, 0, &[], false, false),
        Err(PlanError::DoesNotFit)
    ));
    for (units, slots) in [(100, 1), (2_000, 1), (2_001, 2), (4_000, 2)] {
        assert!(
            plan_buy_with_packaging(&input(&purchase), 0, units, slots, &[], false, true).is_ok()
        );
        assert!(matches!(
            plan_buy_with_packaging(&input(&purchase), 0, units, slots - 1, &[], false, true),
            Err(PlanError::DoesNotFit)
        ));
    }
    for maximum in [0, 101] {
        purchase.item.stack = ItemStackClass::Stackable {
            proven_maximum: Some(maximum),
        };
        assert!(matches!(
            plan_buy_with_packaging(&input(&purchase), 0, 1, 1, &[], false, true),
            Err(PlanError::InvalidInput)
        ));
    }
}

#[test]
fn npc_trade_bulk_mints_stable_distinct_uuid_items() {
    let purchase = request(NpcTradeSide::Buy, 201, 0);
    let plan = plan_buy_with_packaging(&input(&purchase), 0, 201, 1, &[], false, true).unwrap();
    let mints: Vec<_> = plan
        .lines
        .iter()
        .map(|line| (line.item_instance_id, line.quantity_after))
        .collect();
    assert_eq!(
        mints,
        [
            (id(92), 100),
            (
                [
                    0x7f, 0x46, 0x3b, 0xfd, 0xe3, 0xa5, 0x77, 0xd8, 0xb4, 0x6b, 0x22, 0x9f, 0x5f,
                    0xbd, 0x74, 0xdd
                ],
                100
            ),
            (
                [
                    0x53, 0xeb, 0xe7, 0xe5, 0xc6, 0xa6, 0x70, 0x6d, 0x8b, 0xe6, 0xf4, 0xa7, 0x21,
                    0x4e, 0xc7, 0x86
                ],
                1
            ),
        ]
    );
}

#[test]
fn npc_trade_capacity_counts_only_slots_retained_after_burn() {
    let purchase = request(NpcTradeSide::Buy, 1, 3);
    let payment = [entry(1, 1, coin(Coin::Gold), 3)];
    let plan = plan_buy_with_packaging(&input(&purchase), 3, 1, 1, &payment, false, false).unwrap();
    assert_eq!(plan.burned_gold_units, 3);
    assert_eq!(plan.lines[0].quantity_after, 0);
    assert_eq!(plan.lines[1].kind, NpcTradeLineKind::ItemMint);

    let sale = request(NpcTradeSide::Sell, 4, 1);
    let inventory = [entry(2, 2, sword(), 3), entry(3, 1, sword(), 2)];
    for (units, slots, remainder) in [(4, 2, 1), (5, 1, 0)] {
        let total = u64::from(units);
        let plan = super::plan_sell_for(&input(&sale), total, units, slots, &inventory, &inventory)
            .unwrap();
        assert_eq!(
            plan.lines
                .iter()
                .map(|line| line.quantity_after)
                .collect::<Vec<_>>(),
            [0, remainder, units]
        );
        assert!(matches!(
            super::plan_sell_for(
                &input(&sale),
                total,
                units,
                slots - 1,
                &inventory,
                &inventory
            ),
            Err(PlanError::DoesNotFit)
        ));
    }
}

#[test]
fn npc_trade_sell_selects_only_live_default_stacks_of_the_quoted_item() {
    let sale = request(NpcTradeSide::Sell, 4, 1);
    let mut dormant = entry(2, 5, sword(), 4);
    dormant.live = false;
    let unrelated = entry(3, 4, coin(Coin::Gold), 4);
    let mut customized = entry(4, 3, sword(), 4);
    customized.not_default = true;
    let smaller = entry(5, 2, sword(), 3);
    let mut inventory = vec![
        dormant,
        unrelated,
        customized,
        smaller,
        entry(6, 1, sword(), 2),
    ];

    let sold = super::plan_sell_for(&input(&sale), 4, 4, 6, &inventory, &inventory).unwrap();
    assert_eq!(
        sold.lines
            .iter()
            .filter(|line| line.kind == NpcTradeLineKind::ItemBurn)
            .map(|line| line.item_instance_id)
            .collect::<Vec<_>>(),
        [id(5), id(6)]
    );

    inventory[4].quantity = 4;
    let sold = super::plan_sell_for(&input(&sale), 4, 4, 6, &inventory, &inventory).unwrap();
    assert_eq!(sold.item_instance_id, id(6));
    assert_eq!(sold.lines.len(), 2);
    assert_eq!(sold.lines[0].quantity_after, 0);
}

#[test]
fn npc_trade_sell_all_accepts_the_proceeds_ceiling_and_rejects_invalid_totals() {
    let sale = request(NpcTradeSide::Sell, 1, 0);
    let inventory = [entry(1, 1, sword(), 1)];
    let (plan, units) =
        super::plan_sell_all(&input(&sale), 1_009_999, 3, &inventory, &inventory).unwrap();
    assert_eq!(units, 1);
    assert_eq!(plan.minted_gold_units, 1_009_999);
    assert!(matches!(
        super::plan_sell_all(&input(&sale), 1_010_000, 3, &inventory, &inventory),
        Err(PlanError::InvalidInput)
    ));
    let empty_stack = [entry(1, 1, sword(), 0)];
    assert!(matches!(
        super::plan_sell_all(&input(&sale), 1, 3, &empty_stack, &empty_stack),
        Err(PlanError::InvalidInput)
    ));
}

#[test]
fn npc_trade_sale_out_of_a_bag_frees_no_entry_and_mints_after_the_backpack() {
    let sale = request(NpcTradeSide::Sell, 1, 3);
    // The bag (ordinal 2) holds two stacks at ordinals of its own, one above every direct entry.
    let entries = [
        entry(1, 3, sword(), 5),
        entry(2, 2, coin(Coin::Gold), 1),
        entry(3, 1, coin(Coin::Platinum), 1),
    ];
    let stock = [
        entries[0].clone(),
        entry(10, 9, sword(), 100),
        entry(11, 4, sword(), 40),
    ];
    let shape = |lines: &[NpcTradeLine]| -> Vec<_> {
        lines
            .iter()
            .map(|line| {
                (
                    line.item_instance_id,
                    line.placement_ordinal,
                    line.quantity_before,
                    line.quantity_after,
                )
            })
            .collect()
    };
    // One stack of a bag covers the count.
    let single = super::plan_sell_for(&input(&sale), 30, 30, 4, &entries, &stock).unwrap();
    assert_eq!(
        shape(&single.lines),
        [(id(10), 9, 100, 70), (id(92), 4, 0, 30)]
    );
    // 145 units span all three stacks. Only the direct one frees an entry.
    let spanned = super::plan_sell_for(&input(&sale), 45, 145, 3, &entries, &stock).unwrap();
    assert_eq!(
        shape(&spanned.lines),
        [
            (id(1), 3, 5, 0),
            (id(10), 9, 100, 0),
            (id(11), 4, 40, 0),
            (id(92), 4, 0, 45)
        ]
    );
    assert!(matches!(
        super::plan_sell_for(&input(&sale), 45, 145, 2, &entries, &stock),
        Err(PlanError::DoesNotFit)
    ));
    assert!(matches!(
        super::plan_sell_for(&input(&sale), 45, 146, 20, &entries, &stock),
        Err(PlanError::ItemNotFound)
    ));
    assert_eq!(freed_entries(&spanned.lines, &entries), 1);
    // The bag alone: the full backpack keeps every entry, so the coins do not fit.
    assert!(matches!(
        super::plan_sell_all(&input(&sale), 1, 3, &entries, &stock[1..]),
        Err(PlanError::DoesNotFit)
    ));
    let (all, units) = super::plan_sell_all(&input(&sale), 1, 5, &entries, &stock[1..]).unwrap();
    assert_eq!(units, 140);
    assert_eq!(
        shape(&all.lines),
        [
            (id(10), 9, 100, 0),
            (id(11), 4, 40, 0),
            (id(91), 4, 0, 1),
            (id(92), 5, 0, 40)
        ]
    );
}

#[test]
fn npc_trade_sell_all_takes_the_first_twenty_stacks() {
    let sale = request(NpcTradeSide::Sell, 1, 1);
    let stock: Vec<_> = (0..23_u8)
        .map(|index| entry(100 + index, u64::from(23 - index), sword(), 1))
        .collect();
    let (plan, units) = super::plan_sell_all(&input(&sale), 1, 5, &[], &stock).unwrap();
    assert_eq!(units, 20);
    assert_eq!(plan.minted_gold_units, 20);
    assert_eq!(plan.lines.len(), 21);
    assert_eq!(plan.lines[19].item_instance_id, id(119));
}
