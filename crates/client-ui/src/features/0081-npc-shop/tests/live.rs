use super::*;
use oteryn_client_runtime::npc_shop::resources::ResourceBalances;
#[test]
fn quote_identity_survives_display_order_but_not_revision() -> Result<(), String> {
    let npc = EntityRef {
        identity: [3; 16],
        generation: 8,
    };
    let offer = npc_service::NpcOffer {
        item_definition_ref: 42,
        side: NpcTradeSide::Sell,
        count: 1,
        unit_price: 17,
    };
    let mut shop = LiveShop {
        selected: true,
        ..Default::default()
    };
    shop.apply_window(npc_service::NpcTradeWindow {
        details: Vec::new(),
        open: Some((npc, 9)),
        offers: vec![offer],
    });
    let key = shop.quotes()[0];
    assert!(shop.trade(key, 0).is_none());
    let command = shop.trade(key, 3).ok_or("trade")?;
    assert_eq!(
        (
            command.offer_index,
            command.quantity,
            command.expected_unit_price
        ),
        (0, 3, 17)
    );
    assert!(shop.trade(key, 1).is_none());
    shop.result(NpcIntentDisposition::Stale);
    assert!(
        shop.text()
            .contains("The shop quote changed. Check the new price before trading")
    );
    shop.apply_window(npc_service::NpcTradeWindow {
        details: Vec::new(),
        open: Some((npc, 10)),
        offers: vec![offer],
    });
    assert!(shop.trade(key, 1).is_none());
    shop.apply_window(Default::default());
    assert!(shop.quotes().is_empty());
    Ok(())
}

#[test]
fn quote_keeps_its_server_index_after_display_reordering() -> Result<(), String> {
    let npc = EntityRef {
        identity: [4; 16],
        generation: 2,
    };
    let first = npc_service::NpcOffer {
        item_definition_ref: 11,
        side: NpcTradeSide::Buy,
        count: 5,
        unit_price: 19,
    };
    let second = npc_service::NpcOffer {
        item_definition_ref: 99,
        side: NpcTradeSide::Sell,
        count: 1,
        unit_price: 2,
    };
    let mut shop = LiveShop {
        selected: true,
        ..Default::default()
    };
    shop.apply_window(npc_service::NpcTradeWindow {
        details: Vec::new(),
        open: Some((npc, 7)),
        offers: vec![first, second],
    });
    let mut display = shop.quotes();
    display.reverse();
    let key = display[1];
    let request = shop.trade(key, 4).ok_or("trade")?;
    assert_eq!(request.offer_index, 0);
    assert_eq!(request.side, NpcTradeSide::Buy);
    assert_eq!(shop.total(key, 4), "20 items; 76 gold");
    shop.result(NpcIntentDisposition::Rejected);
    shop.window.offers[0].unit_price = 20;
    assert!(shop.trade(key, 1).is_none());
    shop.window.open = None;
    assert!(shop.trade(key, 1).is_none());
    Ok(())
}

#[test]
fn sellable_counts_aggregate_carried_stacks_by_server_item_identity() -> Result<(), String> {
    use oteryn_client_runtime::npc_shop::{CharacterInventory, ItemEntry};
    let entry = |handle, item, count| -> Result<ItemEntry, String> {
        Ok(ItemEntry {
            appearance_id: 0,
            handle: std::num::NonZeroU64::new(handle).ok_or("handle")?,
            item_definition_ref: std::num::NonZeroU32::new(item).ok_or("item")?,
            count: std::num::NonZeroU32::new(count).ok_or("count")?,
            sub_type: 0,
        })
    };
    let mut shop = LiveShop {
        inventory: Some(CharacterInventory {
            entries: vec![entry(1, 42, 6)?, entry(2, 42, 7)?, entry(3, 99, 100)?],
            ..Default::default()
        }),
        ..Default::default()
    };
    assert_eq!(shop.owned(42), 13);
    shop.inventory = Some(Default::default());
    assert_eq!(shop.owned(42), 0);
    assert!(shop.text().contains("Free slots: unknown"));
    Ok(())
}

