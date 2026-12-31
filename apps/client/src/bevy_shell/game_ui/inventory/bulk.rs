//! The tests here need more than one window; the code they test is in `client-items`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_items::bevy_shell::game_ui::inventory::bulk::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_items::bevy_shell::game_ui::inventory::bulk::{
    Destination, Open, Picker, Root, Selection, button, entry, install, project,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui_bevy as source;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_session::container_tree::ContainerView;

#[cfg(test)]
mod tests;

#[cfg(test)]
#[test]
fn managed_move_previews_and_confirms_without_an_open_destination() -> tests::TestResult {
    tests::managed_move_test(oteryn_session::CommandStatus::Accepted, false)
}
