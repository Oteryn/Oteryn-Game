//! The gold prices of the Charms page beside the gold the character has.
use super::*;
use crate::bevy_shell::{
    game_ui::bestiary::widgets::{GREY, RED},
    text_outline::Outline,
};

/// The colours of the lines that are exactly this text.
fn inks(app: &mut App, text: &str) -> Vec<Color> {
    let world = app.world_mut();
    world
        .query_filtered::<(&Text, &TextColor), Without<Outline>>()
        .iter(world)
        .filter_map(|(shown, ink)| (shown.0 == text).then_some(ink.0))
        .collect()
}

#[test]
fn a_charm_price_above_the_players_gold_is_red_and_its_button_disabled() -> Result {
    let (mut fixture, _book) = charms((1, Some(9), 200), None)?;
    fixture.outbox.bevy_hud_skills_fixture()?;
    // Clearing costs 3,000 gold here and resetting 100,000.
    for (gold, clear, reset) in [
        (2_999, false, false),
        (3_000, true, false),
        (100_000, true, true),
    ] {
        fixture.outbox.bevy_npc_gold(gold);
        fixture.app.update();
        let app = &mut fixture.app;
        for (question, price, payable) in [
            (Question::Clear, "3,000", clear),
            (Question::ResetAll, "100,000", reset),
        ] {
            assert_eq!(
                enabled(app, &Act::Ask(question)),
                payable,
                "{price} of {gold}"
            );
            // The footer may show the same number as the player's own gold.
            assert_eq!(
                inks(app, price).contains(&RED),
                !payable,
                "{price} of {gold}"
            );
            assert!(payable || !inks(app, price).contains(&GREY));
        }
    }
    Ok(())
}
