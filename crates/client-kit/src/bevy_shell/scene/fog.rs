//! The mist around the live part of the map, when the map shows more tiles than the server keeps
//! current. What the player saw there shines through it; nothing in it is as it is now.
use super::picture::LAYER;
use super::*;
use crate::scene::{Scene, SceneSize};
use bevy::camera::visibility::NoFrustumCulling;
use oteryn_client_domain::world::Draw;
use std::sync::Arc;

/// How much of what lies under the mist it hides.
const DENSITY: f32 = 0.55;
/// So many tiles inside the live area the mist ends.
const SOFT: f32 = 0.5;
/// Under the map: the remembered tiles, and over them the ground of the live area.
const MEMORY_DEPTH: f32 = -2.;
const GROUND_DEPTH: f32 = -1.;
/// Over the map and the weather and under the outline of the lit thing.
const VEIL_DEPTH: f32 = 850.;

/// The parts of the fog on the picture of the map.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    /// The remembered tiles, in source pixels from the corner of the own tile.
    Memory,
    /// What is under the live tiles, so that no remembered one shows through a gap; in tiles.
    Ground,
    /// The mist, in tiles from the middle.
    Veil,
}

/// The colour of the mist. Without any light it still shows that there is something.
pub fn mist(ambient: [u8; 3]) -> Color {
    let [red, green, blue] = lit(ambient);
    let mist = Color::srgb_u8(0x86, 0x8E, 0x9A).to_linear();
    Color::linear_rgb(mist.red * red, mist.green * green, mist.blue * blue)
}

fn lit(ambient: [u8; 3]) -> [f32; 3] {
    ambient.map(|level| 0.15 + 0.85 * f32::from(level) / 255.)
}

pub fn install(app: &mut App) {
    app.add_systems(Startup, setup)
        .add_systems(Update, follow.after(super::project));
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
) {
    let SceneSize { columns, rows } = SceneSize::LIVE;
    let live = Vec2::new(columns as f32, rows as f32);
    let ground = meshes.add(Rectangle::from_size(live));
    for (part, depth, mesh) in [
        (Part::Memory, MEMORY_DEPTH, Handle::default()),
        (Part::Ground, GROUND_DEPTH, ground),
        (Part::Veil, VEIL_DEPTH, meshes.add(veil(live * 0.5))),
    ] {
        commands.spawn((
            part,
            Mesh2d(mesh),
            MeshMaterial2d(materials.add(ColorMaterial::default())),
            Transform::from_xyz(0., 0., depth),
            Visibility::Hidden,
            RenderLayers::layer(LAYER),
            NoFrustumCulling,
        ));
    }
}

/// A sheet with a hole of `live` tiles to each side. The camera of the picture cuts it to the map.
fn veil(live: Vec2) -> Mesh {
    let SceneSize { columns, rows } = SceneSize::MAX;
    let far = Vec2::new(columns as f32, rows as f32) * 0.5 + 1.;
    let lines = |axis: usize| {
        let [inner, edge, far] = [live[axis] - SOFT, live[axis], far[axis]];
        [-far, -edge, -inner, inner, edge, far]
    };
    let (across, down) = (lines(0), lines(1));
    let mut sheet = smooth::Vertices::default();
    for (row, y) in down.windows(2).enumerate() {
        for (column, x) in across.windows(2).enumerate() {
            let &[left, right] = x else { continue };
            let &[top, bottom] = y else { continue };
            if (column, row) == (2, 2) {
                continue;
            }
            let colours = [(left, top), (right, top), (left, bottom), (right, bottom)]
                .map(|(x, y)| x.abs() >= live.x || y.abs() >= live.y)
                .map(|mist| [1., 1., 1., if mist { DENSITY } else { 0. }]);
            sheet.solid_gradient(
                Vec2::new(left, top),
                Vec2::new(right - left, bottom - top),
                colours,
            );
        }
    }
    sheet.mesh()
}

/// The remembered cells in the light of the world, and no lamp.
fn memory(scene: &Scene) -> Mesh {
    let atlas = scene.atlas();
    let [red, green, blue] = lit(scene.sprites().lighting.ambient);
    let side = atlas.cell_px() as f32;
    let mut cells = smooth::Vertices::default();
    for draw in scene.fog().iter() {
        let Ok(uv) = atlas.uv_rect(draw.cell) else {
            continue;
        };
        let quad = QuadInstance {
            position: draw.offset.map(|at| at as f32),
            size: [side; 2],
            uv,
        };
        let QuadInstance { position, size, uv } = inside_cell(&quad, atlas);
        cells.cell(
            position.into(),
            size.into(),
            uv,
            [[red, green, blue, 1.]; 4],
        );
    }
    cells.mesh()
}

