//! OK and Apply save the points the player confirmed, also when the server's preview comes later;
//! gems and presets take a click only while it does something.
use super::{
    batch16_clicks::{
        MASTERY, WHEEL, allocation, change, current, open, press, preview_answered, previewed,
        slice_point, spread, step as press_step,
    },
    *,
};
use crate::bevy_shell::click_harness::{SIZES, scenario};
use bevy::ui::InteractionDisabled;

#[test]
fn apply_saves_the_points_of_the_click_and_no_later_ones() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = open(size)?;
            let point = slice_point(&mut live.client, MASTERY)?;
            live.client.player_click_at(point)?;
            press_step(&mut live.client, WheelChange::Add(1))?;
            press(&mut live, "Apply", &Kind::Apply)?;
            // The right button would give all the points that are left.
            live.client.player_right_click_at(point)?;
            preview_answered(&mut live, 7, spread(1))?;
            let (_, asked) = live.asks("the save", WHEEL)?;
            assert_eq!(asked, change(1, 7, spread(1), &asked, true)?);
        }
        Ok(())
    })
}

#[test]
fn cancel_takes_back_an_ok_that_waits() -> TestResult {
    let (mut app, _commands, outbox) = fixture(model())?;
    step(&mut app, 14, ADD)?;
    activate_kind(&mut app, Kind::Ok)?;
    assert!(panel(&app)?.open, "the preview of the point comes first");
    activate_kind(&mut app, Kind::Close)?;
    assert!(!panel(&app)?.open);

    publish(&outbox, model());
    app.update();
    app.update();
    assert!(panel(&app)?.open, "the next window stays open");
    control(&mut app, Kind::Ok)?;
    Ok(())
}

#[test]
fn a_gem_is_revealed_only_while_the_client_reads_nothing() -> TestResult {
    let mut p = model();
    p.gems.selected = true;
    p.confirmed_atelier
        .as_mut()
        .ok_or("atelier")?
        .quality_quotes = vec![quote()];
    let (mut app, mut commands, outbox) = fixture(p)?;
    let dark = |app: &mut App| -> Result<bool, Box<dyn std::error::Error>> {
        let button = control(app, Kind::Reveal(0))?;
        Ok(app.world().get::<InteractionDisabled>(button).is_some())
    };
    open_tab(&mut app, GEMS);
    let mut read = panel(&app)?;
    assert!(read.gems.pending.is_some(), "the values of the gems");
    assert!(dark(&mut app)?);

    read.gems.pending = None;
    publish(&outbox, read);
    app.update();
    assert!(!dark(&mut app)?);
    while commands.try_recv().is_ok() {}
    activate_kind(&mut app, Kind::Reveal(0))?;
    assert_eq!(
        mutation(&mut commands)?,
        atelier::Mutation::Reveal { quality: 0 }
    );
    Ok(())
}

#[test]
fn a_preset_with_a_lost_gem_can_be_chosen_and_deleted() -> TestResult {
    let mut p = model();
    let hunt = p.build_code();
    p.vessels[0] = Some([9; 16]);
    let lost = p.named_build_code();
    p.vessels[0] = None;
    p.preset_book.insert("Hunt", &hunt)?;
    p.preset_book.insert("Lost", &lost)?;
    p.preset_fields[0] = "Hunt".into();
    let (mut app, _commands, _outbox) = fixture(p)?;
    pick_preset(&mut app, 1)?;
    app.update();
    assert!(says(&mut app, "Current Preset: Lost"));
    assert_eq!(panel(&app)?.vessels, [None; 4], "the draft stays");
    activate_kind(&mut app, Kind::Preset(presets::Action::Delete))?;
    assert!(says(
        &mut app,
        "Do you really want to delete the preset 'Lost'?"
    ));
    Ok(())
}

