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
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::game_ui::hud::skills::{
    Base, Fill, HeadRow, HeadTrack, Header, Label, LevelFill, ResourceRow, ResourceValue, Slot,
    StaminaFill, Track, Value, fit_width, install, progress, resource_text, skill_color,
};
#[cfg(all(test, feature = "live-ui"))]
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::game_ui::hud::skills::{
    preview_panel, preview_resources,
};

#[cfg(test)]
#[path = "skills_tests.rs"]
mod tests;
