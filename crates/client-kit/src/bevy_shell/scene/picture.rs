//! The map as one picture. Like the frame buffer of OTClient it is composed at the size of the
//! sprites, one texel to a pixel, and then scaled to the view with smoothing.
use super::*;
use crate::scene::SceneSize;
use bevy::camera::{RenderTarget, ScalingMode};
use bevy::image::ImageSampler;

/// The side of a tile in its sprite.
const SPRITE_PX: u32 = 32;
/// Only the camera of the picture sees this layer.
pub const LAYER: usize = 3;

/// Present while the client composes the map as a picture.
#[derive(Resource)]
pub struct MapPicture;

#[derive(Component)]
pub(super) struct PictureCamera;

#[derive(Component)]
pub(super) struct Picture;

pub fn install(app: &mut App) {
    app.insert_resource(MapPicture)
        .add_systems(Startup, setup)
        .add_systems(Update, (place, follow_zoom).after(super::project));
}

fn setup(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
) {
    let mut image = Image::new_target_texture(
        SceneSize::LIVE.columns * SPRITE_PX,
        SceneSize::LIVE.rows * SPRITE_PX,
        TextureFormat::Rgba8UnormSrgb,
        None,
    );
    image.sampler = ImageSampler::linear();
    let image = images.add(image);
    commands.spawn((
        Camera2d,
        Camera {
            // Before the minimap (-1) and the window.
            order: -2,
            is_active: false,
            ..default()
        },
        RenderTarget::Image(image.clone().into()),
        RenderLayers::layer(LAYER),
        PictureCamera,
    ));
    commands.spawn((
        // Not a sprite: beside the tiled sprite of the background Bevy did not draw it (seen live
        // on Direct3D 12). The rectangle is scaled to the size of the view.
        Mesh2d(meshes.add(Rectangle::new(1., 1.))),
        MeshMaterial2d(materials.add(ColorMaterial::from(image))),
        // Over the client background, under names, bars and texts.
        Transform::from_xyz(0., 0., -1.),
        Visibility::Hidden,
        RenderLayers::layer(1),
        Picture,
    ));
}

/// The camera takes in exactly the map with its fog, and the picture covers the same place.
fn place(
    owner: NonSend<HostOwner>,
    window: Query<&Window, With<PrimaryWindow>>,
    viewport: Res<WorldViewport>,
    mut camera: Query<(&mut Camera, &mut Projection, &mut Transform), With<PictureCamera>>,
    mut picture: Query<(&mut Visibility, &mut Transform), PictureOnly>,
) {
    let (Ok((mut camera, mut projection, mut eye)), Ok((mut visibility, mut at))) =
        (camera.single_mut(), picture.single_mut())
    else {
        return;
    };
    let shown = match (&owner.play, window.single()) {
        (Some(play), Ok(window)) if viewport.size.min_element() > 0 => {
            let fogged = play.view.scene().fogged();
            let scene = UVec2::from(play.view.scene().shown_px());
            let size = viewport.size.as_vec2();
            let centre = viewport.scene_offset(scene) + (scene.as_vec2() - size) * 0.5;
            let ambient = play.view.scene().sprites().lighting.ambient;
            let void = if fogged {
                fog::mist(ambient)
            } else {
                super::void_colour(play.view.floor(), ambient)
            };
            Some((scene.as_vec2(), centre, window.scale_factor(), void))
        }
        _ => None,
    };
    if camera.is_active != shown.is_some() {
        camera.is_active = shown.is_some();
    }
    visibility.set_if_neq(if shown.is_some() {
        Visibility::Visible
    } else {
        Visibility::Hidden
    });
    let Some((scene, centre, scale, void)) = shown else {
        return;
    };
    if !matches!(camera.clear_color, ClearColorConfig::Custom(old) if old == void) {
        camera.clear_color = ClearColorConfig::Custom(void);
    }
    let extent = scene / scale;
    let centre = Vec2::new(centre.x, -centre.y) / scale;
    if at.scale.truncate() != extent {
        at.scale = extent.extend(1.);
        *projection = Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::Fixed {
                width: extent.x,
                height: extent.y,
            },
            ..OrthographicProjection::default_2d()
        });
    }
    for transform in [&mut eye, &mut at] {
        let next = centre.extend(transform.translation.z);
        if transform.translation != next {
            transform.translation = next;
        }
    }
}

/// Keeps one texel to a pixel of the sprites when the map shows more or fewer tiles.
fn follow_zoom(
    owner: NonSend<HostOwner>,
    picture: Query<&MeshMaterial2d<ColorMaterial>, With<Picture>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
) {
    let (Some(play), Ok(material)) = (&owner.play, picture.single()) else {
        return;
    };
    let SceneSize { columns, rows } = play.view.scene().size();
    let size = UVec2::new(columns, rows) * SPRITE_PX;
    let Some(image) = materials
        .get(&material.0)
        .and_then(|material| material.texture.clone())
        .filter(|image| images.get(image).is_some_and(|image| image.size() != size))
    else {
        return;
    };
    if let Some(mut image) = images.get_mut(&image) {
        image.resize(Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        });
    }
    // The material holds the old texture until it is prepared again.
    if let Some(material) = materials.get_mut(&material.0) {
        material.into_inner();
    }
}

