//! One physical map rectangle shared by rendering, picking and viewport-dependent zoom.
use super::{
    super::{
        local_art::{LocalArt, skin},
        owner::HostOwner,
    },
    WorldRegion,
};
use crate::scene::SceneSize;
use bevy::{
    camera::{
        ClearColorConfig, Viewport,
        visibility::{RenderLayers, VisibleEntities},
    },
    prelude::*,
    window::PrimaryWindow,
};

#[derive(Default, Clone, Copy)]
pub(in crate::bevy_shell) enum ViewMode {
    #[default]
    Panel,
    Framed,
    Full,
}
impl ViewMode {
    pub fn cycle(&mut self) {
        *self = match self {
            Self::Panel => Self::Full,
            Self::Framed => Self::Panel,
            Self::Full => Self::Framed,
        };
    }
}
#[derive(Component)]
pub struct WorldCamera;
/// The background around the map, with the size and the picture it was laid out for.
#[derive(Component, Default)]
pub struct WorldBackdrop(pub Option<(Vec2, Option<Vec2>)>);
#[derive(Resource, Default, Clone, Copy)]
pub struct WorldViewport {
    pub origin: UVec2,
    pub size: UVec2,
}
impl WorldViewport {
    pub fn scene_point(self, point: Vec2, scene_size: UVec2) -> Option<Vec2> {
        if !point.is_finite() || self.size.x == 0 || self.size.y == 0 {
            return None;
        }
        let origin = self.origin.as_vec2();
        if !point.cmpge(origin).all() || !point.cmplt(origin + self.size.as_vec2()).all() {
            return None;
        }
        let local = point - origin - self.scene_offset(scene_size);
        (local.cmpge(Vec2::ZERO).all() && local.cmplt(scene_size.as_vec2()).all()).then_some(local)
    }
    pub fn scene_offset(self, scene_size: UVec2) -> Vec2 {
        ((self.size.as_vec2() - scene_size.as_vec2()) * 0.5).floor()
    }
}
const FRAME_PATH: &str = "images/game/sidebar/widget-frame.png";

/// Share the same neutral frame with the map margins, dock and dialog surfaces.
/// A supplied skin still takes priority over the built-in one.
pub(super) fn install_sidebar_skin(
    catalog: Option<ResMut<crate::bevy_shell::ui::OptionalArt>>,
    images: Option<ResMut<Assets<Image>>>,
) {
    if let (Some(mut catalog), Some(mut images)) = (catalog, images)
        && !catalog.contains(FRAME_PATH)
    {
        catalog.sidebar_frame = Some(images.add(sidebar_skin()));
    }
}

