//! The wheel of another character: the server refuses every request and the own wheel stays.
use super::*;
use crate::bevy_shell::{
    click_harness::player_keys::button_captioned, game_ui::wheel::inspect::Field,
};

const INSPECT: &str = "Inspect Character Wheel";
const CHARACTER: &str = "01890a5d-ac96-774b-bcce-b302099a8058";

fn field(app: &mut App) -> Option<Entity> {
    app.world_mut()
        .query_filtered::<Entity, With<Field>>()
        .single(app.world())
        .ok()
}

/// Replaces the text of the character field with the keyboard and clicks the button below it.
fn inspect(live: &mut Live, character: &str) -> TestResult {
    let client = &mut live.client;
    client.click_scrolled("the character field", field)?;
    client.option_type("the character field", field, character)?;
    client.click_scrolled(INSPECT, |app| button_captioned(app, INSPECT))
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
            inspect(&mut live, "Ally")?;
            live.shows("Enter a valid character ID.")?;

            inspect(&mut live, CHARACTER)?;
            let id = live.asks_for(
                "the wheel of the other character",
                preview::COMMAND_TYPE_WHEEL_INSPECT_CHARACTER,
                &identity,
            )?;
            // `connection/routing/wheel_presentation.rs` of dispatch answers every identity so.
            live.server.refuse(id, preview::WHEEL_INSPECT_REFUSAL)?;
            live.shows("Sorry, not possible.")?;

            slice_says(&mut live, CENTRE, "Gem Vessel\n50 / 50")?;
            totals(&mut live, 50, 30)?;
            // The own wheel can still be changed.
            press(&mut live, "Revelation Mastery", &Kind::Node(MASTERY))?;
            previewed(&mut live, 7, spread(1))?;
            slice_says(&mut live, MASTERY, "Revelation Mastery\n1 / 75")?;
        }
        Ok(())
    })
}