#[test]
fn trade_rejects_quantity_101_before_sending() {
    let mut shop = LiveShop {
        selected: true,
        ..Default::default()
    };
    shop.apply_window(npc_service::NpcTradeWindow {
        details: Vec::new(),
        open: Some((
            EntityRef {
                identity: [2; 16],
                generation: 1,
            },
            1,
        )),
        offers: vec![npc_service::NpcOffer {
            item_definition_ref: 42,
            side: NpcTradeSide::Sell,
            count: 1,
            unit_price: 1,
        }],
    });
    let quote = shop.quotes()[0];
    assert!(shop.trade(quote, 101).is_none());
    assert!(!shop.pending);
    assert!(shop.trade(quote, 100).is_some());
}

#[test]
fn gold_projection_distinguishes_negotiation_and_live_balances() {
    let mut shop = LiveShop {
        selected: true,
        ..Default::default()
    };
    assert!(
        shop.text()
            .contains("unavailable (capability not selected)")
    );
    shop.resources_selected = true;
    assert!(!shop.text().contains("unavailable"));
    shop.balances = Some(ResourceBalances {
        carried_gold: 75,
        bank_gold: 100,
        ..Default::default()
    });
    assert!(
        shop.text()
            .contains("Carried gold: 75; Bank gold: 100; Total: 175")
    );
}
#[test]
fn side_totals_and_backpack_free_slots_follow_server_limits() -> Result<(), String> {
    use oteryn_client_runtime::npc_shop::{
        CharacterInventory, ItemEntry, container_tree::ContainerView,
    };
    let mut shop = LiveShop::default();
    let quote = Quote {
        npc: EntityRef {
            identity: [1; 16],
            generation: 1,
        },
        revision: 1,
        offer_index: 0,
        item: 42,
        side: NpcTradeSide::Sell,
        count: 1,
        price: 1_009_999,
    };
    assert!(shop.valid_amount(quote, 1));
    assert!(!shop.valid_amount(quote, 2));
    assert!(shop.valid_amount(
        Quote {
            side: NpcTradeSide::Buy,
            price: u32::MAX,
            ..quote
        },
        100
    ));
    let backpack = ItemEntry {
        appearance_id: 0,
        handle: std::num::NonZeroU64::new(1).ok_or("handle")?,
        item_definition_ref: std::num::NonZeroU32::new(10).ok_or("item")?,
        count: std::num::NonZeroU32::new(1).ok_or("count")?,
        sub_type: 0,
    };
    shop.inventory = Some(CharacterInventory {
        main_backpack: Some(backpack),
        entries: vec![ItemEntry {
            handle: std::num::NonZeroU64::new(2).ok_or("entry")?,
            ..backpack
        }],
        ..Default::default()
    });
    assert_eq!(shop.free_slots(), None);
    shop.containers.views.push(ContainerView {
        view_id: 0,
        container_handle: backpack.handle,
        parent_handle: None,
        capacity: 8,
        entries: vec![],
        browse: None,
    });
    assert_eq!(shop.free_slots(), Some(7));
    if let Some(inventory) = shop.inventory.as_mut() {
        inventory.entries.clear();
    }
    assert_eq!(shop.free_slots(), Some(8));
    Ok(())
}

