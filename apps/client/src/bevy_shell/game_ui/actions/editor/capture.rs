//! The tests here need more than one window; the code they test is in `client-items`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::game_ui::shared::chord;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_items::bevy_shell::game_ui::actions::editor::capture::reserved;
#[allow(unused_imports)]
pub(crate) use oteryn_client_items::bevy_shell::game_ui::actions::editor::capture::*;

#[cfg(test)]
mod tests;
