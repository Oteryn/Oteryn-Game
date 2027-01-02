//! Buying, selling and talking as the player does it: pointer and keys in the whole client.
use super::*;
use crate::{
    bevy_shell::click_harness::{Client, SIZES, TestResult, actor, scenario, show_actors},
    combat_input::PlayCommand,
    play::{Outbox, feature_0007_chat::protocol::bevy_chat_fixture},
};
use bevy::{
    input::{ButtonState, keyboard::Key},
    ui::{InteractionDisabled, UiGlobalTransform},
};
use oteryn_client_runtime::npc_shop::npc_shop::NpcShopAction;
use oteryn_client_ui::chat::ChannelTab;
use oteryn_renderer::TileCoord;
use oteryn_session::{
    AppliedDelta, CharacterInventory, EntityKind, EntityRef, ItemEntry, SessionEvent,
    item_movement::{EquipmentSlot, EquippedItem},
    npc_service::{
        self, NpcConversation, NpcConversationState, NpcOffer, NpcQuoteDetails, NpcTradeIntent,
        NpcTradeWindow,
    },
};

mod batch32_right_click;
mod batch34_goods;
mod batch34_talk;
mod batch35_choice;
mod batch36_window;
mod menus;

const NPC: EntityRef = EntityRef {
    identity: [9; 16],
    generation: 2,
};
const REVISION: u64 = 7;
const MACE: u32 = 3286;
const HELMET: u32 = 3351;
/// The server's limit of one sale of a stack, far above what the character carries.
const SALE_LIMIT: u32 = 100;

fn delta<T>(sequence: u64, value: T) -> AppliedDelta<T> {
    AppliedDelta {
        server_sequence: sequence,
        base_revision: sequence.saturating_sub(1),
        new_revision: sequence,
        value,
    }
}

/// Opens the shop from the bytes the server sends.
fn shop(outbox: &Outbox, goods: &[(&str, u32, NpcTradeSide, u32)]) -> TestResult {
    let window = NpcTradeWindow {
        details: goods
            .iter()
            .map(|(name, ..)| NpcQuoteDetails {
                nested_sell_units: 0,
                name: (*name).to_owned(),
                maximum_quantity: SALE_LIMIT,
                packed: None,
            })
            .collect(),
        open: Some((NPC, REVISION)),
        offers: goods
            .iter()
            .map(|(_, item, side, price)| NpcOffer {
                item_definition_ref: *item,
                side: *side,
                count: 1,
                unit_price: *price,
            })
            .collect(),
    };
    let frame = npc_service::encode_npc_trade_window_for(&window, true)
        .map_err(|error| format!("{error:?}"))?;
    let window = npc_service::decode_npc_trade_window_for(&frame, true)
        .map_err(|error| format!("{error:?}"))?;
    outbox.bevy_npc_shop_supported();
    outbox.push(vec![SessionEvent::NpcTradeWindow(delta(REVISION, window))]);
    Ok(())
}

fn item(handle: u64, reference: u32, count: u32) -> TestResult<ItemEntry> {
    Ok(ItemEntry {
        appearance_id: 0,
        handle: handle.try_into()?,
        item_definition_ref: reference.try_into()?,
        count: count.try_into()?,
        sub_type: 0,
    })
}

/// Carries `maces` maces; one more mace and the only helmet are worn.
fn inventory(outbox: &Outbox, sequence: u64, maces: u32) -> TestResult {
    let entries = if maces == 0 {
        Vec::new()
    } else {
        vec![item(2, MACE, maces)?]
    };
    let equipment = vec![
        EquippedItem {
            slot: EquipmentSlot::Head,
            item: item(3, HELMET, 1)?,
        },
        EquippedItem {
            slot: EquipmentSlot::LeftHand,
            item: item(4, MACE, 1)?,
        },
    ];
    outbox.push(vec![SessionEvent::Inventory(delta(
        sequence,
        CharacterInventory {
            main_backpack: Some(item(1, 2854, 1)?),
            entries,
            equipment,
        },
    ))]);
    Ok(())
}

fn control(app: &mut App, wanted: impl Fn(Kind) -> bool) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Action)>()
        .iter(world)
        .find_map(|(entity, action)| wanted(action.kind).then_some(entity))
}

fn named(app: &mut App, wanted: &str) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Name)>()
        .iter(world)
        .find_map(|(entity, name)| (name.as_str() == wanted).then_some(entity))
}

/// The offer the player sees on this line of the list, counted from the top.
fn line(app: &mut App, index: usize) -> Option<Entity> {
    let world = app.world_mut();
    let mut rows: Vec<_> = world
        .query::<(Entity, &Action, &UiGlobalTransform)>()
        .iter(world)
        .filter(|(_, action, _)| matches!(action.kind, Kind::Select(_)))
        .map(|(entity, _, place)| (entity, place.translation.y))
        .collect();
    rows.sort_by(|(_, a), (_, b)| a.total_cmp(b));
    rows.get(index).map(|(entity, _)| *entity)
}