#[test]
fn npc_shop_identical_offers_keep_the_later_server_index() -> Result<(), String> {
    let mut shop = LiveShop {
        selected: true,
        ..Default::default()
    };
    let offer = npc_service::NpcOffer {
        item_definition_ref: 42,
        side: NpcTradeSide::Buy,
        count: 1,
        unit_price: 2,
    };
    shop.apply_window(npc_service::NpcTradeWindow {
        open: Some((
            EntityRef {
                identity: [3; 16],
                generation: 1,
            },
            8,
        )),
        offers: vec![offer, offer],
        details: vec![
            npc_service::NpcQuoteDetails {
                nested_sell_units: 0,
                name: "beer".into(),
                packed: None,
                maximum_quantity: 1,
            },
            npc_service::NpcQuoteDetails {
                nested_sell_units: 0,
                name: "wine".into(),
                packed: None,
                maximum_quantity: 2,
            },
        ],
    });
    let quote = shop.quotes()[1];
    assert_eq!(shop.quote_name(quote), Some("wine"));
    assert_eq!(shop.maximum_amount(quote), 2);
    assert_eq!(
        shop.filtered_quotes(Some(NpcTradeSide::Buy), "wine"),
        vec![quote]
    );
    assert_eq!(shop.look(quote).ok_or("look")?.offer_index, 1);
    assert_eq!(shop.trade(quote, 2).ok_or("buy")?.offer_index, 1);
    Ok(())
}

#[test]
fn npc_shop_full_backpack_can_pay_with_its_last_coin_stack()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::npc_shop::{
        CharacterInventory, ItemEntry, container_tree::ContainerView, resources::ResourceBalances,
    };
    let backpack = ItemEntry {
        appearance_id: 0,
        handle: 1.try_into()?,
        item_definition_ref: 10.try_into()?,
        count: 1.try_into()?,
        sub_type: 0,
    };
    let mut shop = LiveShop {
        selected: true,
        inventory: Some(CharacterInventory {
            main_backpack: Some(backpack),
            entries: vec![ItemEntry {
                appearance_id: 3031,
                handle: 2.try_into()?,
                item_definition_ref: 11.try_into()?,
                count: 2.try_into()?,
                ..backpack
            }],
            ..Default::default()
        }),
        balances: Some(ResourceBalances {
            carried_gold: 2,
            ..Default::default()
        }),
        ..Default::default()
    };
    shop.containers.views.push(ContainerView {
        view_id: 0,
        container_handle: backpack.handle,
        parent_handle: None,
        capacity: 1,
        entries: vec![],
        browse: None,
    });
    shop.apply_window(npc_service::NpcTradeWindow {
        open: Some((
            EntityRef {
                identity: [3; 16],
                generation: 1,
            },
            8,
        )),
        offers: vec![npc_service::NpcOffer {
            item_definition_ref: 42,
            side: NpcTradeSide::Buy,
            count: 1,
            unit_price: 2,
        }],
        details: vec![],
    });
    let quote = shop.quotes()[0];
    assert_eq!(shop.free_slots(), Some(0));
    assert!(!shop.options.ignore_capacity);
    assert!(shop.can_trade(quote, 1));
    assert!(shop.trade(quote, 1).is_some());
    Ok(())
}

#[test]
fn a_successful_trade_says_nothing_of_its_own() {
    let mut shop = LiveShop {
        pending: true,
        feedback: "Too far away.".into(),
        ..Default::default()
    };
    shop.result(NpcIntentDisposition::Ok);
    assert!(!shop.pending);
    assert_eq!(shop.text().lines().nth(1), Some(""));
}

