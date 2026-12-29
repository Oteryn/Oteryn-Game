//! The "Buy with Backpack" option from its tick to the price shown and the purchase sent.
use super::*;
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, scenario},
    game_ui::live_client_tests::Live,
};
use oteryn_session::{
    CharacterInventory, EntityRef, ItemEntry,
    npc_service::{self, COMMAND_TYPE_NPC_TRADE_INTENT, NpcOffer, NpcTradeIntent, NpcTradeWindow},
    test_support::wire::{DomainSnapshot, item_view},
};

const CATALOGUE: u64 = 7;
const PRICE: u32 = 12;
/// `getItemPrice` of the reference adds 20 gold for a backpack.
const WITH_BACKPACK: u32 = PRICE + 20;

fn npc() -> EntityRef {
    let mut identity = [9; 16];
    identity[6] = 0x70;
    identity[8] = 0x80;
    EntityRef {
        identity,
        generation: 2,
    }
}

fn open_shop(size: [u32; 2]) -> TestResult<Live> {
    let inventory = CharacterInventory {
        main_backpack: Some(ItemEntry {
            appearance_id: 0,
            handle: 31.try_into()?,
            item_definition_ref: 100.try_into()?,
            count: 1.try_into()?,
            sub_type: 0,
        }),
        ..Default::default()
    };
    let inventory = item_view::encode_character_inventory_with_equip_drop(&inventory, true)
        .map_err(|error| format!("{error:?}"))?;
    let domain = |domain_id, payload| DomainSnapshot {
        domain_id,
        revision: 1,
        snapshot_type: 1,
        payload,
    };
    let mut live = Live::new(
        size,
        &[3, 4, 6, 12, 81, 589],
        &[domain(7, &[]), domain(8, &[]), domain(9, &inventory)],
    )?;
    let window = NpcTradeWindow {
        details: vec![],
        open: Some((npc(), CATALOGUE)),
        offers: vec![NpcOffer {
            item_definition_ref: 42,
            side: NpcTradeSide::Buy,
            count: 1,
            unit_price: PRICE,
        }],
    };
    let payload =
        npc_service::encode_npc_trade_window(&window).map_err(|error| format!("{error:?}"))?;
    live.server.push(8, 1, 1, &payload)?;
    Ok(live)
}

fn price(client: &mut Client, gold: u32) -> TestResult {
    let wanted = format!("1 items; {gold} gold");
    client.wait(&wanted, |app| {
        let label = app
            .world()
            .resource::<State>()
            .widgets
            .map(|widgets| widgets.price);
        label
            .and_then(|label| app.world().get::<Text>(label))
            .is_some_and(|text| text.0.starts_with(&wanted))
    })
}

fn control(app: &mut App, wanted: impl Fn(Kind) -> bool) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Action)>()
        .iter(world)
        .find_map(|(entity, action)| wanted(action.kind).then_some(entity))
}

#[test]
fn ticking_buy_in_backpacks_raises_the_price_and_flags_the_purchase() -> TestResult {
    scenario(|| {
        for size in SIZES {
            for ticked in [false, true] {
                let mut live = open_shop(size)?;
                live.client.click("the offer", |app| {
                    control(app, |kind| matches!(kind, Kind::Select(_)))
                })?;
                price(&mut live.client, PRICE)?;
                if ticked {
                    live.client.click_scrolled("Options", |app| {
                        control(app, |kind| matches!(kind, Kind::Options))
                    })?;
                    live.client.choose("Buy with Backpack")?;
                    price(&mut live.client, WITH_BACKPACK)?;
                }
                live.client.click("buy", |app| {
                    control(app, |kind| matches!(kind, Kind::Trade))
                })?;
                // The flag travels beside the unit price, which stays the price of the item.
                let intent = NpcTradeIntent {
                    npc_actor: npc(),
                    catalogue_revision: CATALOGUE,
                    offer_index: 0,
                    side: NpcTradeSide::Buy,
                    quantity: 1,
                    expected_unit_price: PRICE,
                };
                let payload = npc_service::encode_npc_trade_intent_for(&intent, ticked)
                    .map_err(|error| format!("{error:?}"))?;
                live.server
                    .command(1, COMMAND_TYPE_NPC_TRADE_INTENT, &payload)?;
            }
        }
        Ok(())
    })
}
