//! The tests here need more than one window; the code they test is in `client-cyclopedia`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::game_ui::parts::Combo;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui::InteractionDisabled;
#[allow(unused_imports)]
pub(crate) use oteryn_client_cyclopedia::bevy_shell::game_ui::journal::archive::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_cyclopedia::bevy_shell::game_ui::journal::archive::{
    Control, Spell, build, project, read,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_runtime::spell_catalog::spellbook_details::PAGE_SIZE;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_runtime::spell_catalog::spellbook_details::Page;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_session::spell_catalog::SpellCatalogEntry;

#[cfg(test)]
pub(super) mod tests;
