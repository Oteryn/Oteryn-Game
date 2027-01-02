//! The marked row of the death table and the click that moves the mark.
use super::*;
use bevy::picking::{
    backend::HitData,
    events::{Pointer, PointerClick},
    pointer::{Location, PointerButton, PointerId},
};

/// The row of this death and its grey shades: of the row and of its text.
fn row(app: &mut App, cause: &str) -> Result<(Entity, Color, Color), Box<dyn std::error::Error>> {
    let (row, ink) = app
        .world_mut()
        .query_filtered::<(&Text, &TextColor, &ChildOf), Without<crate::bevy_shell::text_outline::Outline>>()
        .iter(app.world())
        .find_map(|(text, ink, row)| (text.0 == cause).then_some((row.parent(), ink.0)))
        .ok_or("the row")?;
    let back = app.world().get::<BackgroundColor>(row).ok_or("its shade")?;
    Ok((row, back.0, ink))
}

fn grey(value: u8) -> Color {
    Color::srgb_u8(value, value, value)
}

#[test]
fn the_first_death_is_marked_until_the_player_clicks_another() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    app.update();
    let deaths = Kind::Tab(Tab::Character(CharacterTab::RecentDeaths));
    click(&mut app, deaths)?;
    command(&outbox, &mut commands)?;
    let causes = ["Died by a dragon", "Died by a rat", "Died by a wolf"];
    let list = causes
        .iter()
        .map(|cause| (1_700_000_000_123, (*cause).into()));
    response(
        &outbox,
        TabView::RecentDeaths(list.collect())
            .encode_extended(&TabExtension {
                vocation_id: None,
                deaths: Some(vec![
                    DeathDetails {
                        level: 41,
                        killer: String::new(),
                        most_damage: String::new(),
                        unjustified: false,
                    };
                    causes.len()
                ]),
            })
            .map_err(|_| "encode deaths")?,
    );
    app.update();
    let shades = |app: &mut App| -> Result<Vec<(Color, Color)>, Box<dyn std::error::Error>> {
        causes
            .iter()
            .map(|cause| row(app, cause).map(|(_, back, ink)| (back, ink)))
            .collect()
    };
    let marked = (grey(88), grey(244));
    let odd = (grey(65), grey(192));
    let even = (grey(72), grey(192));
    assert_eq!(shades(&mut app)?, [marked, odd, even]);

    let (entity, _, _) = row(&mut app, causes[1])?;
    app.world_mut().trigger(PointerClick {
        entity,
        pointer: Pointer::new(
            PointerId::Mouse,
            Location {
                target: bevy::camera::NormalizedRenderTarget::None {
                    width: 1024,
                    height: 720,
                },
                position: Vec2::ZERO,
            },
        ),
        button: PointerButton::Primary,
        hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
        duration: std::time::Duration::ZERO,
        count: 1,
    });
    app.update();
    assert_eq!(shades(&mut app)?, [even, marked, even]);
    Ok(())
}
