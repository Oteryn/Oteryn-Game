//! What Sell acts on when the goods are gone, what counts as carried, and refusals on the screen.
use super::*;
use oteryn_session::container_tree::{ContainerView, ContainerViews};

const SHOVEL: u32 = 3457;
const GOODS: [(&str, u32, NpcTradeSide, u32); 2] = [
    ("mace", MACE, NpcTradeSide::Sell, 30),
    ("shovel", SHOVEL, NpcTradeSide::Sell, 2),
];
const BAG: u64 = 9;
const BAG_LOOK: u16 = 2853;

fn carried(outbox: &Outbox, sequence: u64, entries: Vec<ItemEntry>) -> TestResult {
    outbox.push(vec![SessionEvent::Inventory(delta(
        sequence,
        CharacterInventory {
            main_backpack: Some(item(1, 2854, 1)?),
            entries,
            equipment: Vec::new(),
        },
    ))]);
    Ok(())
}

/// The shop with the maces chosen, as it opens.
fn maces_chosen(size: [u32; 2]) -> TestResult<Client> {
    let mut client = Client::new(size, |_, outbox| {
        carried(outbox, 1, vec![item(2, MACE, 3)?, item(3, SHOVEL, 2)?])?;
        shop(outbox, &GOODS)
    })?;
    client.wait("the maces chosen", |app| chosen(app) == Some(MACE))?;
    Ok(client)
}

fn chosen(app: &App) -> Option<u32> {
    app.world()
        .resource::<State>()
        .selection
        .map(|quote| quote.item)
}

fn sell(app: &mut App) -> Option<Entity> {
    control(app, |kind| matches!(kind, Kind::Trade))
}

fn reads(app: &mut App, wanted: &str) -> bool {
    let world = app.world_mut();
    world
        .query::<&Text>()
        .iter(world)
        .any(|text| text.0.contains(wanted))
}

fn nothing_sold(client: &mut Client) {
    for _ in 0..3 {
        client.app.update();
    }
    while let Ok(command) = client.commands.try_recv() {
        assert!(
            !matches!(command, PlayCommand::NpcTrade(_)),
            "sold goods the player did not choose: {command:?}"
        );
    }
}

/// After the choice moved to the shovels, only a click on them makes them for sale.
fn shovels_sell_once_chosen(client: &mut Client) -> TestResult {
    client.click("the shovels", |app| {
        control(
            app,
            |kind| matches!(kind, Kind::Select(quote) if quote.item == SHOVEL),
        )
    })?;
    let sale = trade(client)?;
    assert_eq!((sale.offer_index, sale.quantity), (1, 2));
    Ok(())
}

/// `filterTradeList` of `npc_trader.lua` moves the choice to the first goods that are left.
#[test]
fn sell_held_while_the_goods_go_does_not_sell_the_next_goods() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = maces_chosen(size)?;
            client.hold_down("sell", sell)?;
            carried(&client.outbox, 2, vec![item(3, SHOVEL, 2)?])?;
            client.wait("the choice on the shovels", |app| {
                chosen(app) == Some(SHOVEL)
            })?;
            client.drop_held()?;
            nothing_sold(&mut client);
            assert!(reads(&mut client.app, "Choose the goods to sell."));
            shovels_sell_once_chosen(&mut client)?;
        }
        Ok(())
    })
}

#[test]
fn a_second_click_after_the_last_sale_does_not_sell_the_next_goods() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = maces_chosen(size)?;
            let sale = trade(&mut client)?;
            assert_eq!((sale.offer_index, sale.quantity), (0, 3));
            carried(&client.outbox, 2, vec![item(3, SHOVEL, 2)?])?;
            client.outbox.bevy_npc_trade_accepted();
            client.wait("the choice on the shovels", |app| {
                chosen(app) == Some(SHOVEL)
            })?;
            // The pointer still stands on Sell.
            client.hold(ButtonState::Pressed)?;
            client.hold(ButtonState::Released)?;
            nothing_sold(&mut client);
            shovels_sell_once_chosen(&mut client)?;
        }
        Ok(())
    })
}

