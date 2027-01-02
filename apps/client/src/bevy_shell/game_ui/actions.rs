//! The tests here need more than one window; the code they test is in `client-items`.
#[allow(unused_imports)]
#[cfg(test)]
use super::super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use super::super::ui::Skins;
#[allow(unused_imports)]
#[cfg(test)]
use super::otui::action_style::SLOT_SIZE;
#[allow(unused_imports)]
#[cfg(test)]
use super::shared::ROW_SLOTS;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::gameplay_dialogs::art;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::gameplay_dialogs::popup;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::gameplay_dialogs::scale::Module;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::gameplay_dialogs::scale::ModuleScale;
#[allow(unused_imports)]
#[cfg(test)]
use crate::play::BarGesture;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::picking::events::PointerRelease;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::picking::pointer::PointerButton;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui::InteractionDisabled;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui::Pressed;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::Activate;
#[allow(unused_imports)]
#[cfg(test)]
use menu::Filled;
#[allow(unused_imports)]
#[cfg(test)]
use menu::menu_items;
#[allow(unused_imports)]
pub(crate) use oteryn_client_items::bevy_shell::game_ui::actions::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_items::bevy_shell::game_ui::actions::{
    ActionControl, ActionHint, BarCapacities, BarRow, CooldownLine, DockAnchor, Generation,
    MenuChoice, MenuEntry, SlotCaption, SlotGrey, SlotHotkey, SlotIcon, SlotMenu, SlotSeconds,
    arrows, button, install, setup,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui_bevy as source;

#[cfg(test)]
mod cooldown_tests;
pub(crate) mod editor;
#[cfg(test)]
mod icon_tests;
#[cfg(test)]
mod item_drag_tests;
#[cfg(test)]
pub(super) mod tests;
