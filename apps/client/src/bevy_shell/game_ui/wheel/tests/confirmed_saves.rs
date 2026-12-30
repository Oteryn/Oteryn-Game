//! OK and Apply save the points the player confirmed, also when the server's preview comes later;
//! gems and presets take a click only while it does something.
use super::{
    batch16_clicks::{
        MASTERY, WHEEL, change, open, press, preview_answered, slice_point, spread,
        step as press_step,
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
