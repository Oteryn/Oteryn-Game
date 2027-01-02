//! What the player does in the Forge window with the mouse and the keyboard, as in OTClient's
//! `game_forge`.
use super::{
    batch7_fusion::{
        CAPABILITIES, OTHER, RECEIVER, SOURCE, answer, browse, cell, control, frame_time, fuse,
        opened, preview, priced, resources, sword, window,
    },
    *,
};
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::live_client_tests::Live,
};
use bevy::{
    input::{ButtonState, keyboard::Key},
    ui::InteractionDisabled,
};
use oteryn_client_runtime::{CommandStatus, cui3::item_forge::COMMAND_TYPE_ITEM_FORGE};
use serde_json::json;

fn escape(client: &mut Client) -> TestResult {
    client.key(KeyCode::Escape, Key::Escape, ButtonState::Pressed)?;
    client.key(KeyCode::Escape, Key::Escape, ButtonState::Released)
}
fn show_tab(live: &mut Live, tab: Tab) -> TestResult {
    live.client
        .click(tab.label(), |app| button_captioned(app, tab.label()))
}
fn paid(live: &mut Live) -> TestResult<(u64, Request)> {
    let (id, payload) = live.request(COMMAND_TYPE_ITEM_FORGE)?;
    Ok((id, Request::decode(&payload).ok_or("the forge request")?))
}
/// The receipt of a fusion for `RECEIVER` and `SOURCE`.
fn receipt(succeeded: bool, bonus: u8) -> Vec<u8> {
    json!({
        "operation": "fusion", "succeeded": succeeded, "applied": true,
        "reason": null, "bonus": bonus,
        "result": {
            "first_item": RECEIVER, "first_tier": u8::from(succeeded),
            "second_item": SOURCE, "second_tier": null,
            "dust": 0, "dust_limit": 100, "gold_spent": 25_000, "cores_spent": 1,
            "slivers_spent": 0, "slivers_created": 0, "cores_created": 0
        }
    })
    .to_string()
    .into_bytes()
}
fn closed(live: &mut Live, what: &str) -> TestResult {
    live.client.wait(what, |app| window(app).is_none())
}

#[test]
fn a_failed_fusion_is_told_in_red_and_a_bonus_after_it() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = opened(size)?;
            let id = fuse(&mut live)?;
            // The used cores are given back.
            live.reply(id, CommandStatus::Accepted, &receipt(false, 2))?;
            browse(&mut live, vec![sword(OTHER, 0)?], resources(5_000, 0, 2))?;
            frame_time(&mut live.client, 250);
            live.reads("failed.", window)?;
            live.client.click("Next", control(Kind::ResultNext))?;
            live.reads(
                "Fantastic! The used 1 exalted cores were not consumed.",
                window,
            )?;
            live.client.click("Close", control(Kind::ResultNext))?;
            live.client.wait("the forge again", |app| {
                control(Kind::ResultNext)(app).is_none()
            })?;
            assert!(window(&mut live.client.app).is_some());
            assert!(!live.client.link()?.item_forge_panel().forged());
        }
        Ok(())
    })
}

#[test]
fn escape_ends_the_result_and_then_closes_the_window() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = opened(size)?;
            let id = fuse(&mut live)?;
            live.reply(id, CommandStatus::Accepted, &receipt(true, 0))?;
            browse(&mut live, vec![sword(OTHER, 0)?], resources(5_000, 0, 1))?;
            live.reads("Fusion Result", window)?;
            escape(&mut live.client)?;
            live.client.wait("the forge again", |app| {
                app.world().resource::<State>().result.is_none()
            })?;
            assert!(window(&mut live.client.app).is_some());
            escape(&mut live.client)?;
            closed(&mut live, "the closed window")?;
            assert!(!live.client.link()?.item_forge_panel().open);

            // It opens again with nothing chosen.
            live.client.press_own_key("0152-item-forge-open")?;
            browse(&mut live, Vec::new(), resources(5_000, 0, 1))?;
            live.reads("5,000", window)?;
            live.client.click("Close", control(Kind::Close))?;
            closed(&mut live, "the window closed by its button")?;
        }
        Ok(())
    })
}

