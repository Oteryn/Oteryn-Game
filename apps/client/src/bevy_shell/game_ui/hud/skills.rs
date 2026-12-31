//! The tests here need more than one window; the code they test is in `client-hud`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::game_ui::shared::grouped;
#[allow(unused_imports)]
#[cfg(test)]
use crate::play::feature_0274_loyalty_skills::view::SkillsBar;
#[allow(unused_imports)]
#[cfg(test)]
use crate::play::feature_0274_loyalty_skills::view::SkillsNumbers;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::picking::hover::Hovered;
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::game_ui::hud::skills::*;

#[cfg(test)]
#[path = "skills_tests.rs"]
mod tests;
