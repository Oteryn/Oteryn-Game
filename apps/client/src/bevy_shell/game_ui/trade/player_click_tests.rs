//! Offering an item and accepting a trade as the player does it, in the whole client.
use super::*;
use crate::{
    bevy_shell::click_harness::{Client, SIZES, TestResult, actor, scenario, show_actors},
    combat_input::PlayCommand,
    play::Outbox,
};
use bevy::{input::ButtonState, ui_widgets::Button};
use oteryn_client_runtime::player_trade::player_trade;
use oteryn_renderer::TileCoord;
use oteryn_session::{
    AppliedDelta, CharacterInventory, EntityKind, EntityRef, ItemEntry, SessionEvent,
};

const PARTNER: EntityRef = EntityRef {
    identity: [4; 16],
    generation: 8,
};
const BYSTANDER: EntityRef = EntityRef {
    identity: [5; 16],
    generation: 3,
};
const FIRST: [u8; 16] = [3; 16];
const CHANGED: [u8; 16] = [6; 16];

fn delta<T>(sequence: u64, value: T) -> AppliedDelta<T> {
    AppliedDelta {
        server_sequence: sequence,
        base_revision: sequence.saturating_sub(1),
        new_revision: sequence,
        value,
    }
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

fn captioned(app: &mut App, caption: &str) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<(Entity, &Children), (With<Button>, With<Action>)>()
        .iter(world)
        .find(|(_, children)| {
            children.iter().any(|child| {
                world
                    .get::<Text>(child)
                    .is_some_and(|text| text.0 == caption)
            })
        })
        .map(|(entity, _)| entity)
}

/// The intent in the bytes that leave the client.
fn sent(client: &mut Client) -> TestResult<player_trade::Intent> {
    let payload = client.command("player trade", |command| match command {
        PlayCommand::PlayerTrade(command) => Some(command.payload),
        _ => None,
    })?;
    player_trade::decode_intent(&payload).map_err(|error| format!("{error:?}").into())
}

/// The trade opens below the other widgets, so the player scrolls the sidebar to it.
#[test]
fn the_chosen_item_is_offered_to_the_clicked_player() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |owner, outbox| {
                outbox.bevy_trade_initialize(None);
                outbox.push(vec![SessionEvent::Inventory(delta(
                    1,
                    CharacterInventory {
                        main_backpack: Some(item(11, 2854, 1)?),
                        entries: vec![item(12, 3286, 2)?, item(13, 3031, 5)?],
                        equipment: Vec::new(),
                    },
                ))]);
                show_actors(
                    owner,
                    vec![
                        actor(EntityKind::Player, BYSTANDER, "Bystander", [99, 100]),
                        actor(EntityKind::Player, PARTNER, "Partner", [101, 100]),
                    ],
                )
            })?;
            client.right_click_tile(TileCoord::new(101, 100))?;
            client.choose("Trade with Partner")?;
            let coins = |app: &mut App| captioned(app, "Backpack x5");
            client.scroll_sidebar_to("the five coins", coins)?;
            client.click("the five coins", coins)?;
            let offer = |app: &mut App| captioned(app, "Offer selected");
            client.scroll_sidebar_to("offer", offer)?;
            client.click("offer", offer)?;
            assert_eq!(
                sent(&mut client)?,
                player_trade::Intent::Offer {
                    partner: PARTNER,
                    item: 13,
                }
            );
        }
        Ok(())
    })
}

fn both_offers(trade_id: [u8; 16], counter_count: u32) -> TestResult<player_trade::State> {
    let offer = |definition, count| player_trade::Offer {
        appearance_id: None,
        definition,
        count,
        sub_type: 0,
    };
    let state = player_trade::State {
        trade_id: Some(trade_id),
        partner: Some(PARTNER),
        own: Some(offer(3286, 1)),
        counter: Some(offer(3031, counter_count)),
        phase: 2,
        reason: 0,
        ..default()
    };
    let frame = player_trade::encode_state(&state).map_err(|error| format!("{error:?}"))?;
    player_trade::decode_state(&frame).map_err(|error| format!("{error:?}").into())
}

fn publish(outbox: &Outbox, sequence: u64, state: player_trade::State) {
    outbox.push(vec![SessionEvent::PlayerTrade(delta(sequence, state))]);
}

#[test]
fn accept_never_takes_a_counter_offer_that_changed_under_the_pointer() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                outbox.bevy_trade_initialize(Some(both_offers(FIRST, 100)?));
                Ok(())
            })?;
            let accept = |app: &mut App| captioned(app, "Accept");
            client.scroll_sidebar_to("accept", accept)?;
            client.reach("accept", accept)?;
            client.hold(ButtonState::Pressed)?;
            // The partner swaps 100 coins for one while the button is held down.
            publish(&client.outbox, 2, both_offers(CHANGED, 1)?);
            client.app.update();
            client.hold(ButtonState::Released)?;
            client.app.update();
            while let Ok(command) = client.commands.try_recv() {
                assert!(
                    !matches!(command, PlayCommand::PlayerTrade(_)),
                    "accepted an offer the player had not seen: {command:?}"
                );
            }
            // A new click takes the offer that is on the screen now.
            client.scroll_sidebar_to("accept", accept)?;
            client.click("accept", accept)?;
            assert_eq!(
                sent(&mut client)?,
                player_trade::Intent::Accept { trade_id: CHANGED }
            );
        }
        Ok(())
    })
}

