
use super::*;

#[test]
fn creature_row_follows_otui_portrait_bar_and_gutter() -> live_state_tests::TestResult {
    let (mut app, _commands, _outbox) = super::super::super::tests::app()?;
    let mut frames = app
        .world_mut()
        .query_filtered::<(&Node, &ChildOf), With<TargetFrame>>();
    let mut fills = app
        .world_mut()
        .query_filtered::<&ChildOf, With<HealthFill>>();
    let world = app.world();
    let (portrait, parent) = frames.iter(world).next().ok_or("portrait")?;
    assert_eq!((portrait.width, portrait.height), (px(20.), px(20.)));
    let row = world.get::<Node>(parent.parent()).ok_or("battle row")?;
    assert_eq!((row.height, row.margin.bottom), (px(20.), px(5.)));
    let bar = fills.iter(world).next().ok_or("health fill")?.parent();
    let track = world.get::<Node>(bar).ok_or("health track")?;
    assert_eq!((track.left, track.right), (px(25.), px(5.)));
    assert_eq!((track.top, track.height), (px(15.), px(5.)));
    Ok(())
}

#[test]
fn hidden_category_uses_the_same_inset_as_a_pressed_filter() {
    let idle = filter_edge(false, false, false);
    let checked = filter_edge(true, false, false);
    assert_ne!(idle, filter_edge(false, true, false));
    assert_ne!(checked, idle);
    assert_eq!(checked, filter_edge(false, false, true));
    assert_eq!(checked.top, idle.bottom);
    assert_ne!(checked, filter_edge(true, true, false));
}