fn step_up(client: &mut Client, held: Option<(KeyCode, Key)>, times: u32) -> TestResult {
    if let Some((code, key)) = &held {
        client.key(*code, key.clone(), ButtonState::Pressed)?;
    }
    for _ in 0..times {
        client.click("increase amount", |app| {
            named(app, "npc-shop.quantity-increase")
        })?;
    }
    if let Some((code, key)) = held {
        client.key(code, key, ButtonState::Released)?;
    }
    Ok(())
}

fn trade(client: &mut Client) -> TestResult<NpcTradeIntent> {
    client.click("trade", |app| {
        control(app, |kind| matches!(kind, Kind::Trade))
    })?;
    client.command("trade", |command| match command {
        PlayCommand::NpcTrade(command) => Some(command.intent),
        _ => None,
    })
}

#[test]
fn buying_twenty_five_of_the_third_item_sends_that_item_amount_and_price() -> TestResult {
    scenario(|| {
        for size in SIZES {
            // Listed by name: backpack, rope, shovel, torch. The third line is not the third offer.
            let mut client = Client::new(size, |_, outbox| {
                shop(
                    outbox,
                    &[
                        ("shovel", 3457, NpcTradeSide::Buy, 10),
                        ("torch", 2920, NpcTradeSide::Buy, 2),
                        ("backpack", 2854, NpcTradeSide::Buy, 20),
                        ("rope", 3003, NpcTradeSide::Buy, 50),
                    ],
                )
            })?;
            client.click("the third item", |app| line(app, 2))?;
            // 1 + 2 * 10 + 4 = 25.
            step_up(&mut client, Some((KeyCode::ShiftLeft, Key::Shift)), 2)?;
            step_up(&mut client, None, 4)?;
            client.wait("the price of 25 shovels", |app| {
                let world = app.world_mut();
                world
                    .query::<&Text>()
                    .iter(world)
                    .any(|text| text.0 == "250")
            })?;
            assert_eq!(
                trade(&mut client)?,
                NpcTradeIntent {
                    npc_actor: NPC,
                    catalogue_revision: REVISION,
                    offer_index: 0,
                    side: NpcTradeSide::Buy,
                    quantity: 25,
                    expected_unit_price: 10,
                }
            );
        }
        Ok(())
    })
}

const SALES: [(&str, u32, NpcTradeSide, u32); 3] = [
    ("torch", 2920, NpcTradeSide::Buy, 2),
    ("helmet", HELMET, NpcTradeSide::Sell, 150),
    ("mace", MACE, NpcTradeSide::Sell, 30),
];

fn sell_tab(size: [u32; 2]) -> TestResult<Client> {
    let mut client = Client::new(size, |_, outbox| {
        inventory(outbox, 1, 3)?;
        shop(outbox, &SALES)
    })?;
    client.click("sell tab", |app| {
        control(app, |kind| matches!(kind, Kind::Side(NpcTradeSide::Sell)))
    })?;
    Ok(client)
}

#[test]
fn sell_all_sells_the_carried_items_and_leaves_the_worn_ones() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = sell_tab(size)?;
            let sell_all = |app: &mut App| control(app, |kind| matches!(kind, Kind::SellAll));
            // The hint names what is sold, for how much and the sum.
            client.wait("the hint of Sell all", |app| {
                sell_all(app)
                    .and_then(|entity| app.world().get::<HoverText>(entity))
                    .is_some_and(|hint| hint.0 == "3 mace (90 gold)\nTotal: 90 gold")
            })?;
            client.click("sell all", sell_all)?;
            let sale = client.command("sell all", |command| match command {
                PlayCommand::NpcShop(command) => Some(command.0),
                _ => None,
            })?;
            assert_eq!(sale.offer_index, 2, "only the mace is carried");
            assert_eq!(sale.action, NpcShopAction::SellAll);
            assert_eq!(sale.side, NpcTradeSide::Sell);
            assert_eq!(sale.expected_unit_price, 30);
            // The maces are gone; the worn mace and helmet stay.
            inventory(&client.outbox, 2, 0)?;
            client.outbox.bevy_npc_sale_accepted();
            client.wait("nothing left to sell", |app| {
                sell_all(app)
                    .is_some_and(|entity| app.world().get::<InteractionDisabled>(entity).is_some())
                    && app
                        .world()
                        .non_send::<HostOwner>()
                        .play
                        .as_ref()
                        .is_some_and(|play| !play.link.npc_shop_panel().pending)
            })?;
            while let Ok(command) = client.commands.try_recv() {
                assert!(
                    !matches!(command, PlayCommand::NpcShop(_)),
                    "a worn item was offered: {command:?}"
                );
            }
        }
        Ok(())
    })
}