/// The picture, and never the camera, whose place is changed in the same system.
type PictureOnly = (With<Picture>, Without<PictureCamera>);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::{PlayView, play_channel};
    use bevy::image::ImageFilterMode;
    use oteryn_renderer::TileCoord;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn the_map_is_composed_at_sprite_size_and_scaled_with_smoothing() -> TestResult {
        let (link, _commands, _events) = play_channel();
        link.use_shared_frontend();
        let mut view = PlayView::new(TileCoord::new(100, 100), 7, &[])?;
        view.use_shared_frontend();
        let (width, height) = view.scene().view().viewport_px();
        let mut host = HostOwner::new(None)?;
        host.play = Some(super::super::super::owner::ActivePlay { view, link });
        let mut app = App::new();
        app.insert_non_send(host)
            .init_resource::<SceneCache>()
            .init_resource::<Time>()
            .init_resource::<Assets<Image>>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<ColorMaterial>>()
            // The map is not in the middle of its panel to the pixel.
            .insert_resource(WorldViewport {
                origin: UVec2::new(30, 20),
                size: UVec2::new(width + 25, height + 10),
            })
            .add_systems(Update, super::super::project);
        install(&mut app);
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        app.update();

        let world = app.world_mut();
        let (camera, projection, eye) = world
            .query_filtered::<(&Camera, &Projection, &Transform), With<PictureCamera>>()
            .single(world)?;
        assert!(camera.is_active);
        let Projection::Orthographic(projection) = projection else {
            return Err("the picture has no flat projection".into());
        };
        let eye = eye.translation.truncate();
        let ScalingMode::Fixed {
            width: seen_width,
            height: seen_height,
        } = projection.scaling_mode
        else {
            return Err("the camera follows the size of its target".into());
        };
        let extent = Vec2::new(width as f32, height as f32);
        assert_eq!(Vec2::new(seen_width, seen_height), extent);

        // The picture lies where the camera looks, which is where the map is.
        let (mesh, material, visibility, at, sprite) = world
            .query_filtered::<(
                &Mesh2d,
                &MeshMaterial2d<ColorMaterial>,
                &Visibility,
                &Transform,
                Has<Sprite>,
            ), With<Picture>>()
            .single(world)?;
        assert!(!sprite, "a sprite is not drawn beside the tiled background");
        assert_eq!(*visibility, Visibility::Visible);
        assert_eq!(at.scale, extent.extend(1.));
        assert_eq!(at.translation.truncate(), eye);
        assert_eq!(eye, Vec2::new(-0.5, 0.));
        let (mesh, material) = (mesh.0.clone(), material.0.clone());
        let corners = world
            .resource::<Assets<Mesh>>()
            .get(&mesh)
            .and_then(|mesh| mesh.attribute(Mesh::ATTRIBUTE_POSITION)?.as_float3())
            .ok_or("the rectangle")?;
        assert!(
            corners.len() == 4
                && corners
                    .iter()
                    .all(|[x, y, _]| x.abs() == 0.5 && y.abs() == 0.5)
        );
        let picture = world
            .resource::<Assets<ColorMaterial>>()
            .get(&material)
            .and_then(|material| material.texture.clone())
            .ok_or("the texture of the map")?;
        let target = world
            .query_filtered::<&RenderTarget, With<PictureCamera>>()
            .single(world)?;
        assert_eq!(target.as_image(), Some(&picture));
        let image = world
            .resource::<Assets<Image>>()
            .get(&picture)
            .ok_or("the picture")?;
        assert_eq!(image.size(), UVec2::new(15 * 32, 11 * 32));
        assert!(matches!(
            &image.sampler,
            ImageSampler::Descriptor(sampler)
                if matches!(sampler.mag_filter, ImageFilterMode::Linear)
        ));

        // The map is on the picture; what is drawn after it is not.
        let (tiles, map) = {
            let host = world.non_send::<HostOwner>();
            let scene = host.play.as_ref().ok_or("play")?.view.scene();
            (scene.tiles().instances().len(), scene.map_quads())
        };
        assert!(map > 0);
        let limit = (tiles + map) as f32 * 0.001 - 0.0005;
        let cache = world.resource::<SceneCache>();
        let meshes = world.resource::<Assets<Mesh>>();
        let on_picture = cache.smooth.quads(meshes, LAYER);
        assert!(!on_picture.is_empty(), "the player");
        assert!(on_picture.iter().all(|quad| quad.centre.z < limit));
        let on_window = cache.smooth.quads(meshes, 1);
        assert!(on_window.iter().all(|quad| quad.centre.z > limit));
        // Without a lamp in sight too, and with the sea behind the map.
        assert_eq!(world.query::<&Sprite>().iter(world).count(), 0);
        let camera = world
            .query_filtered::<&Camera, With<PictureCamera>>()
            .single(world)?;
        let sea = super::super::void_colour(7, [255; 3]);
        assert!(matches!(camera.clear_color, ClearColorConfig::Custom(void) if void == sea));

        world.non_send_mut::<HostOwner>().play = None;
        app.update();
        let world = app.world_mut();
        let camera = world
            .query_filtered::<&Camera, With<PictureCamera>>()
            .single(world)?;
        assert!(!camera.is_active);
        Ok(())
    }
}
