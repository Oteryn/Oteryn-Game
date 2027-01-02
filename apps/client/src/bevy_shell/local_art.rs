//! The tests here need more than one window; the code they test is in `client-kit`.
#[allow(unused_imports)]
#[cfg(test)]
use bevy::asset::RenderAssetUsages;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::image::ImageFormat;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::render::render_resource::Extent3d;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::render::render_resource::TextureDimension;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::render::render_resource::TextureFormat;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::local_art::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::local_art::{
    Art, LocalArt, NPC_MARKS, QUEST_MARKS, marks_of, npc_marks,
};
#[allow(unused_imports)]
#[cfg(test)]
use std::path::Path;

pub(crate) mod controls;
pub(crate) mod skin;
#[cfg(test)]
pub(super) mod tests;
