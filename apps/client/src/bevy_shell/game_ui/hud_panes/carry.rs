//! The tests here need more than one window; the code they test is in `client-kit`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::game_ui::hud_panes::carry::Layout;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::game_ui::hud_panes::carry::*;

#[cfg(test)]
mod tests;
