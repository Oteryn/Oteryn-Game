//! Purchases without a shown price, and a tier that goes to a second item of the same kind.
use super::{
    batch7_fusion::{CAPABILITIES, browse, cell, control, preview, resources, sword, window},
    *,
};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::live_client_tests::Live,
};
use bevy::ui::InteractionDisabled;
use oteryn_client_runtime::cui3::item_forge::COMMAND_TYPE_ITEM_FORGE;

/// The Forge opened with its keys; the server has told nothing yet.
fn asked(size: [u32; 2]) -> TestResult<Live> {
    let mut live = Live::new(size, &CAPABILITIES, &[])?;
    live.client.wait("the Forge of the session", |app| {
        Live::play(app).is_some_and(|play| play.link.item_forge_panel().preview.selected)
    })?;
    live.client.press_own_key("0152-item-forge-open")?;
    Ok(live)
}
fn show_tab(live: &mut Live, tab: Tab) -> TestResult {
    live.client
        .click(tab.label(), |app| button_captioned(app, tab.label()))
}

#[test]
fn the_dust_limit_is_sold_only_after_its_price_is_shown() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = asked(size)?;
            show_tab(&mut live, Tab::Conversion)?;
            let raise = Kind::Convert(Operation::DustLimit);
            let dark = |app: &mut App| {
                control(raise)(app)
                    .is_some_and(|button| app.world().get::<InteractionDisabled>(button).is_some())
            };
            live.client.wait("the button without a price", |app| {
                control(raise)(app).is_some()
            })?;
            assert!(dark(&mut live.client.app), "the price is unknown");

            browse(&mut live, Vec::new(), resources(0, 100, 0))?;
            live.reads("Raise limit from", window)?;
            live.reads("to 120", window)?;
            assert!(!dark(&mut live.client.app));
            live.client.click("the raise", control(raise))?;
            let (_, payload) = live.request(COMMAND_TYPE_ITEM_FORGE)?;
            let sent = Request::decode(&payload).ok_or("the forge request")?;
            assert_eq!(sent.operation, Operation::DustLimit);
        }
        Ok(())
    })
}

#[test]
fn a_tier_goes_to_a_second_item_of_the_same_kind() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = asked(size)?;
            let club = |handle, tier| -> TestResult<wire::Item> {
                Ok(wire::Item {
                    maximum_tier: 2,
                    ..sword(handle, tier)?
                })
            };
            let (donor, receiver) = (club(30, 2)?, club(31, 0)?);
            let chosen = wire::Selection::Pair {
                operation: Operation::Transfer,
                first: receiver.handle,
                second: donor.handle,
                boost: false,
                protect: false,
            };
            browse(
                &mut live,
                vec![donor, receiver],
                resources(1_000_000, 100, 5),
            )?;
            show_tab(&mut live, Tab::Transfer)?;
            live.client.click("the donor", cell(pair::Role::Donor, 0))?;
            live.client
                .click("the receiver", cell(pair::Role::Receiver, 0))?;
            let (_, request) = preview(&mut live)?;
            assert_eq!(request.selection, chosen);
        }
        Ok(())
    })
}
