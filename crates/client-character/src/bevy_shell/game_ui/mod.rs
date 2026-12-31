//! The part of the game interface that this package holds.
pub mod bug_report;
pub mod highscores;
pub mod outfit;
pub mod prey;
pub mod proficiency;
pub mod rule_violation;
pub mod task_tracker;
pub mod team_finder;
pub mod tutorial;
pub mod wheel;

#[allow(unused_imports)]
use bevy::prelude::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::game_ui::*;
#[allow(unused_imports)]
use oteryn_client_ui_bevy as source;