/// The reference stops the sell amount at the carried count (`getSellQuantity`).
#[test]
fn the_largest_sell_amount_is_the_carried_count() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = sell_tab(size)?;
            client.click("mace", |app| {
                control(
                    app,
                    |kind| matches!(kind, Kind::Select(quote) if quote.item == MACE),
                )
            })?;
            step_up(&mut client, Some((KeyCode::ControlLeft, Key::Control)), 1)?;
            let sale = trade(&mut client)?;
            assert_eq!((sale.side, sale.offer_index), (NpcTradeSide::Sell, 2));
            assert_eq!(sale.quantity, 3, "three maces are carried, one is worn");
        }
        Ok(())
    })
}

fn conversation(outbox: &Outbox, sequence: u64, reply: &str) -> TestResult {
    let frame = npc_service::encode_npc_conversation(&NpcConversation {
        open: Some((NPC, NpcConversationState::Open)),
        lines: vec![reply.to_owned()],
    })
    .map_err(|error| format!("{error:?}"))?;
    let value =
        npc_service::decode_npc_conversation(&frame).map_err(|error| format!("{error:?}"))?;
    outbox.push(vec![SessionEvent::NpcConversation(delta(sequence, value))]);
    outbox.bevy_npc_dialogue_result(oteryn_session::NpcIntentDisposition::Ok);
    Ok(())
}

/// The next line said to the NPC; a line in the normal chat is an error.
fn said_to_npc(client: &mut Client) -> TestResult<String> {
    let mut chat = Vec::new();
    let intent = client.command("NPC talk", |command| match command {
        PlayCommand::NpcTalk(intent) => Some(intent),
        PlayCommand::ChatPublic(_)
        | PlayCommand::ChatComposer(..)
        | PlayCommand::MovementSpeech(_)
        | PlayCommand::ChatGuildGuest { .. } => {
            chat.push(format!("{command:?}"));
            None
        }
        _ => None,
    })?;
    assert!(chat.is_empty(), "sent to the normal chat: {chat:?}");
    assert_eq!(intent.npc_actor, NPC);
    Ok(intent.text)
}

#[test]
fn the_talk_with_an_npc_is_in_the_npcs_tab_and_over_its_head() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |owner, outbox| {
                bevy_chat_fixture(outbox, oteryn_session::ChatRoomSet::default(), Vec::new());
                outbox.bevy_npc_dialogue_supported();
                let norma = vec![actor(EntityKind::Npc, NPC, "Norma", [101, 100])];
                outbox.bevy_nearby(norma.clone());
                show_actors(owner, norma)
            })?;
            client.right_click_tile(TileCoord::new(101, 100))?;
            client.choose("Talk")?;
            assert_eq!(said_to_npc(&mut client)?, "hi");
            conversation(&client.outbox, 1, "Hello! Ask me about my {job}.")?;
            // The answer is over the head of the NPC and opens the tab and the window.
            client.wait("the words over the NPC", |app| {
                let world = app.world_mut();
                world
                    .query::<(&Text2d, &TextColor)>()
                    .iter(world)
                    .any(|(text, colour)| {
                        text.0 == "Norma says:\nHello! Ask me about my job."
                            && colour.0 == Color::srgb_u8(95, 247, 247)
                    })
            })?;
            client.wait("the window of the talk", |app| {
                let world = app.world_mut();
                world.query::<&Panel>().iter(world).count() == 1
            })?;
            let console = client.link()?.chat_panel().console;
            assert_eq!(console.current, Some(ChannelTab::Npc));
            client.type_text(&[
                (KeyCode::KeyJ, "j"),
                (KeyCode::KeyO, "o"),
                (KeyCode::KeyB, "b"),
            ])?;
            client.key(KeyCode::Enter, Key::Enter, ButtonState::Pressed)?;
            client.key(KeyCode::Enter, Key::Enter, ButtonState::Released)?;
            assert_eq!(said_to_npc(&mut client)?, "job");
            let said: Vec<_> = client
                .link()?
                .chat_panel()
                .console
                .npc_log
                .into_iter()
                .map(|entry| (entry.own, entry.text))
                .collect();
            assert_eq!(
                said,
                [
                    (true, "hi".to_owned()),
                    (false, "Hello! Ask me about my {job}.".to_owned()),
                    (true, "job".to_owned()),
                ]
            );
            while let Ok(command) = client.commands.try_recv() {
                assert!(
                    !matches!(
                        command,
                        PlayCommand::NpcTalk(_)
                            | PlayCommand::ChatPublic(_)
                            | PlayCommand::ChatComposer(..)
                    ),
                    "sent twice: {command:?}"
                );
            }
        }
        Ok(())
    })
}
