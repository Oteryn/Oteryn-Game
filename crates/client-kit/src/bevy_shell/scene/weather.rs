//! Fog, clouds, rain, snow and sand over the map, drawn by a shader of our own. They lie on the
//! picture of the map: names and texts stay clear, and the sprites keep their colours.
use super::picture::{self, Picture};
use super::*;
use bevy::{
    asset::{AssetPath, embedded_asset, embedded_path, io::embedded::EmbeddedAssetRegistry},
    camera::visibility::NoFrustumCulling,
    render::render_resource::{AsBindGroup, ShaderType},
    shader::ShaderRef,
    sprite_render::{AlphaMode2d, Material2d, Material2dPlugin},
    transform::TransformSystems,
};
use oteryn_client_ui::world_weather::Sky;
use oteryn_renderer::{TileCoord, TileView};

/// Over every quad of the map and under the outline of the lit thing.
const DEPTH: f32 = 800.;
/// The weather repeats after so many tiles: far from the corner of the world the numbers would
/// be too large for the shader. Must agree with weather.wgsl.
const REPEAT: i32 = 256;
/// So many tiles around the view may slide into it while the camera trails a step.
const MARGIN: i32 = 2;
/// The strength changes by this much in a second.
const GATHER: f32 = 0.5;

/// What the shader reads.
#[derive(ShaderType, Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    /// The tile at the top left corner, then the size of the map; in tiles.
    pub place: Vec4,
    /// The sky, its strength from 0 to 1, seconds.
    pub state: Vec4,
    /// The light of the world without lamps.
    pub ambient: Vec4,
    /// The place of the first bit of `dry`, in the same tiles as `place`.
    pub roofs: Vec4,
    /// A set bit keeps the weather off a tile under a roof: a number holds a row of 32 tiles.
    pub dry: [UVec4; 4],
}

#[derive(Asset, AsBindGroup, TypePath, Clone, Debug, Default)]
pub struct WeatherMaterial {
    #[uniform(0)]
    pub look: Look,
}

pub(in crate::bevy_shell) fn shader_path() -> AssetPath<'static> {
    AssetPath::from_path_buf(embedded_path!("weather.wgsl")).with_source("embedded")
}

impl Material2d for WeatherMaterial {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Path(shader_path())
    }

    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }
}

#[derive(Component)]
pub struct Weather;

pub fn install(app: &mut App) {
    // A test without a window has no meshes.
    if !app.world().contains_resource::<EmbeddedAssetRegistry>()
        || !app.world().contains_resource::<Assets<Mesh>>()
    {
        return;
    }
    embedded_asset!(app, "weather.wgsl");
    app.add_plugins(Material2dPlugin::<WeatherMaterial>::default());
    systems(app);
}

pub fn systems(app: &mut App) {
    app.add_systems(Startup, setup).add_systems(
        PostUpdate,
        project
            .before(bevy::asset::AssetEventSystems)
            .before(TransformSystems::Propagate),
    );
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<WeatherMaterial>>,
) {
    commands.spawn((
        Weather,
        Mesh2d(meshes.add(Rectangle::new(1., 1.))),
        MeshMaterial2d(materials.add(WeatherMaterial::default())),
        Transform::from_xyz(0., 0., DEPTH),
        Visibility::Hidden,
        RenderLayers::layer(picture::LAYER),
        NoFrustumCulling,
    ));
}

/// Must agree with weather.wgsl.
const fn number(sky: Sky) -> f32 {
    match sky {
        Sky::Clouds => 1.,
        Sky::Rain => 2.,
        Sky::Storm => 3.,
        Sky::Fog => 4.,
        Sky::Snow => 5.,
        Sky::Blizzard => 6.,
        Sky::Sandstorm => 7.,
    }
}

/// The place in the world under the top left corner of the map, which slides with a step.
fn corner(view: &TileView, (x, y, _): (i32, i32, i16), camera: [f32; 2]) -> Vec2 {
    // A tile near the player, at which the weather starts again.
    let start = TileCoord::new(x - x.rem_euclid(REPEAT), y - y.rem_euclid(REPEAT));
    let at = Vec2::from(view.tile_to_screen(start)) + Vec2::from(camera);
    -at / view.tile_px().max(1) as f32
}

/// The place of the first tile that [`dry`] knows. It does not slide with a step.
fn roof_corner(view: &TileView, center: (i32, i32, i16)) -> Vec2 {
    corner(view, center, [0.; 2]) - Vec2::splat(MARGIN as f32)
}

