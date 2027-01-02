//! The list, its filters and orders, the map and the bid.
use super::*;
use crate::bevy_shell::click_harness::Client;
use bevy::ui_widgets::{Scrollbar, ScrollbarThumb};
use oteryn_client_runtime::house;
use oteryn_protocol_oteryn::{
    house::{
        COMMAND_TYPE_HOUSE_INTENT, HouseAction, HouseDisposition, decode_house_intent,
        encode_house_result,
    },
    refusal_detail::{RefusalDetail, append_command_refusal_detail},
};

const BID: &str = "cyclopedia.houses.bid";

fn three() -> [HouseSummary; 3] {
    [TOWER, VILLAGE_1, VILLAGE_3].map(auction)
}

/// `house.lua`, `Cyclopedia.SortList`, `StateList` and `houseSort`.
#[test]
fn the_house_list_follows_the_order_the_player_clicked() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = opened(size, Vec::new())?;
            live.reads("You do not own a house.", window)?;
            // After a refusal the player can ask again.
            pick(&mut live, TOWNS, "Thais")?;
            let (id, _) = live.request(COMMAND_TYPE_HOUSE_QUERY)?;
            let refused = encode_house_result(HouseDisposition::Rejected, 0);
            live.reply(id, CommandStatus::Accepted, &refused)?;
            noticed(&mut live, "Server refused catalogue")?;
            let mut tower = auction(TOWER);
            tower.price = 9_000;
            let mut rows = vec![tower, auction(VILLAGE_1), auction(VILLAGE_3)];
            rows[1].price = 2_000;
            reloaded(&mut live, &rows)?;

            let [tower, one, three] = ["Demon Tower", "Fibula Village 1", "Fibula Village 3"];
            assert_eq!(chosen(&mut live.client.app, ORDER), "Sort by name");
            lists(&mut live, &[tower, one, three])?;
            for (order, houses) in [
                ("Sort by size", [one, three, tower]),
                ("Sort by rent", [one, three, tower]),
                ("Sort by bid", [three, one, tower]),
                ("Sort by auction end", [three, tower, one]),
                ("Sort by name", [tower, one, three]),
            ] {
                pick(&mut live, ORDER, order)?;
                lists(&mut live, &houses)?;
            }
            let text = live
                .client
                .shown(three, |app| line(app, three))
                .map(|(entity, _)| texts(live.client.app.world(), entity))?;
            for part in ["54 sqm", "80,000", "1,500"] {
                assert!(text.contains(part), "{part} is missing in {text}");
            }
            // The time runs on while the test clicks.
            let left = ["24h 00min", "23h 59min"];
            assert!(left.iter().any(|left| text.contains(left)), "{text}");
        }
        Ok(())
    })
}

/// The radio buttons and the states; a bid after them is for the house the player sees.
#[test]
fn house_type_status_name_and_area_controls_preserve_original_row_numbers() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut hall = rented(TOWER, false);
            hall.kind = HouseKind::Guildhall;
            let rows = [hall, rented(VILLAGE_1, false), auction(VILLAGE_3)];
            let mut live = thais(size, &rows)?;
            lists(&mut live, &["Fibula Village 1", "Fibula Village 3"])?;
            pick(&mut live, STATE, "Rented")?;
            lists(&mut live, &["Fibula Village 1"])?;
            live.client.option_press("Guildhalls", |app| {
                let world = app.world_mut();
                world
                    .query::<(Entity, &Kind)>()
                    .iter(world)
                    .find_map(|(entity, kind)| kind.guildhalls.then_some(entity))
            })?;
            lists(&mut live, &["Demon Tower"])?;
            live.client.option_press("Houses and Flats", |app| {
                let world = app.world_mut();
                world
                    .query::<(Entity, &Kind)>()
                    .iter(world)
                    .find_map(|(entity, kind)| (!kind.guildhalls).then_some(entity))
            })?;
            pick(&mut live, STATE, "Auctioned")?;
            lists(&mut live, &["Fibula Village 3"])?;
            bid(&mut live, VILLAGE_3)?;
        }
        Ok(())
    })
}

