//! The tests here need more than one window; the code they test is in `client-hud`.
#[allow(unused_imports)]
#[cfg(test)]
use super::spell_dock_state::Root;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::game_ui::spell_dock::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::game_ui::spell_dock::{
    Action, Results, Search, card, container, install,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_session::spell_catalog::SpellCatalogEntry;

#[cfg(test)]
mod batch28_dock;
