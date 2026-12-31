//! What the Boss Slots page tells about gold, points and bonuses.
use super::{
    confirm_cases::{TestResult, selected_slot},
    *,
};
use crate::bevy_shell::{
    game_ui::bestiary::widgets::{GREY, RED},
    text_outline::Outline,
};

#[test]
fn a_removal_fee_above_the_players_gold_is_red_and_the_button_disabled() -> TestResult {
    let (mut app, _commands, outbox) = selected_slot()?;
    for (gold, payable) in [(4_999, false), (5_000, true)] {
        outbox.bevy_npc_gold(gold);
        app.update();
        let world = app.world_mut();
        let disabled = world
            .query::<(&Action, Has<InteractionDisabled>)>()
            .iter(world)
            .find_map(|(action, disabled)| (action.kind == Kind::Remove(0)).then_some(disabled))
            .ok_or("remove button")?;
        assert_eq!(disabled, !payable, "with {gold} gold");
        let ink = world
            .query_filtered::<(&Text, &TextColor), Without<Outline>>()
            .iter(world)
            .find_map(|(text, ink)| (text.0 == "5,000 gold").then_some(ink.0))
            .ok_or("fee")?;
        assert_eq!(ink, if payable { GREY } else { RED }, "with {gold} gold");
    }
    Ok(())
}
