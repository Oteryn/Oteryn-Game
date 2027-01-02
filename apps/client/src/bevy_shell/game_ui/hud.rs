//! The tests here need more than one window; the code they test is in `client-hud`.
#[allow(unused_imports)]
#[cfg(test)]
use super::super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use super::super::ui::Skins;
#[allow(unused_imports)]
#[cfg(test)]
use super::shared::EquipmentWidget;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui::InteractionDisabled;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::Activate;
#[allow(unused_imports)]
#[cfg(test)]
use layout::setup;
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::game_ui::hud::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::game_ui::hud::{
    CombatControl, Command, DevOverlay, ExpertControls, HarmonyIcon, HudAction, InfoText, MonkRow,
    VipMetadata, VipNameLabel, VitalFill, VitalLabel, button, install, install_blessings_for_test,
    project, status_line,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::battle::Action;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui_bevy as source;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_session::ChaseMode;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_session::EntityRef;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_session::FightMode;

#[path = "hud/battle.rs"]
pub(crate) mod battle;
#[path = "hud/blessings.rs"]
pub(crate) mod blessings;
pub(crate) mod monk_points;
#[path = "hud/skills.rs"]
pub(crate) mod skills;
#[path = "hud/status_icons.rs"]
pub(crate) mod status_icons;
#[cfg(test)]
#[path = "hud/tests.rs"]
pub(super) mod tests;
#[path = "hud/vip.rs"]
pub(crate) mod vip;

#[cfg(test)]
pub(super) use battle::live_state_tests as wire_tests;
