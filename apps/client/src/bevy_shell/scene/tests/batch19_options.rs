//! Zoom, light and floor options, set with the pointer and seen on the drawn tiles.
use super::*;
use crate::{
    bevy_shell::click_harness::{Client, SIZES, TestResult, scenario},
    play::{PlayView, Pushed},
};
use oteryn_session::{
    ActorPosition,
    world_clock::WorldClock,
    world_map::{MapDefinition, MapItem, MapOrigin, MapTile, MapViewHeader, WorldMapViewSnapshot},
};

/// The player stands at (100, 100).
const OWN: i32 = 100;
/// A tile of the player's floor, seen from the player.
const NEAR: IVec2 = IVec2::new(2, -1);
/// A tile one floor below the player, where it is drawn: one tile down and right of its place.
const BELOW: IVec2 = IVec2::new(3, 3);
/// The scene is this many tiles wide and high.
const SCENE: Vec2 = Vec2::new(15., 11.);

const GRAPHICS: &str = "options.page.Graphics";

pub(super) fn grass(x: i32, y: i32, floor: i16) -> MapTile {
    MapTile {
        position: ActorPosition { x, y, floor },
        items: vec![MapItem {
            definition: MapDefinition::Item(std::num::NonZeroU32::MIN),
            count: 1,
            sub_type: 0,
            origin: MapOrigin::DisplayOnly,
            appearance_id: 4526,
        }],
        more: false,
        ground_speed: 0,
    }
}

/// The player on the floor above the surface, with one tile there and one on the surface.
fn on_a_roof(owner: &mut HostOwner, clock: Option<WorldClock>) -> TestResult {
    let floor = 6;
    let mut view = PlayView::new(TileCoord::new(OWN, OWN), floor, &[])?;
    view.use_shared_frontend();
    view.set_live_map(&WorldMapViewSnapshot {
        header: MapViewHeader {
            content_generation: [1; 32],
            bundle_digest: [2; 32],
            reset_epoch: 1,
            origin: ActorPosition {
                x: OWN,
                y: OWN,
                floor,
            },
            first_visible_floor: floor,
        },
        tiles: vec![
            grass(OWN + BELOW.x - 1, OWN + BELOW.y - 1, floor + 1),
            grass(OWN + NEAR.x, OWN + NEAR.y, floor),
        ],
    })?;
    view.apply_pushed(&Pushed {
        world_clock: clock,
        ..Default::default()
    })?;
    owner.play.as_mut().ok_or("play")?.view = view;
    Ok(())
}

/// The world light at midnight.
const fn night() -> Option<WorldClock> {
    Some(WorldClock {
        tibian_minute: 0,
        light_level: 40,
        light_color: 215,
    })
}

/// The light on the tile as it is drawn with sides of this length: 0 is black, 1 is full light.
fn drawn(app: &mut App, tile: IVec2, side: f32) -> Option<f32> {
    let at = Vec2::new(tile.x as f32, -tile.y as f32) * side;
    let world = app.world();
    let cache = world.get_resource::<SceneCache>()?;
    cache
        .smooth
        .quads(world.get_resource::<Assets<Mesh>>()?, picture::LAYER)
        .into_iter()
        .find(|quad| {
            (quad.size - side).abs().max_element() < 0.5
                && (quad.centre.truncate() - at).abs().max_element() <= 1.
        })
        .map(|quad| Color::from(quad.colour).to_srgba().red)
}

/// The length of the sides that the map gives its tiles now.
fn side(app: &App) -> Option<f32> {
    let owner = app.world().non_send::<HostOwner>();
    let view = &owner.play.as_ref()?.view;
    Some(view.scene().view().tile_px() as f32)
}

/// Waits until the tile is drawn and returns its light.
fn light(client: &mut Client, tile: IVec2) -> TestResult<f32> {
    let mut seen = None;
    client.wait("the drawn tile", |app| {
        seen = side(app).and_then(|side| drawn(app, tile, side));
        seen.is_some()
    })?;
    seen.ok_or_else(|| "the drawn tile vanished".into())
}

/// Waits until the tile is drawn in this light.
fn wait_for_light(client: &mut Client, tile: IVec2, wanted: f32) -> TestResult {
    let mut seen = None;
    let result = client.wait(&format!("{tile} in a light of {wanted}"), |app| {
        seen = side(app).and_then(|side| drawn(app, tile, side));
        seen.is_some_and(|light| (light - wanted).abs() < 0.01)
    });
    result.map_err(|error| format!("{error}: it has {seen:?}").into())
}

