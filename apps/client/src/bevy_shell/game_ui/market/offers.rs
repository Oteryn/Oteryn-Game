//! The tests here need more than one window; the code they test is in `client-trade`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_trade::bevy_shell::game_ui::market::offers::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_trade::bevy_shell::game_ui::market::offers::{
    Preview, Price, install,
};

pub(crate) mod widgets;
