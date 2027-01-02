//! The sizes of Tibia's own market window.
use super::batch16_clicks::{answers, asks, open, reply};
use super::window_sizes::{SCREENS, measures, place, texts_fit};
use super::{list_row, shows_text};
use crate::bevy_shell::click_harness::{TestResult, options_page::named, scenario};
use oteryn_session::market_details::{Query, Reply, Statistics};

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
                (
                    // The original keeps a line for the way to the store below the categories.
                    "the free line",
                    place(app, "market.filter.my_level")?.min.y - categories.max.y,
                    30.,
                ),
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

#[test]
fn the_details_stand_in_two_fields_and_lead_back_to_the_market() -> TestResult {
    const BATTLE_AXE: u32 = 3269;
    scenario(|| {
        for screen in SCREENS {
            let mut live = open(screen)?;
            live.client
                .click_scrolled("Battle Axe", |app| list_row(app, "market.items", 0))?;
            answers(
                &mut live,
                "the book",
                &Query::Book {
                    definition: BATTLE_AXE,
                    page: 0,
                },
                &Reply::Book {
                    definition: BATTLE_AXE,
                    page: 0,
                    rows: Vec::new(),
                    statistics: Statistics {
                        definition: BATTLE_AXE,
                        as_of_us: 2_592_000_000_000,
                        ..Statistics::default()
                    },
                    has_next: false,
                },
            )?;
            live.client.wait("the open Details button", |app| {
                named(app, "market.tab.details").is_some_and(|button| {
                    !app.world()
                        .entity(button)
                        .contains::<bevy::ui::InteractionDisabled>()
                })
            })?;
            live.client
                .click("Details", |app| named(app, "market.tab.details"))?;
            live.client.wait("the details", |app| {
                named(app, "market.details.statistics").is_some()
            })?;
            let app = &mut live.client.app;
            measures(app, "market.details.item", [798., 160.])?;
            measures(app, "market.details.statistics", [798., 160.])?;
            let window = place(app, "market.window")?;
            let item = place(app, "market.details.item")?;
            let prices = place(app, "market.details.statistics")?;
            assert!((item.min.y - window.min.y - 54.).abs() <= 1., "{item:?}");
            assert!((prices.min.y - item.max.y - 34.).abs() <= 1., "{prices:?}");
            texts_fit(app, "market.window")?;
            assert!(named(app, "market.close").is_none());
            live.client
                .click("Market", |app| named(app, "market.tab.back"))?;
            live.client.wait("the offers", |app| {
                named(app, "market.offers.sell").is_some() && named(app, "market.close").is_some()
            })?;
        }
        Ok(())
    })
}

#[test]
fn the_own_offers_have_their_title_and_two_wide_tables() -> TestResult {
    scenario(|| {
        for screen in SCREENS {
            let mut live = open(screen)?;
            live.client
                .click("My Offers", |app| named(app, "market.tab.own"))?;
            let none = [0; 16];
            let id = asks(&mut live, 3, 0, none)?;
            live.server.accept(id, &reply((3, 1), none, Vec::new())?)?;
            live.shows("Sell Offers (0):")?;
            let app = &mut live.client.app;
            // The title and the caption of the column.
            assert!(shows_text(app, "My Offers"));
            assert!(shows_text(app, "Item"));
            assert!(named(app, "market.close").is_none());
            let window = place(app, "market.window")?;
            let sells = place(app, "market.offers.sell")?;
            let buys = place(app, "market.offers.buy")?;
            assert!((sells.width() - 968.).abs() <= 1., "{sells:?}");
            assert!((sells.height() - buys.height()).abs() <= 1.);
            // The heads of the columns are the first 16 pixels of a table.
            assert!((sells.min.y - window.min.y - 75.).abs() <= 1., "{sells:?}");
            texts_fit(app, "market.window")?;
        }
        Ok(())
    })
}