/// Bids 1000 gold on the chosen house and returns the number of the request.
fn bid(live: &mut Live, wanted: &str) -> TestResult<u64> {
    press(live, Act::Bid)?;
    typed(live, BID, "1000")?;
    press(live, Act::Submit)?;
    let question = "You have set your bid limit to 1,000.";
    answer(live, question, false)?;
    press(live, Act::Submit)?;
    answer(live, question, true)?;
    let (id, payload) = live.request(COMMAND_TYPE_HOUSE_INTENT)?;
    let intent = decode_house_intent(&payload).map_err(|error| format!("{error:?}"))?;
    assert_eq!(
        (intent.world, intent.house.as_str(), intent.action),
        (WORLD, wanted, HouseAction::Bid(1000))
    );
    Ok(id)
}

/// `house.lua`, `bidArea.bid.onClick` and `g_game.requestBidHouse(house.id, value)`: the bid is
/// for the house the player chose, wherever the sorted list shows it.
#[test]
fn a_bid_goes_to_the_house_chosen_in_the_sorted_list() -> TestResult {
    scenario(|| {
        for (size, price, text) in [
            (SIZES[0], 500, "You are currently holding the highest bid."),
            (SIZES[1], 2_000, "but another player holds the highest bid."),
            // The later one of two equal limits does not lead (`house_auction.rs`).
            (SIZES[0], 1_000, "Your bid was successful."),
        ] {
            let mut live = thais(size, &three())?;
            pick(&mut live, ORDER, "Sort by size")?;
            lists(
                &mut live,
                &["Fibula Village 1", "Fibula Village 3", "Demon Tower"],
            )?;
            choose(&mut live, "Fibula Village 1")?;
            let id = bid(&mut live, VILLAGE_1)?;
            // `HouseOwner::house_intent` (`crates/gameplay/dispatch-house`) after `house_bid`.
            let done = encode_house_result(HouseDisposition::Ok, 0);
            live.reply(id, CommandStatus::Accepted, &done)?;
            // The next command reads the auction again: the bid itself was sent once.
            let (id, payload) = live.request(COMMAND_TYPE_HOUSE_QUERY)?;
            assert_eq!(payload, house::query(WORLD, THAIS, Some(TOWER))?.payload);
            let mut row = auction(VILLAGE_1);
            row.own_maximum = Some(1_000);
            row.price = price;
            page(&mut live, id, &[row, auction(VILLAGE_3)])?;
            noticed(&mut live, text)?;
            if price == 1_000 {
                assert_eq!(reads(&mut live.client.app, NOTICE), text);
            }
            live.reads("Your Limit:", window)?;
            // The answer brings the list back, by name.
            assert_eq!(chosen(&mut live.client.app, ORDER), "Sort by name");
            assert!(named(&mut live.client.app, BID).is_none());
        }
        Ok(())
    })
}

/// A reload the server refuses tells nothing about who leads, whatever the old row says.
#[test]
fn a_refused_reload_after_a_bid_claims_no_highest_bid() -> TestResult {
    scenario(|| {
        let mut row = auction(VILLAGE_1);
        row.own_maximum = Some(900);
        row.price = 500;
        let mut live = thais(SIZES[0], &[row, auction(VILLAGE_3)])?;
        choose(&mut live, "Fibula Village 1")?;
        let id = bid(&mut live, VILLAGE_1)?;
        let done = encode_house_result(HouseDisposition::Ok, 0);
        live.reply(id, CommandStatus::Accepted, &done)?;
        let (id, _) = live.request(COMMAND_TYPE_HOUSE_QUERY)?;
        live.reply(id, CommandStatus::Rejected, &[])?;
        noticed(&mut live, "Your bid was successful.")?;
        assert_eq!(
            reads(&mut live.client.app, NOTICE),
            "Your bid was successful."
        );
        Ok(())
    })
}

/// The three houses of Candia are in `content/houses`.
#[test]
fn the_houses_of_candia_can_be_asked_for() -> TestResult {
    scenario(|| {
        let mut live = opened(SIZES[0], Vec::new())?;
        pick(&mut live, TOWNS, "Candia")?;
        let (_, payload) = live.request(COMMAND_TYPE_HOUSE_QUERY)?;
        let wanted = house::query(WORLD, "oteryn:content.area.city.candia", None)?;
        assert_eq!(payload, wanted.payload);
        Ok(())
    })
}

