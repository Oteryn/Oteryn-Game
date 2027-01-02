//! The places and colours of the arcs, measured in the original at its default size and at 100
//! percent opacity.
use super::*;
use crate::bevy_shell::owner::{ActivePlay, Phase};
use crate::play::{PlayView, play_channel};
use oteryn_session::ActorVitals;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn shown(
    vitals: ActorVitals,
    change: impl FnOnce(&mut crate::play::ReferencePreferences),
) -> Result<App, Box<dyn std::error::Error>> {
    let mut app = App::new();
    app.init_resource::<Assets<Image>>();
    let mut host = HostOwner::new(None)?;
    let (link, _commands, outbox) = play_channel();
    outbox.bevy_hud_fixture(&[], Some(vitals));
    change(&mut host.settings.preferences);
    host.phase = Phase::Playing;
    host.play = Some(ActivePlay {
        view: PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    app.insert_non_send(host);
    install(&mut app);
    app.update();
    Ok(app)
}

fn full() -> ActorVitals {
    ActorVitals {
        health: 100,
        max_health: 100,
        mana: 100,
        max_mana: 100,
        ..default()
    }
}

/// The pixel at this distance from the player, to the right and down.
fn pixel(app: &App, at: [i32; 2]) -> Result<[u8; 4], Box<dyn std::error::Error>> {
    let world = app.world();
    let image = world
        .resource::<Assets<Image>>()
        .get(&world.resource::<ArcLayer>().image)
        .ok_or("no arc image")?;
    let [x, y] = [
        image.width() as i32 / 2 + at[0],
        image.height() as i32 / 2 + at[1],
    ];
    let start = (4 * (y * image.width() as i32 + x)) as usize;
    let data = image.data.as_ref().ok_or("no pixels")?;
    let found = data.get(start..start + 4).ok_or("outside the image")?;
    Ok([found[0], found[1], found[2], found[3]])
}

#[test]
fn both_arcs_are_quarters_of_one_circle_twenty_pixels_wide() -> TestResult {
    let app = shown(full(), |_| ())?;
    // Three quarters of the full alpha, the middle line 166 pixels from the player.
    assert_eq!(pixel(&app, [166, 0])?, [63, 146, 234, 191]);
    assert_eq!(pixel(&app, [-167, 0])?, [0, 188, 0, 191]);
    // Past the edge there is at most the faint rest of a smoothed line.
    for (inner, outer) in [(155, 176), (-156, -177)] {
        assert!(pixel(&app, [inner, 0])?[3] < 8, "inside at {inner}");
        assert!(pixel(&app, [outer, 0])?[3] < 8, "outside at {outer}");
    }
    // The edge is one dark pixel.
    assert_eq!(pixel(&app, [156, 0])?[2], 25);
    assert_eq!(pixel(&app, [174, 0])?[2], 255);
    assert_eq!(pixel(&app, [175, 0])?[2], 25);
    // The ends are cut across at 45 degrees: just before the cut there is the arc, past it none.
    let on = |degrees: f32, side: f32| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        [
            (side * 166. * cos).floor() as i32,
            (166. * sin).floor() as i32,
        ]
    };
    for side in [-1., 1.] {
        for down in [-1., 1.] {
            assert_eq!(pixel(&app, on(down * 43., side))?[3], 191);
            assert_eq!(pixel(&app, on(down * 47., side))?[3], 0);
        }
    }
    Ok(())
}

#[test]
fn the_monks_points_and_the_mark_of_serenity_stand_at_the_chosen_arc() -> TestResult {
    for left in [true, false] {
        let vitals = ActorVitals {
            harmony: 3,
            serene: true,
            ..full()
        };
        let app = shown(vitals, |preferences| preferences.harmony_left = left)?;
        let side = if left { -1 } else { 1 };
        // The arc keeps its outer half; the points fill the inner one from the bottom.
        let arc = if left { [0, 188, 0] } else { [63, 146, 234] };
        assert_eq!(pixel(&app, [side * 171, 0])?[..3], arc);
        let at = |degrees: f32| {
            let (sin, cos) = degrees.to_radians().sin_cos();
            [
                (side as f32 * 161. * cos).floor() as i32,
                (161. * sin).floor() as i32,
            ]
        };
        // Five points of 18 degrees, the first from 45 to 27 degrees below the player.
        for (point, degrees) in [36., 18., 0., -18., -36.].into_iter().enumerate() {
            let found = pixel(&app, at(degrees))?;
            if point < 3 {
                assert_eq!(found, [0xff, 0x98, 0x54, 191], "point {point}");
            } else {
                assert_eq!(found[..3], [40, 40, 40], "point {point}");
                // Three eighths of 255 fall between 95 and 96.
                assert!(matches!(found[3], 95 | 96), "point {point}: {found:?}");
            }
        }
        assert_eq!(pixel(&app, [side * 139, 0])?, [0xd4, 0x37, 0xff, 191]);
        assert_eq!(pixel(&app, [side * 126, 0])?[3], 0);
        // The other arc is whole.
        let other = if left { [63, 146, 234] } else { [0, 188, 0] };
        assert_eq!(pixel(&app, [-side * 161, 0])?[..3], other);
    }
    Ok(())
}
