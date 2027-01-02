//! An outline around the thing that lights up under the pointer, drawn by a shader of our own.
//! It lies on the picture of the map, so it ends where the map ends and is scaled with it.
use super::marks;
use crate::bevy_shell::{
    game_ui::viewport::WorldViewport,
    scene::picture::{LAYER, MapPicture},
};
use bevy::{
    asset::{
        AssetEventSystems, AssetPath, embedded_asset, embedded_path,
        io::embedded::EmbeddedAssetRegistry,
    },
    camera::visibility::{NoFrustumCulling, RenderLayers},
    prelude::*,
    render::render_resource::AsBindGroup,
    shader::ShaderRef,
    sprite_render::{AlphaMode2d, Material2d, Material2dPlugin},
    transform::TransformSystems,
    window::PrimaryWindow,
};

/// Over every quad of the map, in sight of its camera.
const DEPTH: f32 = 900.;

/// The joined shape of the lit thing, without its neighbours in the atlas.
#[derive(Asset, AsBindGroup, TypePath, Clone, Debug, Default)]
pub struct OutlineMaterial {
    #[texture(0)]
    pub shape: Option<Handle<Image>>,
}

pub(in crate::bevy_shell) fn shader_path() -> AssetPath<'static> {
    AssetPath::from_path_buf(embedded_path!("outline.wgsl")).with_source("embedded")
}

impl Material2d for OutlineMaterial {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Path(shader_path())
    }

    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }
}

/// What lights up now, for the outline.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Lit {
    pub(super) shape: Handle<Image>,
    /// Where the shape lies, in physical pixels of the window.
    pub(super) place: Rect,
    /// Physical pixels for one of the source.
    pub(super) zoom: f32,
}

/// Beside the highlight, which finds the shape.
#[derive(Component, Default, PartialEq)]
pub struct Outlined(pub(super) Option<Lit>);

#[derive(Component)]
pub struct Outline;

pub(super) fn install(app: &mut App) {
    // A test of the hints alone has no meshes.
    if !app.world().contains_resource::<EmbeddedAssetRegistry>()
        || !app.world().contains_resource::<Assets<Mesh>>()
    {
        return;
    }
    embedded_asset!(app, "outline.wgsl");
    app.add_plugins(Material2dPlugin::<OutlineMaterial>::default())
        .add_systems(Startup, setup)
        .add_systems(
            PostUpdate,
            project
                .after(marks::present)
                .before(AssetEventSystems)
                .before(TransformSystems::Propagate),
        );
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<OutlineMaterial>>,
) {
    commands.spawn((
        Outline,
        Mesh2d(meshes.add(Rectangle::new(1., 1.))),
        MeshMaterial2d(materials.add(OutlineMaterial::default())),
        Transform::from_xyz(0., 0., DEPTH),
        Visibility::Hidden,
        RenderLayers::layer(LAYER),
        NoFrustumCulling,
    ));
}

/// Puts the unit rectangle over the shape and one source pixel around it, as the camera of the
/// picture sees it: from the middle of the map panel, upwards, in logical pixels.
fn over(lit: &Lit, viewport: WorldViewport, factor: f32) -> Transform {
    let middle = viewport.origin.as_vec2() + viewport.size.as_vec2() / 2.;
    let centre = (lit.place.center() - middle) / factor;
    let size = (lit.place.size() + 2. * lit.zoom) / factor;
    Transform::from_xyz(centre.x, -centre.y, DEPTH).with_scale(size.extend(1.))
}

/// Only the place changes while the thing or the map moves; the mesh never does.
fn project(
    lit: Query<&Outlined>,
    viewport: Res<WorldViewport>,
    picture: Option<Res<MapPicture>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut materials: ResMut<Assets<OutlineMaterial>>,
    mut outlines: Query<
        (
            &mut Transform,
            &mut Visibility,
            &MeshMaterial2d<OutlineMaterial>,
        ),
        With<Outline>,
    >,
) {
    let Ok((mut at, mut visibility, material)) = outlines.single_mut() else {
        return;
    };
    let lit = lit.single().ok().and_then(|outlined| outlined.0.as_ref());
    let (Some(lit), Ok(window), true) = (lit, windows.single(), picture.is_some()) else {
        visibility.set_if_neq(Visibility::Hidden);
        return;
    };
    at.set_if_neq(over(lit, *viewport, window.scale_factor()));
    visibility.set_if_neq(Visibility::Visible);
    let same = materials
        .get(&material.0)
        .is_some_and(|old| old.shape.as_ref() == Some(&lit.shape));
    if !same && let Some(mut material) = materials.get_mut(&material.0) {
        material.shape = Some(lit.shape.clone());
    }
}

#[cfg(test)]
mod tests;