/// `game_forge.lua` colours what is missing and leaves the button dark.
#[test]
fn a_price_the_player_cannot_pay_leaves_the_button_dark() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = opened(size)?;
            let dark = |app: &mut App| {
                control(Kind::Submit)(app)
                    .is_some_and(|button| app.world().get::<InteractionDisabled>(button).is_some())
            };
            assert!(dark(&mut live.client.app), "nothing is chosen");
            live.client.click("the item", cell(pair::Role::Fuse, 0))?;
            let (id, request) = preview(&mut live)?;
            let quote = wire::Quote {
                selection: request.selection,
                first: sword(RECEIVER, 0)?,
                second: sword(SOURCE, 0)?,
                resources: resources(24_999, 100, 2),
                cost: wire::Cost {
                    gold: 25_000,
                    dust: 100,
                    cores: 0,
                },
                target_tier: 1,
                success_percent: 50,
                protection_percent: 0,
            };
            answer(&mut live, id, request.nonce, wire::Payload::Quote(quote))?;
            live.reads("24,999", window)?;
            assert!(dark(&mut live.client.app), "one gold is missing");
            let world = live.client.app.world_mut();
            let red = world
                .query::<(&Text, &TextColor)>()
                .iter(world)
                .any(|(text, color)| text.0 == "25,000" && color.0 == shell::SHORT);
            assert!(red, "the price is red");

            // Both cores can be chosen, and each choice asks for its price.
            live.client.click("the first core", control(Kind::Boost))?;
            priced(&mut live, true, false)?;
            live.client
                .click("the second core", control(Kind::Protect))?;
            priced(&mut live, true, true)?;
            live.client.wait("the paid button", |app| !dark(app))?;
        }
        Ok(())
    })
}

#[test]
fn a_transfer_offers_the_receivers_of_the_chosen_donor() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = Live::new(size, &CAPABILITIES, &[])?;
            live.client.wait("the Forge of the session", |app| {
                Live::play(app).is_some_and(|play| play.link.item_forge_panel().preview.selected)
            })?;
            live.client.press_own_key("0152-item-forge-open")?;
            let axe = wire::Item {
                definition_ref: 9,
                name: "Axe".into(),
                maximum_tier: 2,
                ..item(31, 0)?
            };
            let club = wire::Item {
                definition_ref: 8,
                name: "Club".into(),
                maximum_tier: 2,
                ..item(30, 2)?
            };
            // An item of another class takes no tier of this one.
            let mace = wire::Item {
                definition_ref: 6,
                classification: 2,
                ..item(32, 0)?
            };
            let owned = resources(1_000_000, 100, 5);
            browse(&mut live, vec![club.clone(), axe.clone(), mace], owned)?;
            show_tab(&mut live, Tab::Transfer)?;
            live.client.click("the donor", cell(pair::Role::Donor, 0))?;
            live.client
                .click("the receiver", cell(pair::Role::Receiver, 0))?;
            assert!(cell(pair::Role::Receiver, 1)(&mut live.client.app).is_none());
            let (id, request) = preview(&mut live)?;
            let chosen = wire::Selection::Pair {
                operation: Operation::Transfer,
                first: axe.handle,
                second: club.handle,
                boost: false,
                protect: false,
            };
            assert_eq!(request.selection, chosen);
            let quote = wire::Quote {
                selection: chosen,
                first: axe,
                second: club,
                resources: owned,
                cost: wire::Cost {
                    gold: 750_000,
                    dust: 100,
                    cores: 1,
                },
                target_tier: 1,
                success_percent: 100,
                protection_percent: 0,
            };
            answer(&mut live, id, request.nonce, wire::Payload::Quote(quote))?;
            live.reads("750,000", window)?;
            live.client
                .click("the button of the transfer", control(Kind::Submit))?;
            let (_, sent) = paid(&mut live)?;
            assert_eq!(
                (
                    sent.operation,
                    sent.first_item.map(std::num::NonZeroU64::get),
                    sent.second_item.map(std::num::NonZeroU64::get),
                ),
                (Operation::Transfer, Some(31), Some(30))
            );
        }
        Ok(())
    })
}

