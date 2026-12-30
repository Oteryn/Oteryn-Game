//! The Options menu and the right-click menu of an offer (`game_npctrade`).
use super::*;

const GOODS: [(&str, u32, NpcTradeSide, u32); 3] = [
    ("shovel", 3457, NpcTradeSide::Buy, 10),
    ("torch", 2920, NpcTradeSide::Buy, 2),
    ("mace", MACE, NpcTradeSide::Sell, 30),
];

fn open(client: &mut Client) -> TestResult {
    client.click_scrolled("Options", |app| {
        control(app, |kind| matches!(kind, Kind::Options))
    })?;
    client.wait("the options menu", |app| {
        control(app, |kind| matches!(kind, Kind::SortName)).is_some()
    })
}

/// The items of the offers from the top down.
fn items(app: &mut App) -> Vec<u32> {
    (0..)
        .map_while(|index| {
            let row = line(app, index)?;
            match app.world().get::<Action>(row)?.kind {
                Kind::Select(quote) => Some(quote.item),
                _ => None,
            }
        })
        .collect()
}

#[test]
fn the_options_menu_orders_the_offers_and_checks_the_options_of_the_side() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[1], |_, outbox| {
            inventory(outbox, 1, 3)?;
            shop(outbox, &GOODS)
        })?;
        client.wait("by name", |app| items(app) == [3457, 2920])?;
        open(&mut client)?;
        assert_eq!(
            client.menu_rows(),
            [
                "Sort by Name",
                "Sort by Price",
                "Sort by Weight",
                "-",
                "Ignore Capacity",
                "-",
                "Open backpack",
            ]
        );
        client.choose("Sort by Price")?;
        client.wait("by price", |app| items(app) == [2920, 3457])?;
        open(&mut client)?;
        client.choose("Ignore Capacity")?;
        open(&mut client)?;
        assert_eq!(client.menu_rows()[4], "Ignore Capacity [x]");
        // Escape closes the menu and not the trade window.
        client.key(KeyCode::Escape, Key::Escape, ButtonState::Pressed)?;
        client.wait("no menu", |app| {
            control(app, |kind| matches!(kind, Kind::SortName)).is_none()
        })?;
        assert!(client.link()?.npc_shop_is_open());
        client.key(KeyCode::Escape, Key::Escape, ButtonState::Released)?;

        client.click("the sell tab", |app| {
            control(app, |kind| matches!(kind, Kind::Side(NpcTradeSide::Sell)))
        })?;
        open(&mut client)?;
        assert_eq!(
            client.menu_rows()[4..],
            ["Only owned", "-", "Open backpack"]
        );
        Ok(())
    })
}

#[test]
fn a_right_click_on_an_offer_looks_at_and_inspects_it_without_selecting_it() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |owner, outbox| {
                if let Some(play) = &owner.play {
                    play.link.bevy_item_details_selected(true);
                }
                shop(outbox, &GOODS)
            })?;
            client.player_right_click("the torch", |app| line(app, 1))?;
            client.wait("the menu of the torch", |app| {
                control(app, |kind| matches!(kind, Kind::LookAt(_))).is_some()
            })?;
            assert_eq!(
                client.menu_rows(),
                [
                    "Look",
                    "Inspect",
                    "-",
                    "Sort by Name",
                    "Sort by Price",
                    "Sort by Weight",
                    "-",
                    "Ignore Capacity",
                    "-",
                    "Open backpack",
                ]
            );
            let chosen = client.app.world().resource::<State>().selection;
            assert_eq!(
                chosen.map(|quote| quote.item),
                Some(3457),
                "the right button keeps the choice"
            );
            client.choose("Look")?;
            let look = client.command("look", |command| match command {
                PlayCommand::NpcShop(command) => Some(command.0),
                _ => None,
            })?;
            assert_eq!((look.action, look.offer_index), (NpcShopAction::Look, 1));
        }
        Ok(())
    })
}
