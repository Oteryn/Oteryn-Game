//! The Oteryn coins in the bottom row of the Market.
use super::batch16_clicks::{answers, ware};
use super::{hovers, shows_text};
use crate::bevy_shell::{
    click_harness::{
        SIZES, TestResult, options_page::named, player_keys::button_captioned, scenario,
    },
    game_ui::live_client_tests::Live,
};
use bevy::ui::InteractionDisabled;
use oteryn_client_runtime::{CommandStatus, cui3::store::browse};
use oteryn_session::{
    market::CAPABILITY_MARKET_V1,
    market_details::{Filter, Query, Reply},
};

const STORE: u32 = 154;

#[test]
fn the_market_reads_and_shows_the_transferable_coins() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live =
                Live::opened_by(size, "shell.market", &[CAPABILITY_MARKET_V1, STORE], &[])?;
            answers(
                &mut live,
                "the catalogue",
                &Query::Catalogue {
                    filter: Filter::default(),
                    page: 0,
                },
                &Reply::Catalogue {
                    items: vec![ware(3269, "Battle Axe", "Axes", 0)],
                    categories: vec!["Axes".into()],
                    page: 0,
                    has_next: false,
                },
            )?;
            let (id, _) = live.request(browse::COMMAND_TYPE)?;
            let page = browse::Page {
                categories: Vec::new(),
                products: Vec::new(),
                next: String::new(),
                total: 1_250,
                transferable: 1_025,
                transferable_known: true,
            };
            let page = page.encode().map_err(|error| format!("{error:?}"))?;
            live.reply(id, CommandStatus::Accepted, &page)?;
            live.client
                .wait("the coins", |app| shows_text(app, "1,025"))?;
            let app = &mut live.client.app;
            assert!(hovers(
                app,
                "Coin balance: 1,250\nTransferable coins: 1,025"
            ));
            assert!(named(app, "market.coins").is_some());
            // This session has no shop for coins.
            let shop = button_captioned(app, "Get Coins").ok_or("Get Coins")?;
            assert!(app.world().get::<InteractionDisabled>(shop).is_some());
        }
        Ok(())
    })
}
