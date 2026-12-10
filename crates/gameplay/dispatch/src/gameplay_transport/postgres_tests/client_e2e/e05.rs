use super::super::fixture::Harness;
use super::TestResult;
use super::support::{self, Case, sell_offer};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};

#[test]
fn client_e2e_e05_market_cancel_returns_escrow_and_refuses_second_cancel() -> TestResult {
    support::scenario(Case::E05)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    sell_offer(h, owner, admitted, false).await
}