/// The words of the server may be empty while only the acceptance changes.
#[test]
fn the_trade_tells_that_the_partner_accepted() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, outbox| {
            outbox.bevy_trade_initialize(Some(both_offers(FIRST, 1)?));
            Ok(())
        })?;
        let told = |app: &mut App| {
            let world = app.world_mut();
            world
                .query::<&Text>()
                .iter(world)
                .any(|text| text.0.contains("The other player has accepted the trade."))
        };
        client.app.update();
        assert!(!told(&mut client.app));
        let accepted = player_trade::State {
            accepted: [false, true],
            ..both_offers(FIRST, 1)?
        };
        publish(&client.outbox, 2, accepted);
        client.wait("the acceptance", told)
    })
}

fn cell(app: &mut App, kind: Kind) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<(Entity, &Action), With<OfferSlot>>()
        .iter(world)
        .find_map(|(entity, action)| (action.kind == kind).then_some(entity))
}

/// A click on a cell looks at the item in it; Accept stands greyed until the partner offers.
#[test]
fn a_click_on_a_held_item_looks_at_it_and_accept_waits_for_the_partner() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut ready = both_offers(FIRST, 1)?;
            let own = ready.own.ok_or("own offer")?;
            let held = player_trade::Offer {
                definition: 42,
                count: 7,
                ..own
            };
            ready.contents[0] = vec![
                player_trade::ContentsItem {
                    item: own,
                    parent: None,
                    name: "backpack".into(),
                },
                player_trade::ContentsItem {
                    item: held,
                    parent: Some(0),
                    name: "fish".into(),
                },
            ];
            let waiting = player_trade::State {
                trade_id: None,
                counter: None,
                contents: Default::default(),
                phase: 1,
                ..ready.clone()
            };
            let mut client = Client::new(size, |_, outbox| {
                outbox.bevy_trade_initialize(Some(waiting));
                Ok(())
            })?;
            let accept = |app: &mut App| captioned(app, "Accept");
            client.scroll_sidebar_to("accept", accept)?;
            let (greyed, place) = client.shown("the greyed accept", accept)?;
            assert!(
                client
                    .app
                    .world()
                    .get::<bevy::ui::InteractionDisabled>(greyed)
                    .is_some()
            );
            client.player_click_at(place.center())?;
            client.app.update();
            while let Ok(command) = client.commands.try_recv() {
                assert!(
                    !matches!(command, PlayCommand::PlayerTrade(_)),
                    "accepted without an offer of the partner: {command:?}"
                );
            }

            client.link()?.bevy_item_details_selected(true);
            publish(&client.outbox, 2, ready);
            client.app.update();
            let fish = |app: &mut App| cell(app, Kind::Inspect(false, 1));
            client.scroll_sidebar_to("the fish", fish)?;
            client.click("the fish", fish)?;
            let payload = client.command("the look at the fish", |command| match command {
                PlayCommand::ServerMechanic(command) if command.capability == 132 => {
                    Some(command.payload)
                }
                _ => None,
            })?;
            assert_eq!(
                oteryn_client_ui::inspection::decode_request(&payload)
                    .map_err(|error| format!("{error:?}"))?,
                oteryn_client_ui::inspection::Request::Trade {
                    counter: false,
                    index: 1
                }
            );
        }
        Ok(())
    })
}

/// Before the partner offers, the player already looks at the item both see in the window
/// (`playertrade.lua` puts the look on every cell).
#[test]
fn a_click_on_the_first_item_looks_at_it_before_the_partner_offers() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut offered = both_offers(FIRST, 1)?;
            let own = offered.own.ok_or("own offer")?;
            offered.trade_id = None;
            offered.counter = None;
            offered.phase = 1;
            offered.contents[0] = vec![player_trade::ContentsItem {
                item: own,
                parent: None,
                name: "mace".into(),
            }];
            let mut client = Client::new(size, |_, outbox| {
                outbox.bevy_trade_initialize(Some(offered));
                Ok(())
            })?;
            client.link()?.bevy_item_details_selected(true);
            let mace = |app: &mut App| {
                let world = app.world_mut();
                world
                    .query_filtered::<Entity, (With<OfferSlot>, With<Button>)>()
                    .iter(world)
                    .next()
            };
            client.scroll_sidebar_to("the offered mace", mace)?;
            client.click("the offered mace", mace)?;
            let payload = client.command("the look at the mace", |command| match command {
                PlayCommand::ServerMechanic(command) if command.capability == 132 => {
                    Some(command.payload)
                }
                _ => None,
            })?;
            assert_eq!(
                oteryn_client_ui::inspection::decode_request(&payload)
                    .map_err(|error| format!("{error:?}"))?,
                oteryn_client_ui::inspection::Request::Trade {
                    counter: false,
                    index: 0
                }
            );
        }
        Ok(())
    })
}