/// The tiles under a roof as bits for the shader.
fn dry(view: &TileView, sheltered: &[TileCoord]) -> [UVec4; 4] {
    let mut rows = [UVec4::ZERO; 4];
    let origin = view.origin();
    for tile in sheltered {
        let column = tile.x.saturating_sub(origin.x).saturating_add(MARGIN);
        let row = tile.y.saturating_sub(origin.y).saturating_add(MARGIN);
        if (0..32).contains(&column) && (0..16).contains(&row) {
            let row = row as usize;
            rows[row / 4][row % 4] |= 1_u32 << column;
        }
    }
    rows
}

/// The sky on the screen. Another one waits until this one is gone.
#[derive(Default)]
struct Shown {
    sky: Option<Sky>,
    strength: f32,
}

impl Shown {
    fn follow(&mut self, wanted: Option<(Sky, u8)>, seconds: f32) {
        let target = match wanted {
            Some((sky, intensity)) if self.sky.is_none_or(|shown| shown == sky) => {
                self.sky = Some(sky);
                f32::from(intensity) / 3.
            }
            _ => 0.,
        };
        let step = GATHER * seconds;
        self.strength += (target - self.strength).clamp(-step, step);
        if target == 0. && self.strength <= 0. {
            self.sky = None;
        }
    }
}

/// `OTERYN_WEATHER=3,5,6` shows these kinds of the wire in turn, to look at a changed shader.
#[cfg(feature = "live-ui")]
fn chosen(seconds: f64) -> Option<(Sky, u8)> {
    use std::sync::OnceLock;
    static KINDS: OnceLock<Vec<u8>> = OnceLock::new();
    let kinds = KINDS.get_or_init(|| {
        let text = std::env::var("OTERYN_WEATHER").unwrap_or_default();
        text.split(',')
            .filter_map(|kind| kind.trim().parse().ok())
            .collect()
    });
    let turn = (seconds / 10.) as usize;
    let kind = *kinds.get(turn.checked_rem(kinds.len())?)?;
    oteryn_client_ui::world_weather::of_kind(kind).map(|sky| (sky, 2))
}
#[cfg(not(feature = "live-ui"))]
const fn chosen(_: f64) -> Option<(Sky, u8)> {
    None
}

type Sheet = (
    &'static mut Transform,
    &'static mut Visibility,
    &'static MeshMaterial2d<WeatherMaterial>,
);

fn project(
    owner: NonSend<HostOwner>,
    time: Res<Time>,
    map: Query<&Transform, (With<Picture>, Without<Weather>)>,
    mut materials: ResMut<Assets<WeatherMaterial>>,
    mut sheets: Query<Sheet, With<Weather>>,
    mut shown: Local<Shown>,
) {
    let Ok((mut at, mut visibility, material)) = sheets.single_mut() else {
        return;
    };
    let play = owner.play.as_ref();
    let wanted = play.and_then(|play| chosen(time.elapsed_secs_f64()).or_else(|| play.view.sky()));
    if play.is_none() {
        *shown = Shown::default();
    }
    shown.follow(wanted, time.delta_secs());
    let (Some(play), Some(sky), Ok(map)) = (play, shown.sky, map.single()) else {
        visibility.set_if_neq(Visibility::Hidden);
        return;
    };
    visibility.set_if_neq(Visibility::Visible);
    let scene = play.view.scene();
    let view = scene.view();
    let (width, height) = view.viewport_px();
    // No weather in the fog: the live tiles lie in the middle of the map.
    let (across, down) = scene.shown_px();
    let live = Vec3::new(
        width as f32 / across.max(1) as f32,
        height as f32 / down.max(1) as f32,
        1.,
    );
    at.set_if_neq(
        Transform::from_translation(map.translation.truncate().extend(DEPTH))
            .with_scale(map.scale * live),
    );
    let size = Vec2::new(width as f32, height as f32) / view.tile_px().max(1) as f32;
    let camera = play.view.drawn_camera().unwrap_or_default();
    let [r, g, b] = scene
        .sprites()
        .lighting
        .ambient
        .map(|channel| f32::from(channel) / 255.);
    let look = Look {
        place: corner(view, play.view.map_center(), camera)
            .extend(size.x)
            .extend(size.y),
        state: Vec4::new(number(sky), shown.strength, time.elapsed_secs_wrapped(), 0.),
        ambient: Vec4::new(r, g, b, 1.),
        roofs: roof_corner(view, play.view.map_center())
            .extend(0.)
            .extend(0.),
        dry: dry(view, &scene.sheltered_tiles(MARGIN)),
    };
    if let Some(mut material) = materials.get_mut(&material.0) {
        material.look = look;
    }
}

#[cfg(test)]
mod tests;
