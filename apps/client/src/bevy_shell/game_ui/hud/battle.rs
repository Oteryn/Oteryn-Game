//! The tests here need more than one window; the code they test is in `client-hud`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
#[cfg(test)]
use crate::play::feature_0017_attack::view::BattleListPreferences;
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::game_ui::hud::battle::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::game_ui::hud::battle::{
    Chord, Feedback, Filter, FilterButton, HealthFill, RowCaption, RowRelease, Snapshot,
    TargetFrame, battle_filters, battle_label, filter_edge, hidden, name, project, pvp_controls,
    request_pvp,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::localization;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::localization::Language;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_session::WorldSpatialEntity;

#[cfg(test)]
#[path = "battle/combat_tests.rs"]
mod combat_tests;
#[cfg(test)]
#[path = "battle/live_state_tests.rs"]
pub(in crate::bevy_shell::game_ui) mod live_state_tests;
#[cfg(test)]
#[path = "battle/marks_tests.rs"]
mod marks_tests;
#[cfg(test)]
#[path = "../../../features/0087-pvp-expert/tests/bevy_feedback.rs"]
mod pvp_feedback_tests;
#[path = "battle/row_widget.rs"]
pub(crate) mod row_widget;
#[cfg(test)]
#[path = "../../../features/0017-attack/tests/bevy_health.rs"]
mod tests;
