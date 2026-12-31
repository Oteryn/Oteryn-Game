//! The tests here need more than one window; the code they test is in `client-hud`.
#[allow(unused_imports)]
#[cfg(test)]
use super::game_ui::viewport::WorldViewport;
#[allow(unused_imports)]
#[cfg(test)]
use super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use super::text_outline::COPIES;
#[allow(unused_imports)]
#[cfg(test)]
use super::text_outline::Outline;
#[allow(unused_imports)]
#[cfg(test)]
use super::ui::Skins;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::sprite::Text2dShadow;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::text::TextLayoutInfo;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::window::PrimaryWindow;
#[allow(unused_imports)]
#[cfg(test)]
use logic::Mode;
#[allow(unused_imports)]
#[cfg(test)]
use logic::Speech;
#[allow(unused_imports)]
#[cfg(test)]
use logic::Texts;
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::speech_bubbles::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::speech_bubbles::{
    Drawn, SpeechBubbles, project, unmeasured,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_renderer::TileCoord;

#[cfg(test)]
mod tests;
