//! Command 9 onto, over and off the floor of a named House.
use super::TestResult;
use super::house_balloon_fixtures::{Case, run_case};

#[test]
fn house_owner_drops_and_picks_up_one_item_and_replays_move_nothing() -> TestResult {
    run_case(Case::Floor { owner: true })
}

#[test]
fn house_guest_moves_floor_items_until_access_is_revoked() -> TestResult {
    run_case(Case::Floor { owner: false })
}
