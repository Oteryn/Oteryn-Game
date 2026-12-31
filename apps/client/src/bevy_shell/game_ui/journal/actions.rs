//! The tests here need more than one window; the code they test is in `client-cyclopedia`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_cyclopedia::bevy_shell::game_ui::journal::actions::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_cyclopedia::bevy_shell::game_ui::journal::actions::{
    Values, perform, values,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::quest_log;

#[cfg(test)]
#[path = "mission_tracking_tests.rs"]
mod mission_tracking_tests;
#[cfg(test)]
#[path = "quest_test_session.rs"]
mod quest_test_session;
