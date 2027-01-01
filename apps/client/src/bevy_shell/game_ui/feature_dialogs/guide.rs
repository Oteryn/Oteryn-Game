//! The tests here need more than one window; the code they test is in `client-cyclopedia`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_cyclopedia::bevy_shell::game_ui::feature_dialogs::guide::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_cyclopedia::bevy_shell::game_ui::feature_dialogs::guide::{
    ArticlePage, Browse, State, browse, setup,
};

#[cfg(test)]
#[path = "guide_click_tests.rs"]
mod guide_click_tests;
#[cfg(test)]
pub(crate) use guide_click_tests::text as page_text;
