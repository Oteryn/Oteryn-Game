// Wire tests: these cases send raw frames, not Session or a panel. The client path of this
// feature is covered by e10 (StorePanel over Session).
use super::super::fixture::{Harness, debug};
use super::TestResult;
use super::support::{self, Case, exchange};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_protocol_oteryn::store as wire;

#[test]
fn wire_store() -> TestResult {
    support::scenario(Case::Store)
}

pub(super) async fn exercise(
    _: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    // PlayLink::store_request -> store::command(183, payload). The existing Store port
    // double supplies Platform; capability selection uses the production offer.
    let payload = wire::encode_catalogue_request(&wire::StoreCatalogueRequest {
        category: "consumables.exercise-weapons".into(),
        page_cursor: String::new(),
    })
    .map_err(debug)?;
    let page = wire::decode_catalogue_page(
        &exchange(
            owner,
            admitted,
            1,
            wire::COMMAND_TYPE_STORE_CATALOGUE_PAGE,
            &payload,
        )
        .await?,
    )
    .map_err(debug)?;
    assert!(!page.offers.is_empty());
    assert_eq!(
        page.catalog_revision,
        crate::gameplay_transport::store::active_catalogue_revision()
    );
    // store_fixtures::platform reports a Platform balance of 60 coins; the catalogue page
    // projects that one balance into both fields (store.rs, catalogue page).
    assert_eq!((page.total_coins, page.transferable_coins), (60, 60));
    Ok(())
}
