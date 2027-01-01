//! The places on the option pages, measured in the original's window.
use crate::bevy_shell::click_harness::{
    Client, SIZES, TestResult, one_to_one, options_page::named, scenario,
};
use bevy::prelude::*;

/// Opens the pages one after the other in a new client.
fn opened(path: &[&str]) -> TestResult<Client> {
    let mut client = Client::new(SIZES[1], |owner, _| {
        one_to_one(owner, SIZES[1]);
        Ok(())
    })?;
    client.open_options(path)?;
    Ok(client)
}

/// Where each of these controls shows.
fn places<const N: usize>(client: &mut Client, names: [&str; N]) -> TestResult<Vec<Rect>> {
    names
        .into_iter()
        .map(|name| Ok(client.shown(name, |app| named(app, name))?.1))
        .collect()
}

/// How far the top of each one is below the top of the one before it.
fn steps(places: &[Rect]) -> Vec<f32> {
    places
        .windows(2)
        .map(|pair| pair[1].min.y - pair[0].min.y)
        .collect()
}

#[test]
fn single_rows_stand_in_frames_of_their_own_and_a_group_shares_one() -> TestResult {
    scenario(|| {
        let mut client = opened(&["options.advanced", "options.page.Graphics"])?;
        let found = places(
            &mut client,
            [
                "graphics.fullscreen",
                "graphics.integer_scaling",
                "graphics.vsync",
                "graphics.limit_enabled",
            ],
        )?;
        let heights: Vec<f32> = found.iter().map(Rect::height).collect();
        assert_eq!(heights, [22., 22., 20., 20.]);
        // Five pixels between two frames; the first row of a group is three under its frame.
        assert_eq!(steps(&found), [27., 30., 20.]);
        let lists = places(&mut client, ["graphics.engine", "graphics.antialiasing"])?;
        assert_eq!(steps(&lists), [25.]);
        for list in lists {
            assert_eq!(list.size(), Vec2::new(200., 20.));
        }
        Ok(())
    })
}

#[test]
fn the_pages_keep_the_order_of_the_original() -> TestResult {
    const PAGES: [(&[&str], &[&str]); 4] = [
        (
            &["options.page.Controls"],
            &[
                "controls.scheme",
                "controls.default_delay",
                "controls.keyboard_delay",
                "controls.rotation",
                "controls.turn_towards_move",
                "controls.move_whole_stack",
            ],
        ),
        (
            &["options.page.Interface"],
            &[
                "interface.highlight_mouse_target",
                "interface.system_cursor",
                "interface.animated_cursor",
                "interface.large_cursor",
                "action_bars.cooldown_bar",
                "interface.confirm_copy_link",
                "game_window.loot_style",
                "interface.expiry_inventory",
                "interface.expiry_containers",
                "interface.expiry_unused",
                "interface.scale",
            ],
        ),
        (
            &["options.page.Graphics", "options.page.Effects"],
            &[
                "effects.lights",
                "graphics.ambient",
                "graphics.separator",
                "effects.clouds",
                "effects.weather",
                "effects.own_opacity",
                "effects.other_opacity",
                "effects.creature_opacity",
                "hud.boss_opacity",
            ],
        ),
        (
            &["options.page.Misc"],
            &[
                "misc.confirm_store_purchase",
                "gameplay.confirm_stow",
                "gameplay.warn_recursive_sort",
                "gameplay.confirm_managed_move",
                "misc.stay_logged_in",
                "misc.connection",
                "misc.quick_login",
            ],
        ),
    ];
    scenario(|| {
        let mut client = opened(&["options.advanced"])?;
        for (path, rows) in PAGES {
            for page in path {
                client.option_click(page)?;
            }
            let mut above = 0.;
            for id in rows {
                let (_, place) = client.shown(id, |app| named(app, id))?;
                assert!(place.min.y > above, "{id} at {place:?}, after {above}");
                above = place.min.y;
            }
        }
        Ok(())
    })
}

#[test]
fn the_basic_page_lines_its_controls_up() -> TestResult {
    scenario(|| {
        let mut client = opened(&[])?;
        let lists = places(
            &mut client,
            [
                "controls.scheme",
                "game_window.loot_style",
                "graphics.antialiasing",
            ],
        )?;
        for list in &lists {
            assert_eq!(list.size(), Vec2::new(150., 20.));
            assert_eq!(list.min.x, lists[0].min.x);
        }
        let bars = places(
            &mut client,
            [
                "action_bars.bottom_all",
                "action_bars.bottom_1",
                "action_bars.bottom_2",
                "action_bars.bottom_3",
            ],
        )?;
        let across: Vec<f32> = bars
            .windows(2)
            .map(|pair| pair[1].min.x - pair[0].min.x)
            .collect();
        assert_eq!(across, [41., 55., 55.]);
        let sides = places(
            &mut client,
            [
                "action_bars.bottom_all",
                "action_bars.left_all",
                "action_bars.right_all",
            ],
        )?;
        assert_eq!(steps(&sides), [20., 20.]);
        Ok(())
    })
}

