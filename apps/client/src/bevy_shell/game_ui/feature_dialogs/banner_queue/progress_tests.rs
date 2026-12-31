//! A new level and a new skill level on the paper banner.
use super::*;
use oteryn_session::skill_display::SkillDisplay;
use tests::{SHOWN, advance, alpha, app, mark, text};

fn width(app: &mut App) -> Val {
    let world = app.world_mut();
    world
        .query_filtered::<&Node, With<paper::Paper>>()
        .iter(world)
        .map(|node| node.width)
        .next()
        .unwrap_or_default()
}

/// Two answers of the server to the skills question, as the client reads them.
fn answer(outbox: &crate::play::Outbox, level: u32, sword: u16) -> tests::Result {
    let mut display = SkillDisplay {
        level,
        ..Default::default()
    };
    display.trained.skills[3].level = sword;
    display.loyalty_levels[3] = sword;
    outbox.bevy_skill_display_fixture(&display.encode().ok_or("skills")?);
    Ok(())
}

#[test]
fn a_new_level_and_a_new_skill_open_a_paper_banner() -> tests::Result {
    let (mut app, outbox) = app()?;
    answer(&outbox, 42, 70)?;
    app.update();
    assert!(text(&mut app).is_empty(), "the first answer is no advance");

    answer(&outbox, 43, 71)?;
    app.update();
    assert_eq!(
        text(&mut app),
        "Level 43!: You gained hit points, mana, and capacity."
    );
    assert_eq!(width(&mut app), px(0.), "the paper is rolled up");
    advance(&mut app, 90);
    assert_eq!(width(&mut app), px(289. * 2. / 7.));
    assert_eq!(mark(&mut app).as_deref(), Some("control-skills"));
    advance(&mut app, 270);
    assert_eq!((width(&mut app), alpha(&mut app)), (px(289.), 0.));
    advance(&mut app, 400);
    assert_eq!(alpha(&mut app), 1.);

    advance(&mut app, SHOWN);
    assert_eq!(
        text(&mut app),
        "Sword Fighting: Your skill has advanced to level 71"
    );
    advance(&mut app, 90);
    assert_eq!(mark(&mut app), None, "a skill has its own picture");
    advance(&mut app, SHOWN);
    answer(&outbox, 42, 71)?;
    app.update();
    assert!(text(&mut app).is_empty(), "a lost level opens no banner");
    Ok(())
}