#[test]
fn a_settled_purchase_stays_with_its_merchant_and_ends_with_the_next_action() -> Result<(), String>
{
    let npc = |marker| EntityRef {
        identity: [marker; 16],
        generation: 1,
    };
    let window = |marker, revision| npc_service::NpcTradeWindow {
        details: Vec::new(),
        open: Some((npc(marker), revision)),
        offers: vec![npc_service::NpcOffer {
            item_definition_ref: 42,
            side: NpcTradeSide::Buy,
            count: 1,
            unit_price: 17,
        }],
    };
    let bought = Some("Bought 3 × item #42".to_owned());
    let buy = || -> Result<NpcShopPanel, String> {
        let mut panel = NpcShopPanel {
            selected: true,
            ..Default::default()
        };
        panel.live.selected = true;
        panel.live.attribution_selected = true;
        panel.live.apply_window(window(1, 1));
        let quote = panel.live.quotes()[0];
        panel.live.trade(quote, 3).ok_or("trade")?;
        panel.live.result(NpcIntentDisposition::Ok);
        Ok(panel)
    };
    let mut panel = buy()?;
    panel.live.apply_window(window(1, 2));
    assert_eq!(panel.live.purchase_text(), bought, "a new quote, same shop");
    panel.live.apply_window(Default::default());
    assert_eq!(panel.live.purchase_text(), bought);
    panel.live.apply_window(window(2, 1));
    assert_eq!(panel.live.purchase_text(), None);
    assert!(!panel.live.text().contains("Bought"));
    for action in [Intent::Look, Intent::SellAll] {
        let mut panel = buy()?;
        let quote = panel.live.quotes()[0];
        let look = panel.live.look(quote).ok_or("look")?;
        assert!(request(&mut panel, action(look)).is_some());
        assert_eq!(panel.live.purchase_text(), None);
    }
    Ok(())
}

/// The shop of one offer at 10 gold each, with these coins in the backpack.
fn paying(
    side: NpcTradeSide,
    coins: &[(u16, u32)],
    free_capacity: u32,
) -> Result<(LiveShop, Quote), String> {
    use oteryn_client_runtime::npc_shop::{CharacterInventory, ItemEntry};
    let mut shop = LiveShop {
        selected: true,
        options_selected: true,
        free_capacity: Some(free_capacity),
        ..Default::default()
    };
    shop.apply_window(npc_service::NpcTradeWindow {
        details: Vec::new(),
        open: Some((
            EntityRef {
                identity: [2; 16],
                generation: 1,
            },
            1,
        )),
        offers: vec![npc_service::NpcOffer {
            item_definition_ref: 42,
            side,
            count: 1,
            unit_price: 10,
        }],
    });
    shop.weights.insert(42, Some(100));
    let entries = (1..)
        .zip(coins)
        .map(|(handle, (appearance, count))| {
            Ok(ItemEntry {
                appearance_id: *appearance,
                handle: std::num::NonZeroU64::new(handle).ok_or("handle")?,
                item_definition_ref: std::num::NonZeroU32::new(u32::from(*appearance))
                    .ok_or("item")?,
                count: std::num::NonZeroU32::new(*count).ok_or("count")?,
                sub_type: 0,
            })
        })
        .collect::<Result<_, String>>()?;
    shop.inventory = Some(CharacterInventory {
        entries,
        ..Default::default()
    });
    let quote = shop.quotes().first().copied().ok_or("quote")?;
    Ok((shop, quote))
}

/// The server takes the coins before it weighs the goods, the bags and the change.
#[test]
fn a_purchase_counts_the_coins_paid_the_change_and_the_bags() -> Result<(), String> {
    // A hundred gold coins weigh as much as the ten goods they buy.
    let (shop, quote) = paying(NpcTradeSide::Buy, &[(3031, 100)], 0)?;
    assert_eq!(shop.purchase_limit(quote, Some(100)), 10);
    assert!(shop.can_trade(quote, 10));

    // A platinum coin brings back ninety gold coins of 0.1 oz.
    let (mut shop, quote) = paying(NpcTradeSide::Buy, &[(3035, 1)], 989)?;
    assert!(!shop.can_trade(quote, 1));
    shop.free_capacity = Some(990);
    assert!(shop.can_trade(quote, 1));

    // One bag costs 20 gold and weighs 18 oz.
    let (mut shop, quote) = paying(NpcTradeSide::Buy, &[], 2_000)?;
    assert!(shop.set_options(ShopOptions {
        buy_in_backpacks: true,
        ..Default::default()
    }));
    assert_eq!(shop.purchase_limit(quote, Some(50)), 2);
    assert!(!shop.can_trade(quote, 3));
    assert_eq!(shop.purchase_limit(quote, Some(40)), 2);
    assert_eq!(shop.purchase_limit(quote, Some(39)), 1);
    Ok(())
}

