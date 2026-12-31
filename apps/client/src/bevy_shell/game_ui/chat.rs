//! The tests here need more than one window; the code they test is in `client-hud`.
#[allow(unused_imports)]
#[cfg(test)]
use super::super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use super::super::ui::Skins;
#[allow(unused_imports)]
#[cfg(test)]
use super::GameRegions;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::gameplay_dialogs::scale::Module;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::gameplay_dialogs::scale::ModuleScale;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::input_focus::FocusCause;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::input_focus::InputFocus;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::text::EditableText;
#[allow(unused_imports)]
#[cfg(test)]
use history::SentHistory;
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::game_ui::chat::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::game_ui::chat::{
    Action, ChatModeButton, ChatRoot, ChatState, ComposeRow, Control, Field, HistoryScroll,
    MirrorPane, MirrorText, ModeButton, Tabs, Transcript, UnreadTab, end, fixture_transcript_text,
    install, keyboard, project, set_text,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::chat::ChannelEntry;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::chat::ComposerMode;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::chat::ConsoleTab;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::chat::Mode;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui_bevy as source;
#[allow(unused_imports)]
#[cfg(test)]
use submission::install_history;
#[allow(unused_imports)]
#[cfg(test)]
use submission::request;

#[cfg(test)]
mod mirror_tests;
#[cfg(test)]
mod tests;
