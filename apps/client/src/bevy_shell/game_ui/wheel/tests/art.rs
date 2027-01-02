//! The wheel drawn from the player's own pictures, which these tests make in code.
use super::*;
use crate::bevy_shell::local_art::{Art, tests::write};

const SMALL: Art = Art::new("images/skillwheel/icons-skillwheel-smallperks.png", 208, 16);
const GROUND: Art = Art::new("images/skillwheel/backdrop_skillwheel.png", 522, 522);
const KNIGHT: Art = Art::new(
    "images/skillwheel/backdrop_skillwheel_front_knight.png",
    522,
    522,
);

/// A knight whose first slices carry perks the strips show.
fn perks() -> Result<WheelPanel, Box<dyn std::error::Error>> {
    let mut panel = model();
    let reply = panel.diagram.reply.as_mut().ok_or("reply")?;
    reply.nodes[0].name = "Mana Leech".into();
    reply.nodes[0].per_point = vec!["Mitigation multiplier: +0.03 percentage points".into()];
    reply.nodes[1].name = "Gem Vessel".into();
    reply.nodes[2].name = "Revelation Mastery".into();
    reply.revelations[2].name = "Combat Mastery".into();
    Ok(panel)
}
/// The left edges and the heights of the drawn cells of strips.
fn cells(app: &mut App) -> Vec<(f32, f32)> {
    app.world_mut()
        .query::<&ImageNode>()
        .iter(app.world())
        .filter_map(|image| image.rect)
        .map(|rect| (rect.min.x, rect.height()))
        .collect()
}
fn wheel_pixel(app: &mut App, x: usize, y: usize) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let world = app.world_mut();
    let image = world
        .query_filtered::<&ImageNode, With<Round>>()
        .single(world)?
        .image
        .clone();
    let images = world.resource::<Assets<Image>>();
    let data = images.get(&image).and_then(|image| image.data.as_ref());
    let at = (y * 522 + x) * 4;
    Ok(data
        .and_then(|data| data.get(at..at + 4))
        .ok_or("pixel")?
        .to_vec())
}

#[test]
fn the_folder_dresses_the_wheel_and_its_perks() -> TestResult {
    let folder = tempfile::tempdir()?;
    for art in [art::MEDIUM, art::LARGE, SMALL, GROUND, KNIGHT] {
        write(folder.path(), art)?;
    }
    let (mut app, _commands, _outbox) = fixture_with_art(perks()?, None, Some(folder.path()))?;
    let drawn = cells(&mut app);
    // Mana Leech, the Gem Vessel, Combat Mastery with a crown, and the shield of mitigation.
    for cell in [
        (5. * 30., 30.),
        (37. * 30., 30.),
        (48. * 30., 30.),
        (4. * 16., 16.),
    ] {
        assert!(drawn.contains(&cell), "{cell:?} of {drawn:?}");
    }
    assert_eq!(wheel_pixel(&mut app, 100, 90)?, [100, 90, 40, 255]);
    // Without the pictures of the corners their built-in buttons stay.
    assert!(says(&mut app, "-"));
    Ok(())
}

#[test]
fn the_built_in_wheel_stays_without_the_folder() -> TestResult {
    let (mut app, _commands, _outbox) = fixture(perks()?)?;
    assert_eq!(cells(&mut app), vec![]);
    let bare = app.world().resource::<State>().faces.is_none();
    assert!(bare && says(&mut app, "-"));
    assert_ne!(wheel_pixel(&mut app, 100, 90)?, [100, 90, 40, 255]);
    Ok(())
}

#[test]
fn a_mod_is_shown_by_the_cell_of_its_number() {
    let left = |modifier| art::modifier(modifier).and_then(|icon| Some(icon.cell?[0]));
    assert_eq!(left((0, 48)), Some(48 * 30));
    assert_eq!(left((0, 49)), None);
    assert_eq!(left((1, 7)), Some(7 * 35));
    // The arrow stands for the effect the server gives.
    assert_eq!(left((1, 82)), Some(83 * 35));
    assert_eq!(left((1, 105)), None);
}
