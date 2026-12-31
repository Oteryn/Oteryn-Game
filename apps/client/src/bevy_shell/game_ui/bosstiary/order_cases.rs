//! The order of the window's requests: quick presses, the toolbar button and a boss room that takes
//! the lists away.
use super::{
    confirm_cases::{BOSS, Fixture, TestResult, page, restored_window, selected_slot, slots},
    *,
};
use crate::combat_input::PlayCommand;
use oteryn_client_runtime::boss_encounter::{catalogue::Page, encode_boss_key};
use tokio::sync::mpsc::UnboundedReceiver;

const SECOND: &str = "oteryn:creature.second_boss";

fn two_bosses() -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let mut page = Page::decode(&page()?).ok_or("page")?;
    let mut second = page.entries.first().cloned().ok_or("boss")?;
    second.key = SECOND.into();
    second.name = "Second boss".into();
    page.entries.push(second);
    Ok(page.encode().ok_or("page")?)
}

/// The next command must be this one.
fn next(
    commands: &mut UnboundedReceiver<PlayCommand>,
    kind: u32,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    match commands.try_recv()? {
        PlayCommand::Feature(command) if command.kind == kind => Ok(command.payload),
        other => Err(format!("expected {kind}, got {other:?}").into()),
    }
}

/// The Encounter page with two bosses; the first one is chosen.
fn encounter() -> Result<Fixture, Box<dyn std::error::Error>> {
    let (mut app, mut commands, outbox) = restored_window()?;
    next(&mut commands, 133)?;
    outbox.bevy_bosstiary_result(&accepted(two_bosses()?));
    tab(&mut app, BossTab::Encounter)?;
    Ok((app, commands, outbox))
}

#[test]
fn the_toolbar_button_reads_the_slots_once() -> TestResult {
    let (mut app, mut commands, outbox) = selected_slot()?;
    tab(&mut app, BossTab::Catalogue)?;
    assert!(commands.try_recv().is_err());
    // The "Boss Slots" button of the toolbar.
    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    owner.boss_tab = BossTab::Slots;
    owner.boss_slots_due = true;
    owner.poll_boss_slots();
    next(&mut commands, 491)?;
    app.update();
    outbox.bevy_bosstiary_result(&accepted(slots(5000)?));
    app.update();
    app.update();
    assert!(
        commands.try_recv().is_err(),
        "the slots were read a second time"
    );
    Ok(())
}

#[test]
fn quick_presses_are_all_sent_and_the_entry_names_the_picked_boss() -> TestResult {
    let (mut app, mut commands, outbox) = encounter()?;
    click(&mut app, Kind::Request(Intent::HazardQuery))?;
    assert!(next(&mut commands, 169)?.is_empty());
    // While the hazard level is on its way the player picks the other boss and enters.
    pick(&mut app, SLOT_LISTS, "Second boss")?;
    click(&mut app, Kind::Request(Intent::Enter))?;
    click(&mut app, Kind::Request(Intent::Enter))?;
    assert!(commands.try_recv().is_err());
    outbox.bevy_bosstiary_result(&accepted(vec![5, 3]));
    for _ in 0..3 {
        app.update();
    }
    let expected = encode_boss_key(SECOND).map_err(|error| format!("{error:?}"))?;
    assert_eq!(next(&mut commands, 178)?, expected);
    assert!(commands.try_recv().is_err(), "the entry was sent twice");
    Ok(())
}

#[test]
fn a_boss_picked_again_after_another_one_is_the_boss_entered() -> TestResult {
    let (mut app, mut commands, outbox) = encounter()?;
    click(&mut app, Kind::Request(Intent::HazardQuery))?;
    next(&mut commands, 169)?;
    for name in ["Second boss", "Confirmed boss", "Second boss"] {
        pick(&mut app, SLOT_LISTS, name)?;
    }
    click(&mut app, Kind::Request(Intent::Enter))?;
    outbox.bevy_bosstiary_result(&accepted(vec![5, 3]));
    for _ in 0..3 {
        app.update();
    }
    let expected = encode_boss_key(SECOND).map_err(|error| format!("{error:?}"))?;
    assert_eq!(next(&mut commands, 178)?, expected);
    Ok(())
}

