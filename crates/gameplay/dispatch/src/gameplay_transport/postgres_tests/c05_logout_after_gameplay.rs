use super::party_buffs_fixtures::run_party_logout;
use super::TestResult;

#[test]
fn c05_fluid_use_and_party_spell_leave_holder_available_for_logout() -> TestResult {
    run_party_logout()
}
