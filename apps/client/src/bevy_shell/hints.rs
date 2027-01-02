//! The tests here need more than one window; the code they test is in `client-kit`.
#[allow(unused_imports)]
#[cfg(test)]
use super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use crate::play::PointerAction;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::window::SystemCursorIcon;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::hints::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::hints::{
    Hint, HintRoot, HintState, HintText, LensRoot, install, setup, shown_text,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui_bevy as source;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(super) use tests::with_hud_reply;
