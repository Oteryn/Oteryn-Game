use super::super::fixture::Harness;
use super::TestResult;
use super::support::{self, Case};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};

#[test]
fn client_e2e_e06_market_history_expires_offer_and_refuses_cancel() -> TestResult {
    support::scenario(Case::E06)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    support::sell_offer(h, owner, admitted, true).await
}
