//! The tests here need more than one window; the code they test is in `client-trade`.
#[allow(unused_imports)]
#[cfg(test)]
use super::super::super::parts;
#[allow(unused_imports)]
#[cfg(test)]
use super::super::widgets::line;
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_trade::bevy_shell::game_ui::market::offers::widgets::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_trade::bevy_shell::game_ui::market::offers::widgets::{COIN, sum};

#[cfg(test)]
mod picture_tests;
