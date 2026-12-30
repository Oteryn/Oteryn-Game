//! The Store stands where Tibia's own window has its parts.
use super::{
    super::Kind,
    batch16_clicks,
    otclient_window::{action, opened},
};
use crate::bevy_shell::{
    click_harness::{Client, TestResult, options_page::named, scenario},
    game_ui::live_client_tests::{
        Live,
        layout::{SCREENS, cut, holds, place},
    },
};
use bevy::prelude::*;

/// The window and the places of its named parts, from its own corner.
fn parts(client: &mut Client, screen: [u32; 2], wanted: &[(&str, [f32; 4])]) -> TestResult<Rect> {
    let (window, outer) = client.shown("the window", |app| named(app, "store.window"))?;
    assert_eq!(outer.size(), Vec2::new(780., 537.));
    let screen = Vec2::new(screen[0] as f32, screen[1] as f32);
    assert!(holds(Rect::from_corners(Vec2::ZERO, screen), outer));
    for (name, [left, top, width, height]) in wanted {
        let part = client.shown(name, |app| named(app, name))?.1;
        // An odd window stands on half pixels, which the layout rounds.
        let off = (part.min - outer.min - Vec2::new(*left, *top)).abs();
        assert!(off.max_element() <= 1., "{name}: {off}");
        let off = (part.size() - Vec2::new(*width, *height)).abs();
        assert!(off.max_element() <= 1., "{name}: {off}");
    }
    assert_eq!(cut(&mut client.app, window)?, Vec::<String>::new());
    Ok(outer)
}

/// The place of the control with this action, from the corner of the window.
fn control(client: &mut Client, outer: Rect, kind: Kind) -> TestResult<Rect> {
    let entity = action(kind)(&mut client.app).ok_or("a control")?;
    let shown = place(client.app.world(), entity).ok_or("its place")?;
    Ok(Rect::from_corners(
        shown.min - outer.min,
        shown.max - outer.min,
    ))
}

fn near(shown: Rect, at: [f32; 2], size: [f32; 2]) -> bool {
    (shown.min - Vec2::from(at)).abs().max_element() <= 1.
        && (shown.size() - Vec2::from(size)).abs().max_element() <= 1.
}

#[test]
fn the_home_has_the_places_of_the_original() -> TestResult {
    scenario(|| {
        for size in SCREENS {
            let mut live = Live::opened_by(size, "store", &batch16_clicks::CAPABILITIES, &[])?;
            batch16_clicks::home_in(&mut live, "Recently Added", "750 coins")?;
            let client = &mut live.client;
            let outer = parts(
                client,
                size,
                &[
                    ("store.categories", [16., 29., 180., 450.]),
                    ("store.page", [201., 29., 563., 450.]),
                    ("store.banner", [208., 36., 549., 200.]),
                    ("store.recent", [208., 241., 549., 231.]),
                    ("store.offers", [215., 263., 535., 202.]),
                    ("store.footer", [16., 501., 748., 20.]),
                ],
            )?;
            let first = control(client, outer, Kind::Category(0))?;
            assert!(near(first, [23., 36.], [166., 22.]), "{first:?}");
            let second = control(client, outer, Kind::Category(1))?;
            assert!(near(second, [23., 68.], [166., 22.]), "{second:?}");
            let offer = control(client, outer, Kind::Open(0))?;
            assert!(near(offer, [221., 266.], [250., 78.]), "{offer:?}");
        }
        Ok(())
    })
}

#[test]
fn the_products_have_the_places_of_the_original() -> TestResult {
    scenario(|| {
        for size in SCREENS {
            let mut live = opened(size)?;
            let client = &mut live.client;
            let outer = parts(
                client,
                size,
                &[
                    ("store.order", [208., 36., 549., 26.]),
                    ("store.products", [208., 67., 260., 405.]),
                ],
            )?;
            let product = control(client, outer, Kind::Product(0))?;
            assert!(near(product, [214., 70.], [236., 78.]), "{product:?}");
            // The picture of 130 pixels stands left of the amounts.
            let buy = control(client, outer, Kind::Buy)?;
            assert!((buy.min.x - 613.).abs() <= 1., "{buy:?}");
            assert!(near(buy, [613., buy.min.y], [144., 20.]), "{buy:?}");
        }
        Ok(())
    })
}
