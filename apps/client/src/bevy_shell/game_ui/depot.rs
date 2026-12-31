//! The tests here need more than one window; the code they test is in `client-items`.
#[allow(unused_imports)]
#[cfg(test)]
use super::item_facts;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::gameplay_dialogs::popup::context_caption as caption;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::owner::Phase;
#[allow(unused_imports)]
#[cfg(test)]
use crate::play::feature_0037_depot::view::DepotUiAction as Kind;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::text::EditableText;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::Activate;
#[allow(unused_imports)]
pub(crate) use oteryn_client_items::bevy_shell::game_ui::depot::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_items::bevy_shell::game_ui::depot::{Control, TownField, install};

#[cfg(test)]
mod tests;
