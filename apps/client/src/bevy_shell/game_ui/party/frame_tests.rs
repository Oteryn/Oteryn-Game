//! The window picture behind the party list.
use crate::bevy_shell::{
    click_harness::{Client, TestResult, scenario},
    ui::Skins,
};
use bevy::{
    asset::RenderAssetUsages,
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};

/// The window picture of the original client: its size, bevel and title bar.
const SIZE: UVec2 = UVec2::new(104, 117);
const BEVEL: f32 = 4.;
const TITLE: f32 = 17.;

#[test]
fn the_bevel_of_the_window_picture_draws_no_lines_across_the_party() -> TestResult {
    scenario(|| {
        let mut client = Client::new([1444, 1328], |_, outbox| {
            outbox.bevy_party_selected(true, true, "Leader");
            Ok(())
        })?;
        let world = client.app.world_mut();
        let picture = world.resource_mut::<Assets<Image>>().add(Image::new_fill(
            Extent3d {
                width: SIZE.x,
                height: SIZE.y,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            &[90, 90, 90, 255],
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        ));
        world.resource_mut::<Skins>().frame = picture.clone();
        client.link()?.open_party();
        let (root, window) = client.shown("the party", |app| {
            let world = app.world_mut();
            world
                .query::<(Entity, &Name)>()
                .iter(world)
                .find_map(|(entity, name)| (name.as_str() == "party.sidebar").then_some(entity))
        })?;
        let world = client.app.world();
        // The window may be drawn larger than in its own pixels; edges are rounded to whole ones.
        let scale = 1.
            / world
                .get::<ComputedNode>(root)
                .ok_or("no window")?
                .inverse_scale_factor;
        let content = Rect::from_corners(
            window.min + Vec2::new(BEVEL, TITLE) * scale,
            window.max - Vec2::splat(BEVEL) * scale,
        );
        let inner =
            Rect::from_corners(Vec2::new(BEVEL, TITLE), SIZE.as_vec2() - Vec2::splat(BEVEL));
        let mut middle = 0;
        for child in world.get::<Children>(root).ok_or("no content")?.iter() {
            let (Some(image), Some(node), Some(at)) = (
                world.get::<ImageNode>(child),
                world.get::<ComputedNode>(child),
                world.get::<UiGlobalTransform>(child),
            ) else {
                continue;
            };
            let (true, Some(part)) = (image.image == picture, image.rect) else {
                continue;
            };
            let place = Rect::from_center_size(at.translation, node.size());
            let shared = place.intersect(content);
            if shared.width() < 1. || shared.height() < 1. {
                continue;
            }
            middle += 1;
            // This part is repeated over the content, so a bevel in it becomes a line.
            assert!(
                inner.contains(part.min) && inner.contains(part.max),
                "{part:?} of the picture lies behind the content at {place:?}"
            );
        }
        assert_eq!(middle, 1, "one part of the picture lies behind the content");
        Ok(())
    })
}
