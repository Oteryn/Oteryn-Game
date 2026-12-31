//! The tests here need more than one window; the code they test is in `client-options`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::text::EditableText;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::Activate;
#[allow(unused_imports)]
pub(crate) use oteryn_client_options::bevy_shell::game_ui::options::minimap_transfer::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_options::bevy_shell::game_ui::options::minimap_transfer::{
    Transfer, TransferPath, build, transfer,
};

#[cfg(test)]
mod tests;
