use super::super::fixture::Harness;
use super::TestResult;
use super::support::{self, Case, reward_bag_case};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};

#[test]
fn client_e2e_i13_covet_bag_draw_is_visible_and_overweight_use_refuses() -> TestResult {
    support::scenario(Case::I13)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    reward_bag_case(h, owner, admitted, "oteryn:item.tibia.i43895").await
}
