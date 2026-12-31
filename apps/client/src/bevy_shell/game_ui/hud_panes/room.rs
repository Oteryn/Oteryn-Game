//! The tests here need more than one window; the code they test is in `client-kit`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::platform::collections::HashMap;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::game_ui::hud_panes::room::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::game_ui::hud_panes::room::{
    Change, Item, LOGIN_FRAMES, Place, Watch, plan,
};

#[cfg(test)]
mod tests;
