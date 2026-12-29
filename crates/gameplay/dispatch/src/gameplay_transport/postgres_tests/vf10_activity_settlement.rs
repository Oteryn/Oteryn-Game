use super::{TestResult, soulpit_shared_entry_fixtures};

#[test]
fn vf10_soulpit_return_stacks_at_occupied_authored_exit() -> TestResult {
    soulpit_shared_entry_fixtures::native::exit_scenario(false)
}

#[test]
fn vf10_soulpit_refused_return_keeps_the_survivor() -> TestResult {
    soulpit_shared_entry_fixtures::native::exit_scenario(true)
}
