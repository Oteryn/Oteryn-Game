//! The wheel of another character: the server refuses every request and the own wheel stays.
use super::*;
use crate::{bevy_shell::click_harness::Client, play::WheelControl};

const CHARACTER: &str = "01890a5d-ac96-774b-bcce-b302099a8058";

/// OTClient asks for another wheel from the character window, which the client does not have yet;
/// the request takes the way of every control of the window.
fn inspect(client: &Client, character: &str) -> TestResult<bool> {
    let link = client.link()?;
    Ok(link.wheel_control_bound(
        &link.wheel_panel(),
        WheelControl::InspectCharacter(character.into()),
    ))
}

#[test]
fn the_wheel_of_another_character_is_refused_and_the_own_wheel_stays() -> TestResult {
    let mut identity = Vec::new();
    for pair in CHARACTER.replace('-', "").as_bytes().chunks(2) {
        identity.push(u8::from_str_radix(std::str::from_utf8(pair)?, 16)?);
    }
    scenario(move || {
        for size in SIZES {
            let mut live = open(size)?;
            // Not an identity: nothing goes out, so the next command is the one below.
            assert!(!inspect(&live.client, "Ally")?);
            live.shows("Enter a valid character ID.")?;

            assert!(inspect(&live.client, CHARACTER)?);
            let id = live.asks_for(
                "the wheel of the other character",
                preview::COMMAND_TYPE_WHEEL_INSPECT_CHARACTER,
                &identity,
            )?;
            // `connection/routing/wheel_presentation.rs` of dispatch answers every identity so.
            live.server.refuse(id, preview::WHEEL_INSPECT_REFUSAL)?;
            live.shows("Sorry, not possible.")?;

            slice_says(&mut live, CENTRE, "50 / 50", "Gem Vessel")?;
            left(&mut live, 30)?;
            // The own wheel can still be changed.
            let point = slice_point(&mut live.client, MASTERY)?;
            live.client.player_click_at(point)?;
            step(&mut live.client, WheelChange::Add(1))?;
            previewed(&mut live, 7, spread(1))?;
            slice_says(&mut live, MASTERY, "1 / 75", "Revelation Mastery")?;
        }
        Ok(())
    })
}
