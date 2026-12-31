//! The tests here need more than one window; the code they test is in `client-kit`.
#[allow(unused_imports)]
#[cfg(test)]
use super::live::Layout;
#[allow(unused_imports)]
#[cfg(test)]
use super::live::parse;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::ui::toolbar::editor::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::ui::toolbar::editor::{
    Editor, Status, install, refresh, theme, toggle,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui_bevy as source;
#[allow(unused_imports)]
#[cfg(test)]
use std::fs;
#[allow(unused_imports)]
#[cfg(test)]
use std::path::Path;

#[cfg(test)]
mod batch30_editor;
