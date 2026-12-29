//! The outfit window's creature widget, painted from the pinned sprites in the whole client.
use super::*;
use crate::bevy_shell::click_harness::{Client, SIZES, TestResult, scenario};

fn find(app: &mut App, wanted: impl Fn(&Kind) -> bool) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Action)>()
        .iter(world)
        .find_map(|(entity, action)| wanted(&action.kind).then_some(entity))
}

/// The picture that a visible node of the window shows, once its last drawing has ended.
fn picture(app: &mut App) -> Option<Vec<u8>> {
    let state = app.world().resource::<State>();
    if state.draw.is_some() {
        return None;
    }
    let handle = state.image.clone()?;
    let world = app.world_mut();
    let shown = world
        .query::<(&ImageNode, &ComputedNode, &InheritedVisibility)>()
        .iter(world)
        .any(|(image, node, visibility)| {
            image.image == handle && visibility.get() && node.size().cmpgt(Vec2::ZERO).all()
        });
    if !shown {
        return None;
    }
    world.resource::<Assets<Image>>().get(&handle)?.data.clone()
}

/// The pixels of a finished picture, 96 on each side, that the creature covers; the panel shows
/// through the others.
fn painted(pixels: &[u8]) -> usize {
    if pixels.len() != 96 * 96 * 4 {
        return 0;
    }
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[3] != 0)
        .count()
}

/// `UICreature::drawSelf` draws the creature of the chosen outfit into the widget.
#[test]
fn the_outfit_window_paints_the_creature_and_repaints_the_chosen_outfit() -> TestResult {
    scenario(|| {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                let mut panel = panel();
                panel.open = true;
                outbox.bevy_outfit_test_panel(panel);
                Ok(())
            })?;
            {
                let mut state = client.app.world_mut().resource_mut::<State>();
                state.artwork = Some(preview::Assets::load(&root)?);
                state.dirty = true;
            }
            // The standing creature keeps one frame, so that only the outfit changes the picture.
            client.click("Movement off", |app| {
                find(app, |kind| {
                    matches!(kind, Kind::Preview(animation::Control::Movement(false)))
                })
            })?;
            for _ in 0..3 {
                client.app.update();
            }
            let mut knight = Vec::new();
            let drawn = client.wait("the picture of the knight", |app| {
                knight = picture(app).unwrap_or_default();
                painted(&knight) > 0
            });
            let fault = &client.app.world().resource::<State>().art_error;
            drawn.map_err(|error| format!("{error}: {fault:?}"))?;
            assert!(
                painted(&knight) < 96 * 96,
                "{size:?}: the picture has no free pixel"
            );

            client.click("the mage outfit", |app| {
                find(
                    app,
                    |kind| matches!(kind, Kind::Outfit(key) if key == "mage"),
                )
            })?;
            client.wait("the picture of the mage", |app| {
                picture(app).is_some_and(|mage| painted(&mage) > 0 && mage != knight)
            })?;
        }
        Ok(())
    })
}