#[test]
fn a_boss_picked_after_the_entry_does_not_change_it() -> TestResult {
    let (mut app, mut commands, outbox) = encounter()?;
    click(&mut app, Kind::Request(Intent::HazardQuery))?;
    next(&mut commands, 169)?;
    click(&mut app, Kind::Request(Intent::Enter))?;
    pick(&mut app, SLOT_LISTS, "Second boss")?;
    outbox.bevy_bosstiary_result(&accepted(vec![5, 3]));
    for _ in 0..3 {
        app.update();
    }
    let expected = encode_boss_key(BOSS).map_err(|error| format!("{error:?}"))?;
    assert_eq!(next(&mut commands, 178)?, expected);
    Ok(())
}

#[test]
fn the_open_window_reads_its_lists_again_after_a_boss_room() -> TestResult {
    let (mut app, mut commands, outbox) = encounter()?;
    pick(&mut app, SLOT_LISTS, "Second boss")?;
    assert!(window_text(&mut app).contains("Selected boss: Second boss"));
    // A new activity starts with an empty panel.
    outbox.bevy_bosstiary_initialize();
    app.update();
    next(&mut commands, 133)?;
    outbox.bevy_bosstiary_result(&accepted(two_bosses()?));
    app.update();
    assert!(window_text(&mut app).contains("Selected boss: Second boss"));
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn the_open_slots_page_reads_its_slots_again_after_a_boss_room() -> TestResult {
    let (mut app, mut commands, outbox) = selected_slot()?;
    outbox.bevy_bosstiary_initialize();
    app.update();
    next(&mut commands, 133)?;
    outbox.bevy_bosstiary_result(&accepted(page()?));
    app.update();
    next(&mut commands, 491)?;
    outbox.bevy_bosstiary_result(&accepted(slots(5000)?));
    assert!(window_text(&mut app).contains("Slot 1: Confirmed boss"));
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn a_boss_picked_again_is_the_one_that_is_shown_and_entered() -> TestResult {
    let (mut app, mut commands, outbox) = encounter()?;
    click(&mut app, Kind::Request(Intent::HazardQuery))?;
    next(&mut commands, 169)?;
    pick(&mut app, SLOT_LISTS, "Second boss")?;
    assert!(window_text(&mut app).contains("Selected boss: Second boss"));
    pick(&mut app, SLOT_LISTS, "Confirmed boss")?;
    pick(&mut app, SLOT_LISTS, "Second boss")?;
    click(&mut app, Kind::Request(Intent::Enter))?;
    outbox.bevy_bosstiary_result(&accepted(vec![5, 3]));
    for _ in 0..5 {
        app.update();
    }
    let expected = encode_boss_key(SECOND).map_err(|error| format!("{error:?}"))?;
    assert_eq!(next(&mut commands, 178)?, expected);
    Ok(())
}

#[test]
fn refused_boss_slots_say_so_and_can_be_read_again() -> TestResult {
    let (mut app, mut commands, outbox) = restored_window()?;
    next(&mut commands, 133)?;
    outbox.bevy_bosstiary_result(&accepted(page()?));
    tab(&mut app, BossTab::Slots)?;
    next(&mut commands, 491)?;
    assert!(window_text(&mut app).contains("Loading boss slots"));
    let mut refused = accepted(vec![]);
    refused.status = oteryn_session::CommandStatus::Rejected;
    outbox.bevy_bosstiary_result(&refused);
    assert!(window_text(&mut app).contains("The boss slots could not be read."));
    assert!(commands.try_recv().is_err(), "the refusal is not repeated");
    click(&mut app, Kind::Request(Intent::SlotsDetailed))?;
    next(&mut commands, 491)?;
    outbox.bevy_bosstiary_result(&accepted(slots(5000)?));
    assert!(window_text(&mut app).contains("Slot 1: Confirmed boss"));
    Ok(())
}
