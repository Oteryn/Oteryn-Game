//! The tests here need more than one window; the code they test is in `client-cyclopedia`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::ValueChange;
#[allow(unused_imports)]
pub(crate) use oteryn_client_cyclopedia::bevy_shell::game_ui::feature_forms::native::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_cyclopedia::bevy_shell::game_ui::feature_forms::native::{
    Live, Model, Row, Rows, State, Target, Window, title, window,
};

pub(crate) mod items;
#[cfg(test)]
mod shown;

#[cfg(test)]
pub(in crate::bevy_shell::game_ui) use shown::{choose_row, shown_lines};
