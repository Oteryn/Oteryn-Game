//! The four tabs of the Forge stand where Tibia's own window has their parts.
use super::{
    batch7_fusion::{cell, control, opened},
    *,
};
use crate::bevy_shell::{
    click_harness::{
        Client, TestResult, options_page::named, player_keys::button_captioned, scenario,
    },
    game_ui::live_client_tests::layout::{SCREENS, cut, holds, place},
};

/// The outer place of the window and the parts of the open tab, from the window's corner.
fn parts(client: &mut Client, wanted: &[(&str, [f32; 4])]) -> TestResult<Rect> {
    let (window, outer) = client.shown("the window", |app| named(app, "forge.window"))?;
    assert_eq!(outer.size(), Vec2::new(500., 436.));
    for (name, [left, top, width, height]) in wanted {
        let part = client.shown(name, |app| named(app, name))?.1;
        assert_eq!(
            (part.min - outer.min, part.size()),
            (Vec2::new(*left, *top), Vec2::new(*width, *height)),
            "{name}"
        );
    }
    assert_eq!(cut(&mut client.app, window)?, Vec::<String>::new());
    Ok(outer)
}

/// The place of an entity from the window's corner.
fn at(
    client: &mut Client,
    outer: Rect,
    find: impl Fn(&mut App) -> Option<Entity>,
) -> TestResult<Rect> {
    let entity = find(&mut client.app).ok_or("a part")?;
    let shown = place(client.app.world(), entity).ok_or("its place")?;
    Ok(Rect::from_corners(
        shown.min - outer.min,
        shown.max - outer.min,
    ))
}

/// Whether a visible text of the window reads so.
fn says(client: &mut Client, wanted: &str) -> bool {
    crate::bevy_shell::game_ui::live_client_tests::batch17_script::visible_texts(&mut client.app)
        .iter()
        .any(|text| text == wanted)
}

fn open_tab(client: &mut Client, tab: Tab) -> TestResult {
    client.click(tab.label(), |app| button_captioned(app, tab.label()))?;
    client.wait("the tab", |app| {
        let state = app.world().resource::<State>();
        state.tab == tab
    })
}

#[test]
fn the_tabs_have_the_places_of_the_original() -> TestResult {
    scenario(|| {
        for size in SCREENS {
            let mut live = opened(size)?;
            let client = &mut live.client;
            let common = [
                ("forge.page", [16., 70., 468., 313.]),
                ("forge.footer", [16., 400., 468., 20.]),
            ];
            let outer = parts(client, &common)?;
            let screen = Vec2::new(size[0] as f32, size[1] as f32);
            assert!(holds(Rect::from_corners(Vec2::ZERO, screen), outer));
            let boxes = [
                ("forge.upper", [18., 89., 464., 90.]),
                ("forge.lower", [18., 205., 464., 96.]),
                ("forge.description", [16., 308., 468., 75.]),
            ];
            parts(client, &boxes)?;
            // Without a choice the page says what it is for and its button is faint.
            for name in ["0/1", "50%"] {
                assert!(says(client, name), "{name}");
            }
            assert!(says(
                client,
                "Select an item to fuse. You need a second item of the same kind and tier, which will be consumed."
            ));
            client.shown("the faint button", |app| named(app, "forge.faint"))?;
            let first = at(client, outer, cell(pair::Role::Fuse, 0))?;
            assert_eq!(first.min, Vec2::new(24., 93.));
            let submit = at(client, outer, control(Kind::Submit))?;
            assert_eq!(submit.min, Vec2::new(349., 208.));
            assert_eq!(submit.size(), Vec2::new(128., 66.));
            let boost = at(client, outer, control(Kind::Boost))?;
            assert_eq!((boost.min.x, boost.width()), (165., 108.));

            open_tab(client, Tab::Transfer)?;
            parts(client, &boxes)?;
            let submit = at(client, outer, control(Kind::Submit))?;
            assert_eq!(submit.min, Vec2::new(349., 208.));

            open_tab(client, Tab::Conversion)?;
            parts(client, &[("forge.description", [16., 330., 468., 53.])])?;
            for (operation, width) in [
                (Operation::DustToSlivers, 83.),
                (Operation::SliversToCores, 83.),
                (Operation::DustLimit, 128.),
            ] {
                let button = at(client, outer, control(Kind::Convert(operation)))?;
                assert!((button.width() - width).abs() <= 1., "{button:?}");
                assert!((button.height() - 66.).abs() <= 1., "{button:?}");
            }

            // Each number of a result has its resource behind it.
            for text in [
                "Generate 3",
                "Generate 1",
                "Raise limit from",
                "100",
                "to 120",
            ] {
                assert!(says(client, text), "{text}");
            }

            open_tab(client, Tab::History)?;
            parts(client, &[("forge.history", [16., 70., 468., 288.])])?;
            client.shown("the line between captions", |app| {
                named(app, "forge.column")
            })?;
            assert!(!says(client, "1/1"), "one page needs no number");
            parts(client, &common)?;
        }
        Ok(())
    })
}