fn sidebar_skin() -> Image {
    use bevy::{
        asset::RenderAssetUsages,
        image::ImageSampler,
        render::render_resource::{Extent3d, TextureDimension, TextureFormat},
    };
    // 4 px bevels around the 96 x 92 tile sampled by the map backdrop.
    let mut pixels = Vec::with_capacity(104 * 115 * 4);
    let mut grain = 17_u32;
    for y in 0..115 {
        for x in 0..104 {
            grain = grain.wrapping_mul(1664525).wrapping_add(1013904223);
            let shade = match (x, y) {
                (0 | 103, _) | (_, 0 | 114 | 16) => 25,
                (1, _) | (_, 1) => 105,
                (102, _) | (_, 113) => 36,
                (_, 2..=15) => 45 + (grain >> 29) as u8,
                _ => 64 + (grain >> 28) as u8,
            };
            pixels.extend_from_slice(&[shade, shade, shade, 255]);
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: 104,
            height: 115,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        pixels,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    image.sampler = ImageSampler::nearest();
    image
}

pub fn sidebar_texture(
    assets: &AssetServer,
    catalog: Option<&crate::bevy_shell::ui::OptionalArt>,
) -> Option<Handle<Image>> {
    let catalog = catalog?;
    if catalog.contains(FRAME_PATH) {
        Some(assets.load(FRAME_PATH))
    } else {
        catalog.sidebar_frame.clone()
    }
}
/// The skin of the columns and dialogs. The player's own window frame, which has the same title
/// and bevel, comes before the installed sidebar art.
pub(super) fn panel_texture(
    assets: &AssetServer,
    catalog: Option<&crate::bevy_shell::ui::OptionalArt>,
    local: Option<&LocalArt>,
) -> Option<Handle<Image>> {
    local
        .and_then(|local| local.known(skin::FRAME).cloned())
        .or_else(|| sidebar_texture(assets, catalog))
}
pub fn setup(
    mut commands: Commands,
    assets: Res<AssetServer>,
    catalog: Option<Res<crate::bevy_shell::ui::OptionalArt>>,
    local: Option<Res<LocalArt>>,
    columns: Query<Entity, With<super::hud_panes::Column>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
) {
    // Reuse only the interior of the supplied sidebar skin, excluding the title and bevel.
    let texture = panel_texture(&assets, catalog.as_deref(), local.as_deref());
    if let Some(texture) = &texture {
        for entity in &columns {
            commands.entity(entity).try_insert(ImageNode {
                image: texture.clone(),
                rect: Some(TILE),
                image_mode: NodeImageMode::Tiled {
                    tile_x: true,
                    tile_y: true,
                    stretch_value: 1.,
                },
                ..default()
            });
        }
    }
    commands.spawn((
        Camera2d,
        Camera {
            clear_color: ClearColorConfig::Custom(Color::BLACK),
            ..default()
        },
        WorldCamera,
        RenderLayers::layer(1),
    ));
    commands.spawn((
        // The grey client background shows around the map. Not a sprite: beside other pictures on
        // the map Bevy did not draw it (seen live on Direct3D 12).
        Mesh2d(meshes.add(backdrop(Vec2::ONE, None))),
        MeshMaterial2d(materials.add(match texture {
            Some(texture) => ColorMaterial::from(texture),
            None => ColorMaterial::from(Color::srgb_u8(70, 70, 70)),
        })),
        Transform::from_xyz(0., 0., -10.),
        Visibility::Hidden,
        WorldBackdrop::default(),
        RenderLayers::layer(1),
    ));
}

/// The part of the window skin inside its title and bevel.
const TILE: Rect = Rect {
    min: Vec2::new(4., 19.),
    max: Vec2::new(100., 111.),
};

/// A plane of `size` around the origin, tiled from its upper left corner with [`TILE`] of a
/// picture of the size `skin`, or plain without one.
fn backdrop(size: Vec2, skin: Option<Vec2>) -> Mesh {
    use bevy::{
        asset::RenderAssetUsages,
        mesh::{Indices, PrimitiveTopology},
    };
    let step = skin.map_or(size, |_| TILE.size()).max(Vec2::ONE);
    let cells = (size / step).ceil().as_uvec2();
    let (mut positions, mut uv, mut indices) = (Vec::new(), Vec::new(), Vec::new());
    for row in 0..cells.y {
        for column in 0..cells.x {
            let start = Vec2::new(column as f32, row as f32) * step;
            let shown = step.min(size - start);
            let first = positions.len() as u32;
            for corner in [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y] {
                let at = start + corner * shown - size / 2.;
                positions.push([at.x, -at.y, 0.]);
                uv.push(skin.map_or([0.; 2], |skin| {
                    ((TILE.min + corner * shown) / skin).to_array()
                }));
            }
            indices.extend([0, 2, 1, 0, 3, 2].map(|corner| first + corner));
        }
    }
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
    .with_inserted_indices(Indices::U32(indices))
}

/// Lays the background over the whole map panel once its picture is loaded.
pub fn project_backdrop(
    viewport: Res<WorldViewport>,
    windows: Query<&Window, With<PrimaryWindow>>,
    images: Res<Assets<Image>>,
    materials: Res<Assets<ColorMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut backdrops: Query<(
        &mut WorldBackdrop,
        &Mesh2d,
        &MeshMaterial2d<ColorMaterial>,
        &mut Visibility,
    )>,
) {
    let scale = windows.single().map_or(1., Window::scale_factor);
    let size = viewport.size.as_vec2() / scale;
    for (mut drawn, mesh, material, mut visibility) in &mut backdrops {
        let texture = materials
            .get(&material.0)
            .and_then(|material| material.texture.as_ref());
        let skin = texture
            .and_then(|texture| images.get(texture))
            .map(Image::size_f32);
        let ready = size.min_element() > 0. && (texture.is_none() || skin.is_some());
        visibility.set_if_neq(if ready {
            Visibility::Visible
        } else {
            Visibility::Hidden
        });
        if ready && drawn.0 != Some((size, skin)) {
            drawn.0 = Some((size, skin));
            if let Some(mut mesh) = meshes.get_mut(&mesh.0) {
                *mesh = backdrop(size, skin);
            }
        }
    }
}
pub fn project(
    owner: NonSend<HostOwner>,
    nodes: Query<(&ComputedNode, &UiGlobalTransform), With<WorldRegion>>,
    regions: Res<super::GameRegions>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut viewport: ResMut<WorldViewport>,
    mut cameras: Query<(&mut Camera, &mut VisibleEntities), With<WorldCamera>>,
) {
    let (Ok(window), Ok((mut camera, mut seen))) = (windows.single(), cameras.single_mut()) else {
        return;
    };
    if owner.play.is_none() {
        camera.is_active = true;
        camera.viewport = None;
        *viewport = WorldViewport::default();
        return;
    }
    let Ok((node, transform)) = nodes.get(regions.world) else {
        return;
    };
    // The border is the room around a map window that the player made smaller.
    let start = (transform.translation - node.size() * 0.5 + node.border.min_inset)
        .round()
        .max(Vec2::ZERO)
        .as_uvec2();
    let end = (transform.translation + node.size() * 0.5 - node.border.max_inset)
        .round()
        .max(Vec2::ZERO)
        .as_uvec2()
        .min(UVec2::new(
            window.physical_width(),
            window.physical_height(),
        ));
    let size = end.saturating_sub(start);
    let (start, size) = match owner.view_mode {
        ViewMode::Panel => (start, size),
        ViewMode::Framed => {
            // Match the whole physical pixels used for tile rendering and picking.
            let tiles = owner
                .play
                .as_ref()
                .map_or(SceneSize::LIVE, |play| play.view.scene().size());
            let cells = UVec2::new(tiles.columns, tiles.rows);
            let fitted = cells * (size / cells).min_element();
            (start + (size - fitted) / 2, fitted)
        }
        ViewMode::Full => (
            UVec2::ZERO,
            UVec2::new(window.physical_width(), window.physical_height()),
        ),
    };
    if size.x == 0 || size.y == 0 {
        camera.is_active = false;
        camera.viewport = None;
        // Bevy keeps the last list of an inactive camera. Shown again after a minimised window, the
        // renderer took the old list for drawn already and never drew the map again.
        seen.clear_all();
        *viewport = WorldViewport::default();
        return;
    }
    if camera.is_active
        && viewport.origin == start
        && viewport.size == size
        && camera
            .viewport
            .as_ref()
            .is_some_and(|v| v.physical_position == start && v.physical_size == size)
    {
        return;
    }
    camera.is_active = true;
    viewport.origin = start;
    viewport.size = size;
    camera.viewport = Some(Viewport {
        physical_position: start,
        physical_size: size,
        ..default()
    });
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn default_dock_tile_fits_the_backdrop_and_has_neutral_opaque_pixels()
    -> Result<(), &'static str> {
        let skin = sidebar_skin();
        assert_eq!(skin.size(), UVec2::new(104, 115));
        let pixels = skin.data.as_deref().ok_or("missing frame pixels")?;
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[0] == p[1] && p[1] == p[2] && p[3] == 255)
        );
        assert!(pixels[4 * (10 * 104 + 12)] < pixels[4 * (35 * 104 + 12)]);
        Ok(())
    }

    #[test]
    fn map_picking_uses_visible_map_origin_and_rejects_panels()
    -> Result<(), Box<dyn std::error::Error>> {
        let map = WorldViewport {
            origin: UVec2::new(4, 28),
            size: UVec2::new(800, 560),
        };
        let scene =
            oteryn_renderer::TileView::new(oteryn_renderer::TileCoord::new(-7, -5), 48, 15, 11)?;
        let size = UVec2::new(720, 528);
        let local = map
            .scene_point(Vec2::new(44., 44.), size)
            .ok_or("visible map point rejected")?;
        assert_eq!(
            crate::input::click_tile(&scene, f64::from(local.x), f64::from(local.y)),
            Some(oteryn_renderer::TileCoord::new(-7, -5))
        );
        assert!(map.scene_point(Vec2::new(820., 80.), size).is_none());
        assert!(map.scene_point(Vec2::new(44., 620.), size).is_none());
        assert!(map.scene_point(Vec2::new(f32::NAN, 44.), size).is_none());
        // Letterbox space is not a tile, even though it belongs to the map camera.
        assert!(map.scene_point(Vec2::new(10., 30.), size).is_none());
        Ok(())
    }
}