/// `game_forge.lua`: a click converts at once, and what is missing makes the button dark.
#[test]
fn a_click_converts_dust_at_once() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = opened(size)?;
            show_tab(&mut live, Tab::Conversion)?;
            live.reads("Raise limit from", window)?;
            live.reads("to 120", window)?;
            // Fifty slivers make a core; the player has none.
            let cores = control(Kind::Convert(Operation::SliversToCores))(&mut live.client.app)
                .ok_or("the button of the cores")?;
            assert!(
                live.client
                    .app
                    .world()
                    .get::<InteractionDisabled>(cores)
                    .is_some()
            );
            let dust = Kind::Convert(Operation::DustToSlivers);
            live.client.click("the button of the dust", control(dust))?;
            let (id, sent) = paid(&mut live)?;
            assert_eq!(sent.operation, Operation::DustToSlivers);
            let receipt = json!({
                "operation": "dust_to_slivers", "succeeded": true, "applied": true,
                "reason": null, "bonus": 0,
                "result": {
                    "first_tier": null, "second_tier": null,
                    "dust": 40, "dust_limit": 100, "gold_spent": 0, "cores_spent": 0,
                    "slivers_spent": 0, "slivers_created": 3, "cores_created": 0
                }
            });
            live.reply(id, CommandStatus::Accepted, receipt.to_string().as_bytes())?;
            let left = wire::Resources {
                slivers: 3,
                ..resources(30_000, 40, 2)
            };
            browse(&mut live, Vec::new(), left)?;
            live.reads("40/100", window)?;
            live.client.wait("the dark button", |app| {
                control(dust)(app)
                    .is_some_and(|button| app.world().get::<InteractionDisabled>(button).is_some())
            })?;
        }
        Ok(())
    })
}

#[test]
fn the_history_is_a_table_with_pages() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = opened(size)?;
            show_tab(&mut live, Tab::History)?;
            let (id, asked) = paid(&mut live)?;
            assert_eq!(asked.operation, Operation::QueryHistory);
            // `history_json` of the server: the newest row comes first.
            // Nine of them fill the original's table.
            let rows: Vec<_> = (1..=10)
                .rev()
                .map(|ordinal| {
                    let operation = if ordinal == 1 { "transfer" } else { "fusion" };
                    json!({
                        "ordinal": ordinal,
                        "receipt": {
                            "operation": operation, "succeeded": true, "applied": true,
                            "reason": null, "bonus": 0, "result": null
                        }
                    })
                })
                .collect();
            let rows = serde_json::to_vec(&rows)?;
            live.reply(id, CommandStatus::Accepted, &rows)?;
            for text in ["Action", "Result", "Details", "Successful", "1/2"] {
                live.reads(text, window)?;
            }
            for (caption, page) in [("Next Page", "2/2"), ("Previous Page", "1/2")] {
                live.client
                    .click(caption, |app| button_captioned(app, caption))?;
                live.reads(page, window)?;
            }
        }
        Ok(())
    })
}

/// The server lists its items in pages; the window asks for all of them.
#[test]
fn the_further_items_are_read_without_a_button() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = Live::new(size, &CAPABILITIES, &[])?;
            live.client.wait("the Forge of the session", |app| {
                Live::play(app).is_some_and(|play| play.link.item_forge_panel().preview.selected)
            })?;
            live.client.press_own_key("0152-item-forge-open")?;
            // Each item is of its own kind but the last one of the first page.
            let full = u64::try_from(wire::PAGE_SIZE)?;
            let first = (1..=full)
                .map(|handle| item(handle, 0))
                .collect::<Result<Vec<_>, _>>()?;
            let last = wire::Item {
                handle: item(full + 1, 0)?.handle,
                ..item(full, 0)?
            };
            for (after, next, items) in [(0, Some(full), first), (full, None, vec![last])] {
                let (id, request) = preview(&mut live)?;
                assert_eq!(request.selection, wire::Selection::BrowseSlots { after });
                let places = vec![5; items.len()];
                let page = wire::Page {
                    after,
                    next,
                    items,
                    resources: resources(30_000, 100, 2),
                };
                let payload = wire::Payload::SlotPage(page, places);
                answer(&mut live, id, request.nonce, payload)?;
            }
            // Only both pages together have a pair.
            live.client.shown("the item", cell(pair::Role::Fuse, 0))?;
        }
        Ok(())
    })
}

#[test]
fn a_polish_player_reads_and_uses_the_forge_in_polish() -> TestResult {
    use oteryn_client_ui::localization::{Language, with_language};
    scenario(|| {
        with_language(Language::Pl, || {
            for size in SIZES {
                let mut live = opened(size)?;
                live.reads("Kuźnia egzaltacji", window)?;
                live.reads("Wybierz przedmiot do fuzji", window)?;
                live.client
                    .click("Wymiana", |app| button_captioned(app, "Wymiana"))?;
                for caption in ["Zamień pył", "Zamień odłamki", "Zwiększ limit pyłu"] {
                    live.reads(caption, window)?;
                }
            }
            Ok(())
        })
    })
}