fn amount_field(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Field)>()
        .iter(world)
        .find_map(|(entity, field)| (*field == Field::Amount).then_some(entity))
}

fn amount(app: &mut App) -> Option<String> {
    let field = amount_field(app)?;
    app.world()
        .get::<EditableText>(field)
        .map(|text| text.value().to_string())
}

/// The server sells out of every bag in the backpack (`npc_trade.rs`).
#[test]
fn a_sale_counts_the_open_bags_and_lets_a_closed_bag_hold_more() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let bag = ItemEntry {
                appearance_id: BAG_LOOK,
                ..item(BAG, 2853, 1)?
            };
            let mut client = Client::new(size, |owner, outbox| {
                owner
                    .play
                    .as_mut()
                    .ok_or("play")?
                    .view
                    .fixture_container(BAG_LOOK);
                carried(outbox, 1, vec![bag, item(2, MACE, 1)?])?;
                shop(outbox, &GOODS)
            })?;
            client.wait("the mace that is seen", |app| {
                chosen(app) == Some(MACE) && amount(app).as_deref() == Some("1")
            })?;
            // The player knows of four more in the closed bag.
            client.option_type("the amount", amount_field, "5")?;
            assert_eq!(trade(&mut client)?.quantity, 5);
            client.outbox.bevy_npc_trade_accepted();

            client.outbox.push(vec![SessionEvent::ContainerViews(delta(
                2,
                ContainerViews {
                    views: vec![ContainerView {
                        view_id: 1,
                        container_handle: BAG.try_into()?,
                        parent_handle: None,
                        capacity: 8,
                        entries: vec![item(4, MACE, 3)?],
                        browse: None,
                    }],
                },
            ))]);
            // Open, the bag shows all it holds, and the amount falls to that.
            client.wait("the maces in both", |app| {
                amount(app).as_deref() == Some("4")
            })?;
            assert_eq!(trade(&mut client)?.quantity, 4);
        }
        Ok(())
    })
}

#[test]
fn escape_closes_the_cyclopedia_in_front_of_the_shop_and_not_the_shop() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = maces_chosen(size)?;
            client.link()?.bevy_item_details_selected(true);
            client.link()?.item_catalogue_open();
            client.wait("the Cyclopedia", |app| {
                named(app, "cyclopedia.items.search").is_some()
            })?;
            client.key(KeyCode::Escape, Key::Escape, ButtonState::Pressed)?;
            client.key(KeyCode::Escape, Key::Escape, ButtonState::Released)?;
            client.wait("the closed Cyclopedia", |app| {
                named(app, "cyclopedia.items.search").is_none()
            })?;
            assert!(client.app.world().resource::<State>().widgets.is_some());
            client.key(KeyCode::Escape, Key::Escape, ButtonState::Pressed)?;
            client.wait("the closed shop", |app| {
                app.world().resource::<State>().widgets.is_none()
            })?;
        }
        Ok(())
    })
}

#[test]
fn a_refused_greeting_without_a_window_is_told_on_the_screen() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |owner, outbox| {
                outbox.bevy_npc_dialogue_supported();
                let norma = vec![actor(EntityKind::Npc, NPC, "Norma", [101, 100])];
                outbox.bevy_nearby(norma.clone());
                show_actors(owner, norma)
            })?;
            client.right_click_tile(TileCoord::new(101, 100))?;
            client.choose("Talk")?;
            assert_eq!(said_to_npc(&mut client)?, "hi");
            client
                .outbox
                .bevy_npc_dialogue_result(oteryn_session::NpcIntentDisposition::NotInRange);
            client.wait("the refusal", |app| {
                reads(app, "Talk refused: Move closer to the NPC")
            })?;
            assert!(client.app.world().resource::<State>().widgets.is_none());
        }
        Ok(())
    })
}
