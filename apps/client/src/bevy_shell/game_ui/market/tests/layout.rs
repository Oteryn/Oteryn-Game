//! The sizes of Tibia's own market window.
use super::batch16_clicks::open;
use super::window_sizes::{SCREENS, measures, place, texts_fit};
use crate::bevy_shell::click_harness::{TestResult, scenario};

#[test]
fn the_market_has_the_size_and_the_columns_of_the_original() -> TestResult {
    scenario(|| {
        for screen in SCREENS {
            let mut live = open(screen)?;
            let app = &mut live.client.app;
            measures(app, "market.window", [1000., 645.])?;
            // 160 for the catalogue, 10 between it and the offers, 968 in all.
            measures(app, "market.categories", [160., 137.])?;
            measures(app, "market.footer", [968., 20.])?;
            let window = place(app, "market.window")?;
            let categories = place(app, "market.categories")?;
            let offers = place(app, "market.offers.sell")?;
            let buys = place(app, "market.offers.buy")?;
            let create = place(app, "market.create")?;
            let footer = place(app, "market.footer")?;
            for (what, found, wanted) in [
                ("the left edge", categories.min.x - window.min.x, 16.),
                ("the top edge", categories.min.y - window.min.y, 29.),
                ("the gap", offers.min.x - categories.max.x, 10.),
                ("the right edge", window.max.x - offers.max.x, 16.),
                ("the bottom edge", window.max.y - footer.max.y, 16.),
                ("the form's width", create.width(), 798.),
                ("equal tables", offers.height() - buys.height(), 0.),
            ] {
                assert!((found - wanted).abs() <= 1., "{what}: {found}");
            }
            texts_fit(app, "market.window")?;
        }
        Ok(())
    })
}
