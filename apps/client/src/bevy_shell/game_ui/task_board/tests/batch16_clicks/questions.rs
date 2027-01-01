//! What the player answers, types and opens inside the Task Board: Enter is Yes and Escape is
//! No, a filter follows the letters, and a delivery has a name and a menu.
use super::*;
use crate::bevy_shell::{
    click_harness::player_keys::PlayerKey,
    game_ui::{live_client_tests::batch23_answers::text_where, task_board::SearchField},
};
use bevy::input_focus::InputFocus;
use oteryn_client_ui::task_board::task_board::full::{
    CAPABILITY_TASK_BOARD_DAILY_BOUNTY_V1, DeliveryTask,
};
use oteryn_session::inspection as wire;

fn field(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<Entity, With<SearchField>>()
        .iter(world)
        .next()
}

#[test]
fn enter_is_yes_and_escape_is_no_in_the_shop_question() -> TestResult {
    scenario(|| {
        let mut live = open(SIZES[0], &board())?;
        press_exactly(&mut live, "Hunting Task Shop")?;
        press(&mut live, "Shop 2 — Feral Trapper (Addon 1)")?;
        live.shows("Confirm purchase of Feral Trapper (Addon 1)")?;
        live.client.player_key(PlayerKey::ESCAPE)?;
        live.client.wait("the closed question", |app| {
            text_where(app, |text| text.starts_with("Confirm purchase")).is_none()
                && row(app, "Shop 5").is_some()
        })?;

        press(&mut live, "Shop 5 — Falconer (Addon 1)")?;
        live.shows("Confirm purchase of Falconer (Addon 1)")?;
        live.client.player_key(PlayerKey::ENTER)?;
        // The refused addon of the first question was never asked for.
        let addon = [8, 16, 16, 4, 26, 0];
        live.asks_for("the addon", COMMAND_TYPE_TASK_BOARD, &addon)?;
        Ok(())
    })
}

#[test]
fn enter_rerolls_and_the_difficulties_hang_under_their_button() -> TestResult {
    scenario(|| {
        let reply = board();
        let mut live = open(SIZES[0], &reply)?;
        live.shows("Task Difficulty:")?;
        assert!(row(&mut live.client.app, "Beginner").is_none(), "open list");
        press(&mut live, "Task Difficulty:")?;
        press_exactly(&mut live, "Beginner")?;
        let easy = [8, 10, 16, 0, 26, 0];
        let id = live.asks_for("the difficulty", COMMAND_TYPE_TASK_BOARD, &easy)?;
        answers(&mut live, id, &reply)?;
        live.client.wait("the closed list", |app| {
            row(app, "Beginner").is_none() && row(app, "Reroll (1 token)").is_some()
        })?;

        press_exactly(&mut live, "Reroll (1 token)")?;
        live.shows("Reroll these tasks for 1 token?")?;
        live.client.player_key(PlayerKey::ENTER)?;
        let (_, asked) = live.asks("the reroll", COMMAND_TYPE_TASK_BOARD)?;
        assert_ne!(asked, REFRESH, "Enter did not answer the question");
        Ok(())
    })
}

#[test]
fn the_soulseals_follow_each_letter_and_the_chosen_category() -> TestResult {
    scenario(|| {
        let mut live = open(SIZES[0], &board())?;
        press_exactly(&mut live, "Soulseals")?;
        let id = live.asks_for("the fights", soulpit::COMMAND_TYPE, &[1, 0, 0, 0])?;
        let all = fights(soulpit::Status::Catalogue, Some(60), Some(7), "")?;
        live.server.accept(id, &all)?;
        live.shows("Cyclops")?;

        live.client.option_type("the search field", field, "dra")?;
        live.client.wait("the dragon alone", |app| {
            button_captioned(app, "Dragon").is_some() && button_captioned(app, "Cyclops").is_none()
        })?;
        let app = &mut live.client.app;
        let kept = field(app);
        assert_eq!(app.world().resource::<InputFocus>().get(), kept);
        live.client.option_type("the search field", field, "c")?;
        live.client.wait("the cyclops alone", |app| {
            button_captioned(app, "Cyclops").is_some() && button_captioned(app, "Dragon").is_none()
        })?;

        press_exactly(&mut live, "All categories")?;
        press_exactly(&mut live, "Medium")?;
        live.client.wait("no fight", |app| {
            button_captioned(app, "Cyclops").is_none() && row(app, "Hard").is_none()
        })?;
        Ok(())
    })
}

/// `Request::Catalogue` of the item dispatch's `inspection.rs` for the delivered item.
fn described() -> Option<Vec<u8>> {
    wire::encode_reply(&wire::Reply {
        status: 1,
        items: vec![wire::InspectedItem {
            slot: 0,
            definition_ref: 42,
            count: 1,
            tier: 0,
            name: "brown mushroom".into(),
            attributes: Vec::new(),
        }],
        requests: Vec::new(),
        catalogue: None,
    })
    .ok()
}

#[test]
fn a_delivery_shows_the_name_of_its_item_and_opens_its_page() -> TestResult {
    scenario(|| {
        let mut reply = board();
        reply.weekly.started = true;
        reply.weekly.deliveries = vec![DeliveryTask {
            item: 42,
            required: 2,
            current: 0,
            delivered: false,
        }];
        let board = encode_reply(&reply).map_err(|error| format!("{error:?}"))?;
        let query = wire::encode_request(wire::Request::Catalogue(42))
            .map_err(|error| format!("{error:?}"))?;
        let asked = query.clone();
        let capabilities = [
            CAPABILITY_TASK_BOARD_V1,
            wire::CAPABILITY_INSPECTION_V1,
            CAPABILITY_TASK_BOARD_DAILY_BOUNTY_V1,
        ];
        let mut played = Live::opened_by(SIZES[0], "tasks", &capabilities, &[])?.answered(
            move |kind, payload| match kind {
                COMMAND_TYPE_TASK_BOARD => Some(board.clone()),
                wire::COMMAND_TYPE_INSPECTION if payload == asked => described(),
                _ => None,
            },
        );
        played.until("the board", |app| {
            button_captioned(app, "Weekly Tasks").is_some()
        })?;
        played
            .client
            .option_press("Weekly Tasks", |app| button_captioned(app, "Weekly Tasks"))?;
        let named = |app: &mut App| {
            let shown = card_reads(app, "brown mushroom: 0/2", &["brown mushroom", "0/2 items"]);
            let card = cards(app, |name| name == "brown mushroom: 0/2");
            card.first()
                .filter(|_| shown)
                .and_then(|nodes| nodes.first().copied())
        };
        played.until("the name of the item", |app| named(app).is_some())?;
        played.client.player_right_click("the delivery", named)?;
        played.client.choose("Cyclopedia")?;
        played.until("the item's page", |app| {
            Live::play(app).is_some_and(|play| play.link.inspection_panel().catalogue_open)
        })?;
        let asked = played.sent(wire::COMMAND_TYPE_INSPECTION);
        assert_eq!(asked.iter().filter(|sent| **sent == query).count(), 2);
        Ok(())
    })
}