#[test]
fn the_navigation_and_the_footer_have_the_places_of_the_original() -> TestResult {
    scenario(|| {
        let mut client = opened(&["options.advanced", "options.page.Interface"])?;
        let pages = places(
            &mut client,
            [
                "options.page.Controls",
                "options.page.Interface",
                "options.page.Hud",
                "options.page.Shortcuts",
                "options.page.Graphics",
            ],
        )?;
        for page in &pages {
            assert_eq!(page.size(), Vec2::new(113., 20.));
        }
        // A closed group is 22 pixels high and ten from the next one.
        assert_eq!(steps(&pages), [32., 20., 80., 32.]);
        let footer = places(
            &mut client,
            ["options.ok", "options.apply", "options.cancel"],
        )?;
        for button in &footer {
            assert_eq!(button.size(), Vec2::new(43., 20.));
        }
        assert_eq!(footer[1].min.x - footer[0].min.x, 48.);
        assert_eq!(footer[2].min.x - footer[1].min.x, 48.);
        Ok(())
    })
}

#[test]
fn a_slider_has_a_step_at_each_end_that_moves_it_by_one() -> TestResult {
    scenario(|| {
        let mut client = opened(&["options.advanced", "options.page.Sound"])?;
        let found = places(
            &mut client,
            ["sound.master.less", "sound.master", "sound.master.more"],
        )?;
        let widths: Vec<f32> = found.iter().map(Rect::width).collect();
        assert_eq!(widths, [12., 151., 12.]);
        assert_eq!(client.option_number("sound.master")?, 25);
        for (step, volume) in [
            ("sound.master.more", 26),
            ("sound.master.less", 25),
            ("sound.master.less", 24),
            ("sound.master.more", 25),
        ] {
            client.option_click(step)?;
            for _ in 0..3 {
                client.app.update();
            }
            assert_eq!(client.option_number("sound.master")?, volume, "{step}");
        }
        Ok(())
    })
}

#[test]
fn the_captions_of_lists_and_sliders_stay_in_one_line() -> TestResult {
    scenario(|| {
        for path in [
            &["options.advanced", "options.page.Graphics"][..],
            &[
                "options.advanced",
                "options.page.Graphics",
                "options.page.Effects",
            ],
            &["options.advanced", "options.page.Sound"],
            &["options.advanced", "options.page.Controls"],
        ] {
            let page = path.last().ok_or("a page")?;
            let mut client = opened(path)?;
            let world = client.app.world_mut();
            let captions: Vec<(String, f32)> = world
                .query::<(&Text, &bevy::text::TextLayoutInfo, &InheritedVisibility)>()
                .iter(world)
                .filter(|(text, layout, shown)| {
                    shown.get() && text.0.ends_with(':') && layout.size.y > 0.
                })
                .map(|(text, layout, _)| (text.0.clone(), layout.size.y))
                .collect();
            assert!(!captions.is_empty(), "{page}");
            for (caption, height) in captions {
                assert!(height <= 16., "{page}: {caption} is {height} high");
            }
        }
        Ok(())
    })
}

/// The player pulls the lower right corner, as in every other window.
#[test]
fn the_corner_of_the_options_window_stretches_it_and_its_page() -> TestResult {
    scenario(|| {
        let mut client = opened(&[])?;
        let before = places(&mut client, ["options.panel", "options.page_frame"])?;
        let grip = |app: &mut App| {
            let panel = named(app, "options.panel")?;
            let world = app.world();
            world.get::<Children>(panel)?.iter().find(|child| {
                let name = world.get::<Name>(*child);
                name.is_some_and(|name| name.as_str() == "window.resize.se")
            })
        };
        let to = before[0].max - Vec2::new(66., 56.);
        client.hold_drag_to(("the corner", grip), to)?;
        client.drop_held()?;
        for _ in 0..3 {
            client.app.update();
        }
        let after = places(&mut client, ["options.panel", "options.page_frame"])?;
        for (old, new) in before.iter().zip(&after) {
            assert!(
                (new.min - old.min).abs().max_element() <= 1.,
                "{old:?} {new:?}"
            );
            let change = old.size() - new.size() - Vec2::new(60., 50.);
            assert!(change.abs().max_element() <= 1., "{old:?} {new:?}");
        }
        Ok(())
    })
}