/// The window of OK is the only place where the player reads why the server took no points.
#[test]
fn ok_keeps_the_window_of_a_refused_save() -> TestResult {
    scenario(|| {
        let size = SIZES[0];
        let mut live = open(size)?;
        let point = slice_point(&mut live.client, MASTERY)?;
        live.client.player_click_at(point)?;
        press_step(&mut live.client, WheelChange::Add(1))?;
        previewed(&mut live, 7, spread(1))?;
        press(&mut live, "Ok", &Kind::Ok)?;
        let (id, _) = live.asks("the save", WHEEL)?;
        assert!(live.client.link()?.wheel_panel().open, "no answer yet");
        live.server
            .accept(id, &allocation(true, 7, spread(0), None)?)?;
        current(&mut live, 7, spread(0))?;
        live.shows("The server refused the change")?;
        assert!(live.client.link()?.wheel_panel().open);
        Ok(())
    })
}

#[test]
fn apply_waits_for_the_values_of_the_gems() -> TestResult {
    let mut p = model();
    p.points[14] = 9;
    p.gems.pending = Some(oteryn_client_runtime::gem_presentation::Request {
        nonce: 1,
        revision: 3,
    });
    let (mut app, mut commands, outbox) = fixture(p)?;
    activate_kind(&mut app, Kind::Apply)?;
    assert!(commands.try_recv().is_err(), "the gems are read first");
    let mut read = panel(&app)?;
    read.gems.pending = None;
    publish(&outbox, read);
    app.update();
    let PlayCommand::Wheel(command) = commands.try_recv()? else {
        return Err("the save".into());
    };
    let request = wheel::decode_wheel_request(&command.payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!((request.action, request.points[14]), (1, 9));
    Ok(())
}

#[test]
fn refresh_reads_the_refused_values_of_the_gems_again() -> TestResult {
    let mut p = model();
    p.gems.selected = true;
    p.gems.last_revision = Some(3);
    let (mut app, mut commands, outbox) = fixture(p)?;
    open_tab(&mut app, GEMS);
    assert!(commands.try_recv().is_err(), "a refusal is not repeated");
    open_tab(&mut app, super::super::WHEEL);
    activate_kind(&mut app, Kind::Refresh)?;
    assert!(matches!(commands.try_recv()?, PlayCommand::Wheel(_)));
    // The same Atelier comes back.
    let mut read = panel(&app)?;
    read.pending = None;
    publish(&outbox, read);
    open_tab(&mut app, GEMS);
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("the values of the gems".into());
    };
    assert_eq!((command.capability, command.kind), (148, 6121));
    Ok(())
}

#[test]
fn a_gem_goes_only_into_the_chosen_vessel() -> TestResult {
    let mut p = model();
    p.confirmed_atelier.as_mut().ok_or("atelier")?.gems = vec![loose_gem(1, vec![48])];
    let (mut app, _commands, _outbox) = fixture(p)?;
    open_tab(&mut app, GEMS);
    // An older server keeps the vessels by domain, so only the first one takes this gem.
    for (slot, taken) in [(0, true), (1, false)] {
        activate_kind(&mut app, Kind::Vessel(slot))?;
        app.update();
        let place = control(&mut app, Kind::Place([1; 16], 0))?;
        let dark = app.world().get::<InteractionDisabled>(place).is_some();
        assert_eq!(!dark, taken, "vessel {slot}");
    }
    Ok(())
}

#[test]
fn applied_points_missing_in_the_preset_are_asked_about() -> TestResult {
    let mut p = model();
    let code = p.build_code();
    p.preset_book.insert("Hunt", &code)?;
    p.preset_book.insert("Raid", &code)?;
    p.preset_fields[0] = "Hunt".into();
    p.points[14] = 9;
    p.confirmed_wheel.as_mut().ok_or("wheel")?.points = p.points;
    let (mut app, _commands, _outbox) = fixture(p)?;
    pick_preset(&mut app, 1)?;
    app.update();
    assert!(says(
        &mut app,
        "You have not saved the changes you made to preset 'Hunt'."
    ));
    let shown = panel(&app)?;
    assert_eq!((shown.points[14], &*shown.preset_fields[0]), (9, "Hunt"));
    Ok(())
}
