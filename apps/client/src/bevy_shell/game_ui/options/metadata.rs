//! The tests here need more than one window; the code they test is in `client-options`.
#[allow(unused_imports)]
pub(crate) use oteryn_client_options::bevy_shell::game_ui::options::metadata::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_options::bevy_shell::game_ui::options::metadata::{
    Editor, Page, Row, Value, find, rows,
};

pub(crate) mod interface;
