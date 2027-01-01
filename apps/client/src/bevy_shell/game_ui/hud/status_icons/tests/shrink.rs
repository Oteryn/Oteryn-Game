//! The conditions over the map grow in and shrink out.
use super::*;
use bevy::time::TimeUpdateStrategy;
use std::time::Duration;

/// The names and the drawn sizes of the icons over the map.
fn strip(app: &mut App) -> Result<Vec<(String, f32)>, Box<dyn std::error::Error>> {
    let world = app.world_mut();
    let row = world
        .query::<(Entity, &Name)>()
        .iter(world)
        .find_map(|(entity, name)| (name.as_str() == "HUD condition icons").then_some(entity))
        .ok_or("strip")?;
    Ok(world
        .get::<Children>(row)
        .into_iter()
        .flatten()
        .filter_map(|icon| {
            let name = world.get::<Name>(*icon)?.as_str().to_owned();
            let size = world
                .get::<UiTransform>(*icon)
                .map_or(1., |own| own.scale.y);
            Some((name, size))
        })
        .collect())
}

fn steps(app: &mut App, milliseconds: u64) {
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
        milliseconds,
    )));
    app.update();
}

#[test]
fn a_condition_over_the_map_grows_in_and_shrinks_out() -> TestResult {
    let (mut app, _commands, _outbox) = super::super::super::tests::app()?;
    steps(&mut app, 50);
    publish(&app, conditions(&[(1, 0)]), default(), default(), default())?;
    steps(&mut app, 50);
    let growing = strip(&mut app)?;
    assert!(
        matches!(growing.as_slice(), [(name, size)] if name == "Poison" && *size < 0.9),
        "{growing:?}"
    );
    steps(&mut app, 250);
    assert_eq!(strip(&mut app)?, [("Poison".to_owned(), 1.)]);

    // Haste starts while the poison ends: the old icon keeps its place until it is gone.
    publish(
        &app,
        conditions(&[(13, 0)]),
        default(),
        default(),
        default(),
    )?;
    steps(&mut app, 50);
    steps(&mut app, 50);
    let both = strip(&mut app)?;
    assert!(
        matches!(
            both.as_slice(),
            [(old, out), (new, grown)]
                if old == "Poison" && new == "Haste" && *out < 1. && *grown > 0.
        ),
        "{both:?}"
    );
    steps(&mut app, 250);
    assert_eq!(strip(&mut app)?, [("Haste".to_owned(), 1.)]);
    // The box of the side panel never holds an ended condition.
    assert_eq!(keys(&mut app)?, ["Haste"]);
    Ok(())
}
