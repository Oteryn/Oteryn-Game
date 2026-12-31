//! The tests here need more than one window; the code they test is in `client-kit`.
#[allow(unused_imports)]
#[cfg(test)]
use super::game_ui::viewport::WorldViewport;
#[allow(unused_imports)]
#[cfg(test)]
use super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::camera::visibility::RenderLayers;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::render::render_resource::TextureFormat;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::window::PrimaryWindow;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::scene::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::scene::{
    QuadViewport, SceneCache, WorldQuad, project, project_quad, void_colour,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_renderer::AtlasImage;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_renderer::QuadInstance;

#[cfg(test)]
mod palette_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod typing_tests;
