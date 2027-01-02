use super::TestResult;
use super::quest_routes_fixtures::{Route, play};

#[test]
fn illuminator_shell_pickup_once() -> TestResult {
    play(Route::Illuminator)
}

#[test]
fn krailos_flask_and_depot() -> TestResult {
    play(Route::Krailos)
}

#[test]
fn marlin_trophy_once() -> TestResult {
    play(Route::Marlin)
}

#[test]
fn oramond_roots_and_survey() -> TestResult {
    play(Route::Oramond)
}

#[test]
fn repenters_gardens_and_mine() -> TestResult {
    play(Route::Repenters)
}
