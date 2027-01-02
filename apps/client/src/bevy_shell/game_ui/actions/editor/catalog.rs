//! The tests here need more than one window; the code they test is in `client-items`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
#[cfg(test)]
use crate::play::SpellAim;
#[allow(unused_imports)]
pub(crate) use oteryn_client_items::bevy_shell::game_ui::actions::editor::catalog::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_items::bevy_shell::game_ui::actions::editor::catalog::{
    CatalogRoot, Choice, Key, PARAMETER_FIELD, Row, assign, choose, project,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_session::spell_catalog::SpellCatalogEntry;

#[cfg(test)]
mod tests;
