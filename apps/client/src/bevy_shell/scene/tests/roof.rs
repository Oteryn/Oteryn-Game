//! A walk through a house: its roof hides while the player is inside.
use super::*;
use crate::bevy_shell::owner::ActivePlay;
use crate::play::feature_0011_world_interaction::protocol::use_receipts::{
    Error,
    served_view::{OWN, Served, actor, on_large_stack, tile},
};
use oteryn_session::{ActorPosition, EntityKind, world_map::tile_order};
use std::time::{Duration, Instant};

#[path = "batch22_fade.rs"]
mod batch22_fade;

const GROUND: &[(u8, u16)] = &[(0, 101)];
/// The columns and rows under the roof, and a tile that never has one.
const HOUSE: ([i32; 3], [i32; 3]) = ([101, 102, 103], [99, 100, 101]);
const OUTSIDE: (i32, i32) = (97, 97);

/// The visible sprites of the world that lie on the tile `(x, y)` of the player's floor.
fn layers(app: &mut App, (x, y): (i32, i32)) -> Result<usize, Error> {
    let host = app.world().non_send::<HostOwner>();
    let view = host.play.as_ref().ok_or("play")?.view.scene().view();
    let side = view.tile_px() as f32;
    let at = Vec2::from(view.tile_to_screen(TileCoord::new(x, y))) + Vec2::splat(side / 2.);
    let window = app.world().resource::<WorldViewport>().size.as_vec2();
    let center = Vec2::new(at.x - window.x / 2., window.y / 2. - at.y);
    let world = RenderLayers::layer(1);
    let mut query = app
        .world_mut()
        .query::<(&Sprite, &Transform, &RenderLayers)>();
    Ok(query
        .iter(app.world())
        .filter(|(sprite, transform, layer)| {
            **layer == world
                && sprite.custom_size == Some(Vec2::splat(side))
                && sprite.color.alpha() > 0.
                && transform.translation.truncate().abs_diff_eq(center, 0.1)
        })
        .count())
}

#[test]
fn the_roof_hides_while_the_player_is_inside() -> Result<(), Error> {
    fn scenario() -> Result<(), Error> {
        let mut tiles = Vec::new();
        for y in 94..=107 {
            tiles.extend((92..=109).map(|x| tile(ActorPosition { x, y, floor: 7 }, GROUND)));
        }
        // One floor up, a tile covers the one that is north-west of it.
        for y in HOUSE.1 {
            let above = |x: i32| ActorPosition {
                x: x + 1,
                y: y + 1,
                floor: 6,
            };
            tiles.extend(HOUSE.0.map(|x| tile(above(x), GROUND)));
        }
        tiles.sort_by_key(|tile| tile_order(&tile.position));
        let (mut served, view, link) = Served::join(tiles, 0)?;
        let (width, height) = view.scene().view().viewport_px();
        let mut host = HostOwner::new(None).map_err(|error| error.to_string())?;
        host.play = Some(ActivePlay { view, link });
        let mut app = App::new();
        app.insert_non_send(host)
            .init_resource::<SceneCache>()
            .init_resource::<Time>()
            .init_resource::<Assets<Image>>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<ColorMaterial>>()
            .insert_resource(WorldViewport {
                origin: UVec2::ZERO,
                size: UVec2::new(width, height),
            })
            .add_systems(Update, project);
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        app.update();
        // From the west door to the east door and back in.
        for x in [100, 101, 102, 103, 104, 103] {
            let own = ActorPosition { x, ..OWN };
            let inside = HOUSE.0.contains(&x);
            let first_visible = if inside { 7 } else { 0 };
            if x != OWN.x {
                let player = actor(4, EntityKind::Player, own, 100);
                served.send_actors(own, Vec::new(), vec![player])?;
                served.send_map(own, first_visible, Vec::new())?;
            }
            {
                let mut host = app.world_mut().non_send_mut::<HostOwner>();
                let play = host.play.as_mut().ok_or("play")?;
                served.tick_until("the step", &mut play.view, &play.link, |view| {
                    view.own() == TileCoord::new(x, own.y)
                        && view.scene().first_visible_floor() == first_visible
                        && view.camera_offset(Instant::now()).is_none()
                })?;
            }
            // The roof takes half a second to fade.
            app.world_mut()
                .resource_mut::<Time>()
                .advance_by(Duration::from_millis(600));
            app.update();
            let open = layers(&mut app, OUTSIDE)?;
            assert_ne!(open, 0, "no ground outside, player at {x}");
            for column in HOUSE.0 {
                for row in HOUSE.1 {
                    if (column, row) == (x, own.y) {
                        continue;
                    }
                    assert_eq!(
                        layers(&mut app, (column, row))?,
                        if inside { open } else { open + 1 },
                        "layers at {column}, {row}, player at {x}"
                    );
                }
            }
        }
        Ok(())
    }
    on_large_stack(scenario)
}