#[cfg(test)]
mod backdrop_tests {
    use super::*;
    use bevy::{asset::AssetPlugin, mesh::VertexAttributeValues::Float32x2};

    #[test]
    fn the_background_covers_the_whole_panel_and_repeats_the_inside_of_the_skin()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Mesh>()
            .init_asset::<ColorMaterial>()
            .insert_resource(WorldViewport {
                origin: UVec2::ZERO,
                size: UVec2::new(200, 100),
            })
            .add_systems(Startup, setup)
            .add_systems(Update, project_backdrop);
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        app.update();
        // A tile is 96 by 92: three columns and two rows, cut at the right and lower edge.
        let skin = Vec2::new(200., 130.);
        for (skin, cells) in [(None, 1), (Some(skin), 6)] {
            if let Some(skin) = skin {
                let image = Image::new_target_texture(
                    skin.x as u32,
                    skin.y as u32,
                    bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
                    None,
                );
                let image = app.world_mut().resource_mut::<Assets<Image>>().add(image);
                let world = app.world_mut();
                let material = world
                    .query_filtered::<&MeshMaterial2d<ColorMaterial>, With<WorldBackdrop>>()
                    .single(world)?
                    .0
                    .clone();
                world
                    .resource_mut::<Assets<ColorMaterial>>()
                    .get_mut(&material)
                    .ok_or("material")?
                    .texture = Some(image);
                app.update();
            }
            let world = app.world_mut();
            let (mesh, visibility) = world
                .query_filtered::<(&Mesh2d, &Visibility), With<WorldBackdrop>>()
                .single(world)?;
            assert_eq!(*visibility, Visibility::Visible);
            let mesh = world.resource::<Assets<Mesh>>().get(mesh).ok_or("mesh")?;
            let points = mesh
                .attribute(Mesh::ATTRIBUTE_POSITION)
                .and_then(|points| points.as_float3())
                .ok_or("points")?;
            assert_eq!(points.len(), cells * 4);
            let points: Vec<_> = points.iter().map(|p| Vec2::new(p[0], p[1])).collect();
            let bounds = Rect::from_center_size(Vec2::ZERO, Vec2::new(200., 100.));
            assert_eq!(points.iter().copied().reduce(Vec2::min), Some(bounds.min));
            assert_eq!(points.iter().copied().reduce(Vec2::max), Some(bounds.max));
            let Some(Float32x2(uv)) = mesh.attribute(Mesh::ATTRIBUTE_UV_0) else {
                return Err("no picture places".into());
            };
            if let Some(skin) = skin {
                let texels: Vec<_> = uv.iter().map(|at| Vec2::from(*at) * skin).collect();
                assert!(texels.iter().all(|at| {
                    at.cmpge(TILE.min - 0.01).all() && at.cmple(TILE.max + 0.01).all()
                }));
                // The last cell shows eight columns of the skin and as many rows.
                assert!(texels[22].distance(TILE.min + 8.) < 0.01);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod modes {
    use super::*;
    use crate::bevy_shell::{
        input::route_keyboard,
        owner::{ActivePlay, Phase},
    };
    #[test]
    fn control_period_cycles_camera_viewports() -> Result<(), Box<dyn std::error::Error>> {
        use oteryn_input_actions::{
            ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent,
        };
        let mut app = playing(ViewMode::Panel)?;
        let mut areas = Vec::new();
        for _ in 0..4 {
            app.update();
            areas.push(app.world().resource::<WorldViewport>().size);
            route_keyboard(
                &mut app.world_mut().non_send_mut::<HostOwner>(),
                NormalizedInputEvent::Key {
                    code: KeyCode::new(55)?,
                    modifiers: Modifiers::one(Modifier::Control),
                    state: ButtonState::Pressed,
                    repeat: false,
                },
                false,
                None,
            );
        }
        assert_eq!(areas[0], areas[3]);
        assert_ne!(areas[0], areas[1]);
        assert!(areas[..3].contains(&UVec2::new(1200, 900)));
        Ok(())
    }

    #[test]
    fn a_minimised_window_leaves_no_old_list_of_the_drawn_map()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut app = playing(ViewMode::Panel)?;
        let drawn = app.world_mut().spawn_empty().id();
        let kind = std::any::TypeId::of::<Mesh2d>();
        app.update();
        // What Bevy found visible in the last frame before the window was minimised.
        camera(&mut app)?.1.push(drawn, kind);
        app.update();
        assert!(camera(&mut app)?.0.is_active);
        assert_eq!(camera(&mut app)?.1.len(kind), 1);

        resize(&mut app, 0, 0)?;
        app.update();
        assert!(!camera(&mut app)?.0.is_active);
        // Bevy fills no list of an inactive camera, so this is what the first new frame starts from.
        resize(&mut app, 1200, 900)?;
        app.update();
        let (shown, seen) = camera(&mut app)?;
        assert!(shown.is_active);
        assert!(seen.is_empty(kind), "the map counts as drawn already");
        Ok(())
    }

    fn playing(mode: ViewMode) -> Result<App, Box<dyn std::error::Error>> {
        let mut owner = HostOwner::new(None)?;
        let (link, _, _) = crate::play::play_channel();
        owner.play = Some(ActivePlay {
            link,
            view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        });
        owner.phase = Phase::Playing;
        owner.view_mode = mode;
        let mut app = App::new();
        app.insert_non_send(owner)
            .init_resource::<WorldViewport>()
            .add_systems(Update, project);
        let mut window = Window::default();
        window.resolution.set_physical_resolution(1200, 900);
        app.world_mut().spawn((window, PrimaryWindow));
        let world = app
            .world_mut()
            .spawn((
                WorldRegion,
                ComputedNode {
                    size: Vec2::new(800., 500.),
                    ..default()
                },
                UiGlobalTransform::from_translation(Vec2::new(500., 350.)),
            ))
            .id();
        app.insert_resource(super::super::GameRegions {
            world,
            vitals: world,
            minimap: world,
            equipment: world,
            containers: world,
            battle: world,
            skills: world,
            vip: world,
            analyzers: world,
            chat: world,
            bars: world,
        });
        app.world_mut().spawn((WorldCamera, Camera::default()));
        Ok(app)
    }

    type Shown<'a> = (&'a Camera, Mut<'a, VisibleEntities>);

    fn camera(app: &mut App) -> Result<Shown<'_>, Box<dyn std::error::Error>> {
        let world = app.world_mut();
        Ok(world
            .query_filtered::<(&Camera, &mut VisibleEntities), With<WorldCamera>>()
            .single_mut(world)?)
    }

    fn resize(app: &mut App, width: u32, height: u32) -> Result<(), Box<dyn std::error::Error>> {
        let world = app.world_mut();
        let mut window = world.query::<&mut Window>().single_mut(world)?;
        window.resolution.set_physical_resolution(width, height);
        Ok(())
    }
}