#[test]
fn a_refused_bid_says_why_and_is_not_sent_again() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = thais(size, &three())?;
            choose(&mut live, "Fibula Village 1")?;
            let id = bid(&mut live, VILLAGE_1)?;
            // `rejected` of `dispatch-house` (`house_intent.rs`) for an unfunded bid.
            let mut refused = encode_house_result(HouseDisposition::Rejected, 0);
            append_command_refusal_detail(
                &mut refused,
                &CAPABILITIES,
                RefusalDetail::InsufficientFunds,
            );
            live.reply(id, CommandStatus::Accepted, &refused)?;
            noticed(&mut live, "You do not have enough funds.")?;
            reloaded(&mut live, &three())?;
        }
        Ok(())
    })
}

/// An empty limit cannot be sent, and a session that ends takes the open form with it.
#[test]
fn house_browser_shortcut_bid_and_session_cleanup() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = thais(size, &three())?;
            press(&mut live, Act::Bid)?;
            typed(&mut live, BID, "0")?;
            live.client
                .wait("no bid of nothing", |app| is_disabled(app, Act::Submit))?;
            press(&mut live, Act::Back)?;
            lists(
                &mut live,
                &["Demon Tower", "Fibula Village 1", "Fibula Village 3"],
            )?;
            bid(&mut live, TOWER)?;
            live.client
                .app
                .world_mut()
                .non_send_mut::<HostOwner>()
                .close();
            live.client.wait("the closed window", |app| {
                window(app).is_none() && named(app, "Question").is_none()
            })?;
        }
        Ok(())
    })
}

/// Sorting keeps the house the player chose: its bid never goes to the one in its old place.
#[test]
fn house_sorting_clears_the_chosen_row_and_bids_on_the_house_chosen_afterwards() -> TestResult {
    scenario(|| {
        let mut live = thais(SIZES[0], &three())?;
        for order in ["Sort by size", "Sort by auction end", "Sort by name"] {
            choose(&mut live, "Fibula Village 1")?;
            pick(&mut live, ORDER, order)?;
            settle(&mut live);
            press(&mut live, Act::Bid)?;
            typed(&mut live, BID, "1000")?;
            press(&mut live, Act::Submit)?;
            answer(&mut live, "bid on the house 'Fibula Village 1'?", false)?;
            press(&mut live, Act::Back)?;
        }
        choose(&mut live, "Demon Tower")?;
        bid(&mut live, TOWER)?;
        Ok(())
    })
}

#[test]
fn house_reload_keeps_the_choice_only_while_it_names_the_same_house() -> TestResult {
    scenario(|| {
        for (rows, wanted) in [
            (vec![auction(VILLAGE_1), auction(VILLAGE_3)], VILLAGE_3),
            (vec![auction(TOWER), auction(VILLAGE_1)], TOWER),
        ] {
            let mut live = thais(SIZES[0], &three())?;
            choose(&mut live, "Fibula Village 3")?;
            reloaded(&mut live, &rows)?;
            bid(&mut live, wanted)?;
        }
        Ok(())
    })
}

/// The entrances on the map, the chosen house last.
fn entrances(app: &mut App) -> Vec<(String, bool)> {
    let world = app.world_mut();
    let mut found: Vec<_> = world
        .query::<(&Name, &BackgroundColor)>()
        .iter(world)
        .filter_map(|(name, color)| {
            let name = name.as_str().strip_prefix("cyclopedia.houses.entrance.")?;
            Some((name.to_owned(), color.0 == Color::WHITE))
        })
        .collect();
    found.sort();
    found
}
fn map_shows(client: &mut Client, wanted: &[(&str, bool)]) -> TestResult {
    client.wait("the entrances of the floor", |app| {
        entrances(app)
            .iter()
            .map(|(name, chosen)| (name.as_str(), *chosen))
            .eq(wanted.iter().copied())
    })
}

/// The chosen house marks its own entrance among the entrances of its floor.
#[test]
fn the_entrance_map_follows_the_row_that_the_player_chooses() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut cellar = auction(VILLAGE_3);
            if let Some(details) = &mut cellar.details {
                details.entrance.2 = 8;
            }
            let mut live = thais(size, &[auction(TOWER), auction(VILLAGE_1), cellar])?;
            let [tower, one, three] = ["Demon Tower", "Fibula Village 1", "Fibula Village 3"];
            for (house, map) in [
                (one, vec![(tower, false), (one, true)]),
                (tower, vec![(tower, true), (one, false)]),
                (three, vec![(three, true)]),
            ] {
                choose(&mut live, house)?;
                map_shows(&mut live.client, &map)?;
            }
        }
        Ok(())
    })
}

