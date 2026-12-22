use super::super::fixture::{Harness, debug, id};
use super::TestResult;
use super::support::{self, Case, count, runtime, send_command, with_step_peer};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_ui::{
    purchase_history,
    store::{StorePanel, apply_result, catalogue, panel_text, purchase},
};
use runtime::cui3::store::{CAPABILITY_STORE_PURCHASE_HISTORY_V1, CAPABILITY_STORE_V1};

const SWORD: &str = "store:exercise-sword";
const REQUESTS: &str = "SELECT count(*) FROM store_purchase_requests";

#[test]
fn client_e2e_e10_store_purchase_updates_history_and_refuses_stale_quote() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(Case::E10)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    with_step_peer(owner, admitted, async |mut client| {
        let mut panel = StorePanel {
            selected: client.is_selected(CAPABILITY_STORE_V1),
            category: "consumables.exercise-weapons".into(),
            ..Default::default()
        };
        let command = catalogue(&mut panel).ok_or("catalogue command")?;
        apply_result(&mut panel, &send_command(&mut client, &command).await?);
        assert!(panel_text(&panel).contains("Balance: 60 Oteryn Coins"));
        let page = panel.catalogue.as_mut().ok_or("exercise weapon page")?;
        panel.selected_offer = page.offers.iter().position(|offer| offer.offer_key == SWORD).ok_or("exercise sword quote")?;
        let current_price = page.offers[panel.selected_offer].price;
        assert_eq!(current_price, 25);
        page.offers[panel.selected_offer].price = current_price - 1;

        panel.purchase_request_id = id(60);
        panel.purchase_confirmed = true;
        let command = purchase(&mut panel).ok_or("stale purchase command")?;
        apply_result(&mut panel, &send_command(&mut client, &command).await?);
        assert!(panel_text(&panel).contains("The price quote expired or the catalogue changed. Refresh the Store and review the new price."));
        assert_eq!(count(h, REQUESTS).await?, 0);

        panel.catalogue.as_mut().ok_or("exercise weapon page")?.offers[panel.selected_offer].price = current_price;
        panel.purchase_request_id = id(62);
        panel.purchase_confirmed = true;
        let command = purchase(&mut panel).ok_or("current purchase command")?;
        apply_result(&mut panel, &send_command(&mut client, &command).await?);
        assert!(panel_text(&panel).contains("Purchase completed."));
        let mut history = purchase_history::Panel {
            selected: client.is_selected(CAPABILITY_STORE_PURCHASE_HISTORY_V1),
            ..Default::default()
        };
        let command = purchase_history::protocol::request(&mut history, false)
            .ok_or("purchase history command")?;
        purchase_history::protocol::apply_result(
            &mut history,
            &send_command(&mut client, &command).await?,
        );
        let entries = &history.page.as_ref().ok_or("purchase history page")?.entries;
        assert_eq!(entries.len(), 1);
        let row = &entries[0];
        assert_eq!((row.offer_key.as_str(), row.price, row.currency.as_str()), (SWORD, 25, "TIBIA_COIN"));
        assert!(purchase_history::panel_text(&history).contains("store:exercise-sword — 25 TIBIA_COIN"));
        assert_eq!(count(h, REQUESTS).await?, 1);
        assert_eq!(count(h, "SELECT count(*) FROM store_delivery_receipts").await?, 1);
        assert_eq!(count(h, "SELECT count(*) FROM game_store_purchase_history WHERE offer_key='store:exercise-sword' AND price=25").await?, 1);
        // The 25-coin debit shows in a refreshed catalogue and in the Platform wallet.
        panel.catalogue = None;
        let command = catalogue(&mut panel).ok_or("catalogue refresh")?;
        apply_result(&mut panel, &send_command(&mut client, &command).await?);
        assert!(panel_text(&panel).contains("Balance: 35 Oteryn Coins"));
        let wallet = owner
            .store
            .as_ref()
            .ok_or("store")?
            .lock()
            .await
            .balance(&super::super::store_fixtures::uuid(&id(40)))
            .await
            .map_err(debug)?;
        let coins: Vec<_> = wallet
            .balances
            .iter()
            .map(|balance| (balance.currency.as_str(), balance.available.as_str()))
            .collect();
        assert_eq!(coins, [("COINS", "35")]);
        Ok(())
    }).await
}
