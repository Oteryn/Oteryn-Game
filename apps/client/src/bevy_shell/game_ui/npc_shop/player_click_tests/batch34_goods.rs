//! The chosen goods, the amount and the menus of the shop as `npc_trader.lua` keeps them.
use super::*;

fn amount(app: &mut App) -> Option<String> {
    let world = app.world_mut();
    world
        .query::<(&Field, &EditableText)>()
        .iter(world)
        .find_map(|(field, editor)| (*field == Field::Amount).then(|| editor.value().to_string()))
}

fn chosen(app: &mut App) -> Option<u32> {
    app.world()
        .resource::<State>()
        .selection
        .map(|quote| quote.item)
}

/// The item definitions of the listed goods, from the top.
fn listed(app: &mut App) -> Vec<u32> {
    let mut items = Vec::new();
    while let Some(entity) = line(app, items.len()) {
        if let Some(Action {
            kind: Kind::Select(quote),
            ..
        }) = app.world().get::<Action>(entity)
        {
            items.push(quote.item);
        }
    }
    items
}

/// The colour of the text that reads `caption`.
fn text_color(app: &mut App, caption: &str) -> Option<Color> {
    let world = app.world_mut();
    world
        .query::<(&Text, &TextColor)>()
        .iter(world)
        .find_map(|(text, color)| (text.0 == caption).then_some(color.0))
}

const GREY: Color = Color::srgb_u8(0x70, 0x70, 0x70);

#[test]
fn the_shop_opens_with_the_first_goods_chosen_and_sells_everything_carried() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                inventory(outbox, 1, 3)?;
                shop(outbox, &SALES)
            })?;
            client.wait("the first goods to buy", |app| {
                chosen(app) == Some(2920) && amount(app).as_deref() == Some("1")
            })?;
            client.click("sell tab", |app| {
                control(app, |kind| matches!(kind, Kind::Side(NpcTradeSide::Sell)))
            })?;
            // The helmet is worn, so the mace the character carries stands first.
            client.wait("the carried maces", |app| {
                listed(app) == [MACE, HELMET]
                    && chosen(app) == Some(MACE)
                    && amount(app).as_deref() == Some("3")
            })?;
            assert_eq!(
                text_color(&mut client.app, "Price 150"),
                Some(GREY),
                "nothing to sell"
            );
            assert_ne!(text_color(&mut client.app, "Price 30"), Some(GREY));
            assert_eq!(trade(&mut client)?.quantity, 3);
        }
        Ok(())
    })
}

#[test]
fn the_amount_to_buy_stops_at_the_money() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                shop(
                    outbox,
                    &[
                        ("shovel", 3457, NpcTradeSide::Buy, 10),
                        ("torch", 2920, NpcTradeSide::Buy, 50),
                    ],
                )?;
                outbox.bevy_npc_gold(45);
                Ok(())
            })?;
            step_up(&mut client, Some((KeyCode::ControlLeft, Key::Control)), 1)?;
            client.wait("four shovels for 45 gold", |app| {
                amount(app).as_deref() == Some("4")
            })?;
            assert_eq!(text_color(&mut client.app, "Price 50"), Some(GREY));
            assert_ne!(text_color(&mut client.app, "Price 10"), Some(GREY));
            assert_eq!(trade(&mut client)?.quantity, 4);
        }
        Ok(())
    })
}

#[test]
fn a_right_click_on_goods_offers_look_and_keeps_the_choice() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                shop(
                    outbox,
                    &[
                        ("shovel", 3457, NpcTradeSide::Buy, 10),
                        ("torch", 2920, NpcTradeSide::Buy, 2),
                    ],
                )
            })?;
            client.player_right_click("the torch", |app| line(app, 1))?;
            client.choose("Look")?;
            let look = client.command("look", |command| match command {
                PlayCommand::NpcShop(command) => Some(command.0),
                _ => None,
            })?;
            assert_eq!((look.action, look.offer_index), (NpcShopAction::Look, 1));
            assert_eq!(chosen(&mut client.app), Some(3457));
            client.wait("the menu is closed", |app| {
                control(app, |kind| matches!(kind, Kind::LookAt(_))).is_none()
            })?;
        }
        Ok(())
    })
}

#[test]
fn the_options_menu_lists_the_goods_by_price() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                shop(
                    outbox,
                    &[
                        ("backpack", 2854, NpcTradeSide::Buy, 20),
                        ("torch", 2920, NpcTradeSide::Buy, 2),
                    ],
                )
            })?;
            client.click("options", |app| named(app, "npc-shop.options"))?;
            client.choose("Sort by Price")?;
            client.wait("the cheapest goods first", |app| {
                listed(app) == [2920, 2854]
            })?;
            client.click("options", |app| named(app, "npc-shop.options"))?;
            client.key(KeyCode::Escape, Key::Escape, ButtonState::Pressed)?;
            client.key(KeyCode::Escape, Key::Escape, ButtonState::Released)?;
            client.wait("Escape closes only the menu", |app| {
                control(app, |kind| matches!(kind, Kind::SortPrice)).is_none()
                    && named(app, "npc-shop.dialog").is_some()
            })?;
        }
        Ok(())
    })
}

#[test]
fn goods_nobody_carries_are_listed_with_their_pictures() -> TestResult {
    use crate::bevy_shell::game_ui::item_facts::pictures_in;

    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, outbox| shop(outbox, &SALES))?;
        client.wait("the picture of the first goods", |app| {
            let item = listed(app).first().copied();
            let expected = item.and_then(crate::play::PlayLink::definition_appearance);
            expected.is_some()
                && line(app, 0).is_some_and(|line| pictures_in(app, line) == expected.as_slice())
        })?;
        Ok(())
    })
}

/// `setTradeMode` filters the other list by the same words.
#[test]
fn the_search_stays_when_the_player_changes_between_buy_and_sell() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                inventory(outbox, 1, 3)?;
                shop(outbox, &SALES)
            })?;
            let search = |app: &mut App| {
                let world = app.world_mut();
                world
                    .query::<(Entity, &Field)>()
                    .iter(world)
                    .find_map(|(entity, field)| (*field == Field::Search).then_some(entity))
            };
            client.option_type("the search", search, "mace")?;
            client.wait("no maces to buy", |app| listed(app).is_empty())?;
            client.click("sell tab", |app| {
                control(app, |kind| matches!(kind, Kind::Side(NpcTradeSide::Sell)))
            })?;
            client.wait("the maces to sell alone", |app| listed(app) == [MACE])?;
        }
        Ok(())
    })
}
