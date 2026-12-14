//! B1T: House furniture destruction through the production USE ingress.
use super::TestResult;
use super::b1t_house_destroy_fixtures::{Case, run_case};

#[test]
fn b1t_resident_destroys_house_furniture_i2295_lost_ack_postgres() -> TestResult { run_case(Case::ResidentLostAck(2295)) }
#[test]
fn b1t_resident_destroys_house_furniture_i2296_lost_ack_postgres() -> TestResult { run_case(Case::ResidentLostAck(2296)) }
#[test]
fn b1t_resident_destroys_house_furniture_i4995_lost_ack_postgres() -> TestResult { run_case(Case::ResidentLostAck(4995)) }
#[test]
fn b1t_owner_destroy_retries_busy_acl_checkout_postgres() -> TestResult {
    run_case(Case::OwnerBusy)
}
#[test]
fn b1t_resident_destroy_postgres() -> TestResult { run_case(Case::Resident) }
#[test]
fn b1t_non_resident_destroy_rejected_postgres() -> TestResult { run_case(Case::NonResident) }
#[test]
fn b1t_guest_without_right_destroy_rejected_postgres() -> TestResult { run_case(Case::Guest) }
#[test]
fn b1t_wrong_scope_destroy_rejected_postgres() -> TestResult { run_case(Case::WrongScope) }
#[test]
fn b1t_channel_idle_destroy_rejected_postgres() -> TestResult { run_case(Case::ChannelIdle) }
#[test]
fn b1t_channel_spell_reserved_destroy_rejected_postgres() -> TestResult { run_case(Case::ChannelSpellReserved) }
