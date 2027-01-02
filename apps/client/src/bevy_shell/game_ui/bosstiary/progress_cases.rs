//! What the Boss Slots page tells about gold, points and bonuses.
use super::{
    confirm_cases::{BOSS, TestResult, selected_slot, slots},
    *,
};
use crate::bevy_shell::{
    game_ui::bestiary::widgets::{GREY, RED},
    text_outline::Outline,
};
use oteryn_client_runtime::boss_encounter::bosstiary_slots::BossSlotReply;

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

#[test]
fn the_slots_page_names_the_next_bonus_and_the_kills_of_the_boosted_boss() -> TestResult {
    let (mut app, mut commands, outbox) = selected_slot()?;
    assert!(!window_text(&mut app).contains("Kill bonus"));
    let mut reply = BossSlotReply::decode(&slots(5_000)?).ok_or("slots")?;
    // 260 points give 50%; the server gives 51% from 270 points.
    reply.points = 260;
    reply.bonus = 50;
    let details = reply.details.as_mut().ok_or("details")?;
    details.base_bonus = 50;
    details.boosted = BOSS.into();
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .boss_encounter_request(Intent::SlotsDetailed);
    commands.try_recv()?;
    outbox.bevy_bosstiary_result(&accepted(reply.encode().ok_or("slots")?));
    let text = window_text(&mut app);
    for line in [
        "Equipment Loot Bonus: 50% Next: 51%",
        "260/270",
        "Boosted Boss: Confirmed boss",
        "Kill bonus: 3x",
    ] {
        assert!(text.lines().any(|shown| shown == line), "{line}: {text}");
    }
    let world = app.world_mut();
    let filled = world
        .query::<&crate::bevy_shell::game_ui::parts::Progress>()
        .iter(world)
        .any(|bar| (bar.value, bar.max) == (260, 270));
    assert!(filled, "the points fill their bar");
    Ok(())
}