/// What the mesh of the remembered tiles was made of.
#[derive(Default)]
struct Made {
    cells: Arc<[Draw]>,
    atlas: (u32, u32),
    ambient: Option<[u8; 3]>,
}

type Parts = (
    &'static Part,
    &'static mut Mesh2d,
    &'static mut MeshMaterial2d<ColorMaterial>,
    &'static mut Transform,
    &'static mut Visibility,
);

fn follow(
    owner: NonSend<HostOwner>,
    window: Query<&Window, With<PrimaryWindow>>,
    viewport: Res<WorldViewport>,
    cache: Res<SceneCache>,
    (mut meshes, mut materials): (ResMut<Assets<Mesh>>, ResMut<Assets<ColorMaterial>>),
    mut parts: Query<Parts>,
    mut made: Local<Made>,
) {
    let shown = match (&owner.play, window.single(), cache.smooth.material()) {
        (Some(play), Ok(window), Some(sprites))
            if play.view.scene().fogged() && viewport.size.min_element() > 0 =>
        {
            Some((play, window.scale_factor(), sprites))
        }
        _ => None,
    };
    let Some((play, scale, sprites)) = shown else {
        for (.., mut visibility) in &mut parts {
            visibility.set_if_neq(Visibility::Hidden);
        }
        return;
    };
    let scene = play.view.scene();
    let ambient = scene.sprites().lighting.ambient;
    let live = UVec2::from(scene.view().viewport_px());
    let tile = scene.view().tile_px() as f32;
    // Window pixels from the middle of the map's place.
    let corner = viewport.scene_offset(live) - viewport.size.as_vec2() * 0.5;
    let camera = play.view.drawn_camera().map_or(Vec2::ZERO, Vec2::from);
    let own = Vec2::from(scene.health_circle_center()) - tile * 0.5;
    for (part, mut mesh, mut material, mut at, mut visibility) in &mut parts {
        let (centre, side, colour) = match part {
            Part::Memory => {
                let atlas = (scene.atlas().width(), scene.atlas().height());
                if !Arc::ptr_eq(&made.cells, scene.fog())
                    || made.atlas != atlas
                    || made.ambient != Some(ambient)
                {
                    *made = Made {
                        cells: Arc::clone(scene.fog()),
                        atlas,
                        ambient: Some(ambient),
                    };
                    mesh.0 = meshes.add(memory(scene));
                }
                if material.0 != *sprites {
                    material.0 = sprites.clone();
                }
                let side = tile / scene.atlas().cell_px().max(1) as f32;
                (corner + own + camera, side, None)
            }
            Part::Ground => {
                let void = void_colour(play.view.floor(), ambient);
                (corner + live.as_vec2() * 0.5, tile, Some(void))
            }
            Part::Veil => (corner + live.as_vec2() * 0.5, tile, Some(mist(ambient))),
        };
        if let Some(colour) = colour
            && materials
                .get(&material.0)
                .is_some_and(|material| material.color != colour)
            && let Some(mut material) = materials.get_mut(&material.0)
        {
            material.color = colour;
        }
        let place = Vec3::new(centre.x / scale, -centre.y / scale, at.translation.z);
        let side = side / scale;
        at.set_if_neq(Transform::from_translation(place).with_scale(Vec3::new(side, side, 1.)));
        visibility.set_if_neq(if *part == Part::Memory && scene.fog().is_empty() {
            Visibility::Hidden
        } else {
            Visibility::Visible
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::picture::{self, Picture, PictureCamera};
    use super::*;
    use crate::bevy_shell::owner::ActivePlay;
    use crate::play::{PlayView, play_channel};
    use oteryn_renderer::TileCoord;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn zoom(app: &mut App, percent: u16) -> TestResult {
        let mut host = app.world_mut().non_send_mut::<HostOwner>();
        let view = &mut host.play.as_mut().ok_or("play")?.view;
        let mut preferences = view.preferences().clone();
        preferences.ui_scale = percent;
        preferences.graphics.fit_viewport = true;
        preferences.graphics.integer_scaling = false;
        preferences.graphics.even_scaling = false;
        view.set_preferences(preferences)?;
        app.update();
        Ok(())
    }

    fn part(
        app: &mut App,
        wanted: Part,
    ) -> Result<(Visibility, Transform), Box<dyn std::error::Error>> {
        let world = app.world_mut();
        world
            .query::<(&Part, &Visibility, &Transform)>()
            .iter(world)
            .find(|(part, ..)| **part == wanted)
            .map(|(_, visibility, at)| (*visibility, *at))
            .ok_or_else(|| "no such part".into())
    }

    #[test]
    fn mist_lies_around_the_live_tiles_of_a_far_map_only() -> TestResult {
        let (link, _commands, _events) = play_channel();
        link.use_shared_frontend();
        let mut view = PlayView::new(TileCoord::new(100, 100), 7, &[])?;
        view.use_shared_frontend();
        view.set_world_viewport([960, 704])?;
        let mut host = HostOwner::new(None)?;
        host.play = Some(ActivePlay { view, link });
        let mut app = App::new();
        app.insert_non_send(host)
            .init_resource::<SceneCache>()
            .init_resource::<Time>()
            .init_resource::<Assets<Image>>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<ColorMaterial>>()
            .insert_resource(WorldViewport {
                origin: UVec2::ZERO,
                size: UVec2::new(960, 704),
            })
            .add_systems(Update, super::super::project);
        install(&mut app);
        picture::install(&mut app);
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        zoom(&mut app, 100)?;
        for wanted in [Part::Memory, Part::Ground, Part::Veil] {
            assert_eq!(part(&mut app, wanted)?.0, Visibility::Hidden, "{wanted:?}");
        }

        zoom(&mut app, 41)?;
        let (shown, veil) = part(&mut app, Part::Veil)?;
        assert_eq!(shown, Visibility::Visible);
        assert_eq!(veil.scale.truncate(), Vec2::splat(25.));
        let (shown, ground) = part(&mut app, Part::Ground)?;
        assert_eq!(shown, Visibility::Visible);
        // Nothing was seen out there.
        assert_eq!(part(&mut app, Part::Memory)?.0, Visibility::Hidden);
        let world = app.world_mut();
        let at = world
            .query_filtered::<&Transform, With<Picture>>()
            .single(world)?;
        assert_eq!(at.scale.truncate(), Vec2::new(37. * 25., 27. * 25.));
        // The live tiles lie in the middle of the map.
        for middle in [veil, ground] {
            assert_eq!(middle.translation.truncate(), at.translation.truncate());
        }
        let camera = world
            .query_filtered::<&Camera, With<PictureCamera>>()
            .single(world)?;
        assert!(matches!(
            camera.clear_color,
            ClearColorConfig::Custom(void) if void == mist([255; 3])
        ));

        zoom(&mut app, 122)?;
        assert_eq!(part(&mut app, Part::Veil)?.0, Visibility::Hidden);
        Ok(())
    }

    #[test]
    fn the_veil_covers_every_tile_past_the_live_ones_and_none_well_inside() -> TestResult {
        let SceneSize { columns, rows } = SceneSize::LIVE;
        let live = Vec2::new(columns as f32, rows as f32) * 0.5;
        let mesh = veil(live);
        let corners = mesh
            .attribute(Mesh::ATTRIBUTE_POSITION)
            .and_then(|positions| positions.as_float3())
            .ok_or("corners")?;
        let Some(bevy::mesh::VertexAttributeValues::Float32x4(colours)) =
            mesh.attribute(Mesh::ATTRIBUTE_COLOR)
        else {
            return Err("colours".into());
        };
        let mut reach = Vec2::ZERO;
        for ([x, y, _], [.., alpha]) in corners.iter().zip(colours) {
            let at = Vec2::new(x.abs(), y.abs());
            reach = reach.max(at);
            let past = at.x >= live.x || at.y >= live.y;
            assert_eq!(*alpha, if past { DENSITY } else { 0. }, "{at}");
            assert!(at.x >= live.x - SOFT || at.y >= live.y - SOFT, "{at}");
        }
        let most = Vec2::new(SceneSize::MAX.columns as f32, SceneSize::MAX.rows as f32) * 0.5;
        assert!(reach.cmpge(most).all());
        Ok(())
    }
}