/// The bank pays what the coins do not; without either there is nothing to send.
#[test]
fn a_purchase_nobody_can_pay_for_is_not_offered() -> Result<(), String> {
    let (mut shop, quote) = paying(NpcTradeSide::Buy, &[], 100_000)?;
    for (carried_gold, bank_gold, offered) in [(0, 0, false), (4, 5, false), (4, 6, true)] {
        shop.balances = Some(ResourceBalances {
            carried_gold,
            bank_gold,
            ..Default::default()
        });
        assert_eq!(
            shop.can_trade(quote, 1),
            offered,
            "{carried_gold}+{bank_gold}"
        );
    }
    Ok(())
}

/// The option to sell worn items belongs to Sell All alone.
#[test]
fn an_ordinary_sale_does_not_count_the_worn_items() -> Result<(), String> {
    use oteryn_client_runtime::{
        equipment::{EquipmentSlot, EquippedItem},
        npc_shop::ItemEntry,
    };
    let (mut shop, _) = paying(NpcTradeSide::Sell, &[(3031, 2)], 0)?;
    let worn = ItemEntry {
        handle: std::num::NonZeroU64::new(9).ok_or("handle")?,
        ..*shop
            .inventory
            .as_ref()
            .and_then(|inventory| inventory.entries.first())
            .ok_or("coins")?
    };
    if let Some(inventory) = &mut shop.inventory {
        inventory.equipment.push(EquippedItem {
            slot: EquipmentSlot::LeftHand,
            item: worn,
        });
    }
    assert!(shop.set_options(ShopOptions {
        ignore_equipped: false,
        ..Default::default()
    }));
    assert_eq!(shop.sale_owned(3031), 4);
    assert_eq!(shop.backpack_owned(3031), 2);
    Ok(())
}

#[test]
fn a_sale_takes_from_the_bags_only_what_was_not_carried_outside() -> Result<(), String> {
    use oteryn_client_runtime::npc_shop::{CharacterInventory, ItemEntry};
    let carried = |count: u32| -> Result<CharacterInventory, String> {
        let count = std::num::NonZeroU32::new(count);
        Ok(CharacterInventory {
            entries: count
                .map(|count| -> Result<_, String> {
                    Ok(ItemEntry {
                        appearance_id: 0,
                        handle: std::num::NonZeroU64::new(1).ok_or("handle")?,
                        item_definition_ref: std::num::NonZeroU32::new(42).ok_or("item")?,
                        count,
                        sub_type: 0,
                    })
                })
                .transpose()?
                .into_iter()
                .collect(),
            ..Default::default()
        })
    };
    let offer = npc_service::NpcOffer {
        item_definition_ref: 42,
        side: NpcTradeSide::Sell,
        count: 1,
        unit_price: 2,
    };
    let details = npc_service::NpcQuoteDetails {
        nested_sell_units: 3,
        name: "cheese".into(),
        packed: None,
        maximum_quantity: 100,
    };
    // (sold, left outside the bags, left in the bags): five outside and three in the bags.
    for (sold, outside, nested) in [(2, 3, 3), (6, 0, 2), (8, 0, 0), (2, 5, 1)] {
        let mut shop = LiveShop {
            selected: true,
            inventory: Some(carried(5)?),
            ..Default::default()
        };
        shop.apply_window(npc_service::NpcTradeWindow {
            open: Some((
                EntityRef {
                    identity: [3; 16],
                    generation: 1,
                },
                8,
            )),
            offers: vec![offer, offer],
            details: vec![details.clone(), details.clone()],
        });
        shop.settle_sale(42, sold, Some(&carried(outside)?));
        for row in &shop.window.details {
            assert_eq!(row.nested_sell_units, nested, "sold {sold}");
        }
        shop.settle_sale(99, 1, None);
        assert_eq!(shop.window.details[0].nested_sell_units, nested);
    }
    Ok(())
}
