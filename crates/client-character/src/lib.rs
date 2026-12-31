//! Windows about the character itself: outfit, wheel, proficiency, prey, highscores and more.
//!
//! Modules keep the paths they have in `oteryn-client`, which re-exports them.
#![cfg(any(windows, feature = "bevy-shell"))]
// `test-support` compiles the fixtures without the tests that use most of them.
#![cfg_attr(
    all(feature = "test-support", not(test)),
    allow(dead_code, unused_imports, unused_macros)
)]
// Some fixtures that are public for the window tests name types that stay private.
#![cfg_attr(
    any(test, feature = "test-support"),
    allow(private_bounds, private_interfaces)
)]
// These lints read an exported API. The items are public only for the window package.
#![allow(
    async_fn_in_trait,
    clippy::len_without_is_empty,
    clippy::missing_safety_doc,
    clippy::new_without_default,
    clippy::result_unit_err,
    clippy::should_implement_trait
)]

#[macro_use]
extern crate oteryn_client_ui;

pub mod bevy_shell;

// The game logic keeps its paths too.
pub(crate) use oteryn_client_play::{appearance_mount_binding, map, play};
#[allow(unused_imports)]
#[cfg(any(test, feature = "test-support"))]
pub(crate) use oteryn_client_play::{character_selection, combat_input};
