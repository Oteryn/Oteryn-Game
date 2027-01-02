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
pub(crate) use oteryn_client_options::bevy_shell::game_ui::options::screenshots::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_options::bevy_shell::game_ui::options::screenshots::{
    Folder, FolderOpener, build, project, use_folder,
};

#[cfg(test)]
#[path = "screenshots/automatic_tests.rs"]
mod automatic_tests;
#[cfg(test)]
mod bestiary_tests;
#[cfg(test)]
#[path = "screenshots/loot_tests.rs"]
mod loot_test;
#[cfg(test)]
mod reward_tests;
#[cfg(test)]
mod tests;