#[test]
fn house_browser_shows_and_closes_the_entrance_map_of_the_selected_row() -> TestResult {
    scenario(|| {
        let mut live = thais(SIZES[0], &[auction(VILLAGE_1)])?;
        map_shows(&mut live.client, &[("Fibula Village 1", true)])?;
        pick(&mut live, TOWNS, "Own Houses")?;
        let id = sale(&mut live, &HouseSaleRequest::catalogue(String::new()))?;
        own_houses(&mut live, id, Vec::new(), false)?;
        map_shows(&mut live.client, &[])?;
        live.reads("No house selected", window)?;
        Ok(())
    })
}

/// A house without a known entrance does not keep the map of the one before.
#[test]
fn house_browser_rejects_an_invalid_row_instead_of_reusing_the_previous_map() -> TestResult {
    scenario(|| {
        let mut unknown = auction(TOWER);
        unknown.details = None;
        let mut live = thais(SIZES[0], &[unknown, auction(VILLAGE_1)])?;
        choose(&mut live, "Fibula Village 1")?;
        map_shows(&mut live.client, &[("Fibula Village 1", true)])?;
        choose(&mut live, "Demon Tower")?;
        map_shows(&mut live.client, &[])?;
        Ok(())
    })
}

/// A new activity knows none of the old answers: the form closes and the town is asked again.
#[test]
fn house_handoff_clears_unsent_access_drafts() -> TestResult {
    scenario(|| {
        let mut live = thais(SIZES[0], &three())?;
        press(&mut live, Act::Bid)?;
        typed(&mut live, BID, "1000")?;
        let link = live.client.link()?;
        link.bevy_house_list_fixture();
        link.house_world(WORLD_TEXT);
        // The own list and the town come again, in the order the tab asks for them.
        let id = sale(&mut live, &HouseSaleRequest::catalogue(String::new()))?;
        assert!(named(&mut live.client.app, BID).is_none());
        own_houses(&mut live, id, Vec::new(), false)?;
        town(&mut live, &three())?;
        lists(
            &mut live,
            &["Demon Tower", "Fibula Village 1", "Fibula Village 3"],
        )
    })
}

fn bar(app: &mut App) -> Option<Entity> {
    let list = named(app, "cyclopedia.houses.list")?;
    let world = app.world_mut();
    let bars: Vec<_> = world
        .query::<(Entity, &Scrollbar)>()
        .iter(world)
        .map(|(entity, bar)| (entity, bar.target))
        .collect();
    bars.into_iter().find_map(|(entity, target)| {
        std::iter::successors(Some(target), |entity| {
            app.world().get::<ChildOf>(*entity).map(ChildOf::parent)
        })
        .any(|entity| entity == list)
        .then_some(entity)
    })
}
fn thumb(app: &mut App) -> Option<Entity> {
    let bar = bar(app)?;
    let world = app.world();
    let mut parts = world.get::<Children>(bar)?.iter();
    parts.find(|part| world.get::<ScrollbarThumb>(*part).is_some())
}
/// `UIScrollBar`: the slider follows the pointer, and at the end of its way the last house shows.
#[test]
fn the_scrollbar_dragged_to_its_end_brings_the_last_field_under_the_pointer() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let rows: Vec<_> = (10..30)
                .map(|number| {
                    let mut row = auction(VILLAGE_1);
                    row.house = format!("oteryn:content.house.home_{number}");
                    if let Some(details) = &mut row.details {
                        details.name = format!("Home {number}");
                    }
                    row
                })
                .collect();
            let mut live = thais(size, &rows)?;
            assert!(line(&mut live.client.app, "Home 29").is_none());
            live.client.drag(
                ("the slider", thumb),
                ("the Close button", |app| button_captioned(app, "Close")),
            )?;
            // No wheel turns here: the click needs the house in view.
            live.client
                .click("the last house", |app| line(app, "Home 29"))?;
            settle(&mut live);
            bid(&mut live, "oteryn:content.house.home_29")?;
        }
        Ok(())
    })
}
