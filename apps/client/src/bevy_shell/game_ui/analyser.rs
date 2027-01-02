//! The tests here need more than one window; the code they test is in `client-hud`.
#[allow(unused_imports)]
#[cfg(test)]
use super::AnalyserSelector as Selector;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::input_focus::InputFocus;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::Activate;
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::game_ui::analyser::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::game_ui::analyser::{
    ConfigControl, ConfigField, ConfigKind, Control, Overlay, Refresh, Report, install, keyboard,
    open, refresh, title,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::analyser::Tool;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::analyser::display::Rate;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::analyser::display::Section;
#[allow(unused_imports)]
#[cfg(test)]
use output::CopyReport;

#[cfg(test)]
mod tests;
