//! The tests here need more than one window; the code they test is in `client-hud`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::input_focus::InputFocus;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::text::EditableText;
#[allow(unused_imports)]
#[cfg(test)]
use model::Snapshot;
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::game_ui::hud::vip::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::game_ui::hud::vip::{
    Action, Control, Dialog, Draft, Field, List, Message, Pending, Row, State, button, current,
    install,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::vip::Intent;

#[cfg(test)]
#[path = "vip/batch13_edit_wire.rs"]
mod batch13_edit_wire;
#[cfg(test)]
#[path = "vip/batch18_sort_and_hide.rs"]
mod batch18_sort_and_hide;
#[cfg(test)]
#[path = "vip/batch25_consent.rs"]
mod batch25_consent;
#[cfg(test)]
#[path = "vip/batch9_login_wire.rs"]
mod batch9_login_wire;
#[cfg(test)]
#[path = "vip/context_menu_tests.rs"]
mod context_menu_tests;
#[cfg(test)]
#[path = "vip/groups_tests.rs"]
mod groups_tests;
#[cfg(test)]
#[path = "vip/menu_tests.rs"]
mod menu_tests;
#[path = "vip/presentation.rs"]
pub(crate) mod presentation;
#[cfg(test)]
#[path = "vip/tests.rs"]
mod tests;
