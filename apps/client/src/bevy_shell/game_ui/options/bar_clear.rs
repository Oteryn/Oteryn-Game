//! The tests here need more than one window; the code they test is in `client-options`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::game_ui::shared::ROW_SLOTS;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::Activate;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_options::bevy_shell::game_ui::options::bar_clear::build;
#[allow(unused_imports)]
pub(crate) use oteryn_client_options::bevy_shell::game_ui::options::bar_clear::*;

#[cfg(test)]
mod tests;
