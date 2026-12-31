//! The tests here need more than one window; the code they test is in `client-kit`.
#[allow(unused_imports)]
#[cfg(test)]
use bevy::picking::hover::HoverMap;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::picking::pointer::PointerId;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::picking::pointer::PointerLocation;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::Button;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::window::PrimaryWindow;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::input::hits::WorldPointerHits;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::input::hits::*;

#[cfg(test)]
mod tests;