#[test]
fn the_zoom_option_changes_the_size_of_the_drawn_tiles() -> TestResult {
    const ZOOM: &str = "graphics.world_zoom";
    scenario(|| {
        // OTClient's `uimap.cpp` fits the map to its panel; a scale below 100 ends the fit.
        // Only the taller window has room for tiles above 100 percent.
        let mut client = Client::new(SIZES[1], |owner, _| on_a_roof(owner, None))?;
        light(&mut client, NEAR)?;
        let fitted = side(&client.app).ok_or("play")?;
        let normal = crate::scene::SCENE_TILE_PX as f32;
        let room = client
            .app
            .world()
            .resource::<WorldViewport>()
            .size
            .as_vec2();
        let most = (room / SCENE).min_element().floor();
        assert!(normal < most, "{normal} pixels fill {room} already");
        assert!(
            (fitted - most).abs() < 0.5,
            "{fitted} pixels, not {most} in {room}"
        );

        client.open_options(&["options.advanced", GRAPHICS])?;
        assert_eq!(client.option_number(ZOOM)?, 100);
        client.option_slide(ZOOM, 1.)?;
        for larger in [false, true] {
            if larger {
                client.option_slide(ZOOM, -0.5)?;
            }
            let percent = f32::from(client.option_number(ZOOM)?);
            assert_eq!(percent > 100., larger, "{percent} percent");
            client.option_click("options.apply")?;
            let crate::scene::SceneSize { columns, rows } =
                crate::scene::SceneSize::at(percent as u16);
            let most = (room / UVec2::new(columns, rows).as_vec2())
                .min_element()
                .floor();
            let expected = (normal * percent / 100.).floor().min(most);
            client.wait(&format!("tiles of {expected} pixels"), |app| {
                drawn(app, NEAR, expected).is_some()
            })?;
            assert!(drawn(&mut client.app, NEAR, fitted).is_none());
        }
        Ok(())
    })
}

/// OTClient's `mapview.cpp` draws no light at all while "Enable Lights" is off.
#[test]
fn a_night_scene_is_bright_without_the_lights_option() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |owner, _| on_a_roof(owner, night()))?;
            let before = light(&mut client, NEAR)?;
            assert!(before < 0.5, "{size:?}: a night of {before}");
            client.open_options(&["options.advanced", GRAPHICS, "options.page.Effects"])?;
            client.option_click("effects.lights")?;
            client.option_click("options.apply")?;
            for tile in [NEAR, BELOW] {
                wait_for_light(&mut client, tile, 1.)?;
            }
        }
        Ok(())
    })
}

#[test]
fn the_ambient_slider_lights_up_a_night_scene() -> TestResult {
    const AMBIENT: &str = "graphics.ambient";
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |owner, _| on_a_roof(owner, night()))?;
            let dark = light(&mut client, NEAR)?;
            assert!(dark < 0.5, "{size:?}: a night of {dark}");
            client.open_options(&["options.advanced", GRAPHICS, "options.page.Effects"])?;
            let mut previous = dark;
            for full in [false, true] {
                client.option_slide(AMBIENT, if full { -1. } else { -0.6 })?;
                let percent = f32::from(client.option_number(AMBIENT)?);
                assert_eq!(percent == 100., full, "{percent} percent");
                client.option_click("options.apply")?;
                wait_for_light(&mut client, NEAR, percent / 100.)?;
                let now = light(&mut client, NEAR)?;
                assert!(now > previous, "{size:?}: {previous} became {now}");
                previous = now;
            }
        }
        Ok(())
    })
}

/// OTClient's `mapview.cpp` lays a black shadow over the floors below the player's one; the
/// option is its strength.
#[test]
fn the_floor_dimming_slider_darkens_only_the_floor_below() -> TestResult {
    const DIMMING: &str = "graphics.separator";
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |owner, _| on_a_roof(owner, None))?;
            // The shadow of a new player leaves 30 percent of the light.
            wait_for_light(&mut client, BELOW, 0.3)?;
            let near = light(&mut client, NEAR)?;
            assert!(near > 0.99, "{size:?}: the own floor starts at {near}");
            client.open_options(&["options.advanced", GRAPHICS, "options.page.Effects"])?;
            client.option_slide(DIMMING, 0.25)?;
            let shadow = f32::from(client.option_number(DIMMING)?) / 100.;
            assert!(shadow < 0.6, "{size:?}: the slider stays at {shadow}");
            client.option_click("options.apply")?;
            wait_for_light(&mut client, BELOW, 1. - shadow)?;
            let own = light(&mut client, NEAR)?;
            assert!(own > 0.99, "{size:?}: the own floor went to {own}");
        }
        Ok(())
    })
}
