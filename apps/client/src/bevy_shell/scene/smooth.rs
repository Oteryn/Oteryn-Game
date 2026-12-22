//! Bounded 8-pixel light sampling with GPU interpolation, batched by camera layer.
use super::*;
use bevy::{ecs::system::SystemParam, mesh::PrimitiveTopology};
use oteryn_renderer::lighting::SceneLighting;

#[derive(SystemParam)]
pub(in crate::bevy_shell) struct MeshAssets<'w> {
    meshes: ResMut<'w, Assets<Mesh>>,
    materials: ResMut<'w, Assets<ColorMaterial>>,
}
#[derive(Default)]
pub(super) struct Cache {
    batches: Vec<(Entity, Handle<Mesh>)>,
    material: Option<Handle<ColorMaterial>>,
}
impl Cache {
    pub fn hide(&self, commands: &mut Commands) {
        for (entity, _) in &self.batches {
            commands.entity(*entity).insert(Visibility::Hidden);
        }
    }

    pub fn draw(
        &mut self,
        commands: &mut Commands,
        assets: &mut MeshAssets,
        image: &Handle<Image>,
        batches: [Vertices; 2],
    ) {
        let (meshes, materials) = (&mut assets.meshes, &mut assets.materials);
        let material = self.material.get_or_insert_with(|| {
            materials.add(ColorMaterial {
                texture: Some(image.clone()),
                alpha_mode: bevy::sprite_render::AlphaMode2d::Blend,
                ..default()
            })
        });
        // Bevy binds the texture when it prepares the material, not when the atlas image
        // changes. An atlas of a new size is a new GPU texture, so the material is prepared
        // again on every lit frame, like the meshes, and after the image (see `install`).
        if let Some(mut material) = materials.get_mut(&*material) {
            material.texture = Some(image.clone());
        }
        for (index, vertices) in batches.into_iter().enumerate() {
            let mesh = vertices.mesh();
            if let Some((entity, handle)) = self.batches.get(index) {
                if let Some(mut existing) = meshes.get_mut(handle) {
                    *existing = mesh;
                }
                commands.entity(*entity).insert(Visibility::Visible);
            } else {
                let handle = meshes.add(mesh);
                let entity = commands
                    .spawn((
                        Mesh2d(handle.clone()),
                        MeshMaterial2d(material.clone()),
                        Transform::default(),
                        RenderLayers::layer(index + 1),
                        // Geometry is clipped to its camera viewport before upload.
                        bevy::camera::visibility::NoFrustumCulling,
                    ))
                    .id();
                self.batches.push((entity, handle));
            }
        }
    }
}

/// Bevy prepares the image and the material that binds it in no fixed order, so a grown atlas
/// could show its old texture for one frame. The empty system puts the image first.
pub(in crate::bevy_shell) fn install(app: &mut App) {
    use bevy::render::{
        Render, RenderApp, erased_render_asset::prepare_erased_assets,
        render_asset::prepare_assets, texture::GpuImage,
    };
    if let Some(render) = app.get_sub_app_mut(RenderApp) {
        render.add_systems(
            Render,
            (|| {})
                .after(prepare_assets::<GpuImage>)
                .before(prepare_erased_assets::<MeshMaterial2d<ColorMaterial>>),
        );
    }
}

#[derive(Default)]
pub(super) struct Vertices {
    positions: Vec<[f32; 3]>,
    uv: Vec<[f32; 2]>,
    colors: Vec<[f32; 4]>,
    indices: Vec<u32>,
}
impl Vertices {
    /// `light_scroll` is the scroll of the world coordinates that the lights use, also for a
    /// quad which itself does not scroll. `None` leaves the quad unlit.
    pub fn push(
        &mut self,
        lighting: &SceneLighting,
        quad: &QuadInstance,
        index: usize,
        layer: QuadLayer,
        projection: (&Sprite, Transform, QuadViewport),
        light_scroll: Option<Vec2>,
    ) {
        let (sprite, transform, viewport) = projection;
        let origin = Vec2::from(quad.position) + viewport.scroll;
        let start = origin.max(Vec2::ZERO);
        let end = (origin + Vec2::from(quad.size)).min(viewport.clip_size);
        let size = end - start;
        let columns = (size.x / 8.).ceil() as usize;
        let rows = (size.y / 8.).ceil() as usize;
        // Crop UVs with screen geometry; constant palette UVs stay constant.
        let uv_start = Vec2::from_slice(&quad.uv[..2]);
        let uv_size = Vec2::new(quad.uv[2] - quad.uv[0], quad.uv[3] - quad.uv[1]);
        let base = self.positions.len() as u32;
        for row in 0..=rows {
            for column in 0..=columns {
                let fraction = Vec2::new(column as f32 / columns as f32, row as f32 / rows as f32);
                let drawn = start + size * fraction;
                let unscrolled = drawn - viewport.scroll;
                let local = (fraction - Vec2::splat(0.5)) * size / viewport.scale;
                self.positions.push(
                    transform
                        .transform_point(Vec3::new(local.x, -local.y, 0.))
                        .to_array(),
                );
                self.uv.push(
                    (uv_start
                        + uv_size * (unscrolled - Vec2::from(quad.position))
                            / Vec2::from(quad.size))
                    .to_array(),
                );
                let mut tint = light_scroll.map_or([1.; 4], |scroll| {
                    lighting.quad_tint_at(quad, index, layer, (drawn - scroll).to_array())
                });
                tint[3] = sprite.color.alpha();
                self.colors.push(tint);
            }
        }
        let stride = (columns + 1) as u32;
        for row in 0..rows {
            for column in 0..columns {
                let top = base + (row * (columns + 1) + column) as u32;
                self.indices.extend([
                    top,
                    top + stride,
                    top + 1,
                    top + 1,
                    top + stride,
                    top + stride + 1,
                ]);
            }
        }
    }

    fn mesh(self) -> Mesh {
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uv)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.colors)
        .with_inserted_indices(bevy::mesh::Indices::U32(self.indices))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_renderer::lighting::PointLight;

    #[test]
    fn scrolled_smooth_mesh_crops_uvs_and_samples_light_in_world_coordinates()
    -> Result<(), Box<dyn std::error::Error>> {
        let quad = QuadInstance {
            position: [-8., 0.],
            size: [32.; 2],
            uv: [0., 0., 1., 1.],
        };
        let viewport = QuadViewport {
            scale: 1.,
            size: Vec2::splat(64.),
            offset: Vec2::ZERO,
            clip_size: Vec2::splat(32.),
            scroll: Vec2::new(16., -8.),
        };
        let lighting = SceneLighting {
            ambient: [0; 3],
            sources: vec![PointLight {
                position: [0., 16.],
                radius: 64.,
                color: [255; 3],
            }],
            ..default()
        };
        let atlas = AtlasImage::new(32, 1, 1, vec![255; 32 * 32 * 4])?;
        let (sprite, transform) =
            project_quad(&quad, [1.; 4], 0, &Handle::default(), &atlas, viewport)
                .ok_or("visible quad")?;
        let mut vertices = Vertices::default();
        vertices.push(
            &lighting,
            &quad,
            0,
            QuadLayer::Overlay,
            (&sprite, transform, viewport),
            Some(viewport.scroll),
        );
        assert_eq!(vertices.positions.len(), 16);
        assert_eq!(vertices.uv.first(), Some(&[0., 0.25]));
        assert_eq!(vertices.uv.last(), Some(&[0.75, 1.]));
        for (position, color) in vertices.positions.iter().zip(&vertices.colors) {
            let screen = Vec2::new(position[0] + 32., 32. - position[1]);
            assert!((8. ..=32.).contains(&screen.x));
            assert!((0. ..=24.).contains(&screen.y));
            assert_eq!(
                *color,
                lighting.quad_tint_at(
                    &quad,
                    0,
                    QuadLayer::Overlay,
                    (screen - viewport.scroll).to_array(),
                )
            );
        }
        Ok(())
    }

    #[test]
    fn clipped_world_mesh_interpolates_light_and_preserves_uv_order_and_fade()
    -> Result<(), Box<dyn std::error::Error>> {
        let quad = QuadInstance {
            position: [-8., 0.],
            size: [32.; 2],
            uv: [0., 0., 1., 1.],
        };
        let lighting = SceneLighting {
            ambient: [0; 3],
            sources: vec![PointLight {
                position: [0., 16.],
                radius: 64.,
                color: [255; 3],
            }],
            opacity: vec![(0..1, 50)],
            ..default()
        };
        let viewport = QuadViewport {
            scale: 2.,
            size: Vec2::splat(64.),
            offset: Vec2::splat(8.),
            clip_size: Vec2::splat(32.),
            scroll: Vec2::ZERO,
        };
        let atlas = AtlasImage::new(32, 1, 1, vec![255; 32 * 32 * 4])?;
        let (sprite, transform) = project_quad(
            &quad,
            lighting.quad_tint(&quad, 0, QuadLayer::Overlay),
            7,
            &Handle::default(),
            &atlas,
            viewport,
        )
        .ok_or("visible quad")?;
        let mut vertices = Vertices::default();
        vertices.push(
            &lighting,
            &quad,
            0,
            QuadLayer::Overlay,
            (&sprite, transform, viewport),
            Some(viewport.scroll),
        );
        assert_eq!(vertices.positions.len(), 4 * 5);
        assert_eq!(vertices.indices.len(), 3 * 4 * 6);
        assert!(
            vertices
                .colors
                .windows(2)
                .any(|pair| pair[0][0] != pair[1][0])
        );
        for ((position, uv), color) in vertices
            .positions
            .iter()
            .zip(&vertices.uv)
            .zip(&vertices.colors)
        {
            assert_eq!(position[2], 0.007);
            assert!((0.25..=1.).contains(&uv[0]));
            assert!((0. ..=1.).contains(&uv[1]));
            assert_eq!(color[3], 0.5);
            let screen = [position[0] * 2. + 24., 24. - position[1] * 2.];
            assert_eq!(
                *color,
                lighting.quad_tint_at(&quad, 0, QuadLayer::Overlay, screen)
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod reachability_tests {
    use super::*;
    use crate::play::{PlayView, Pushed, play_channel};
    use oteryn_renderer::TileCoord;
    use oteryn_session::{
        ActorPosition, EntityDetail, EntityKind, EntityRef, StepDirection, VisibleAppearance,
        WorldSpatialEntity,
    };

    #[test]
    fn received_creature_light_reaches_interpolated_bevy_mesh_and_clears_on_logout()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut view = PlayView::new(TileCoord::new(0, 0), 7, &[])?;
        view.apply_pushed(&Pushed {
            world_clock: Some(oteryn_session::world_clock::WorldClock {
                tibian_minute: 0,
                light_level: 0,
                light_color: 215,
            }),
            appearances: Some(vec![VisibleAppearance {
                entity: WorldSpatialEntity {
                    motion: None,
                    display_name: None,
                    kind: EntityKind::Player,
                    entity: EntityRef {
                        identity: [1; 16],
                        generation: 1,
                    },
                    position: ActorPosition {
                        x: 0,
                        y: 0,
                        floor: 7,
                    },
                    detail: EntityDetail::Actor {
                        direction: StepDirection::South,
                        appearance_ref: 1,
                        health_percent: 100,
                    },
                },
                look: None,
                light: Some((8, 215)),
                forge_stacks: None,
            }]),
            ..default()
        })?;
        let mut host = HostOwner::new(None)?;
        let (link, _, _) = play_channel();
        host.play = Some(super::super::super::owner::ActivePlay { view, link });
        let mut app = App::new();
        app.insert_non_send(host)
            .init_resource::<SceneCache>()
            .init_resource::<Time>()
            .init_resource::<Assets<Image>>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<ColorMaterial>>()
            .insert_resource(WorldViewport {
                origin: UVec2::ZERO,
                size: UVec2::new(640, 480),
            })
            .add_systems(Update, project);
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        app.update();
        let cache = &app.world().resource::<SceneCache>().smooth;
        assert_eq!(cache.batches.len(), 2);
        let entity = cache.batches[0].0;
        let handle = cache.batches[0].1.clone();
        let mesh = app
            .world()
            .resource::<Assets<Mesh>>()
            .get(&handle)
            .ok_or("world mesh")?;
        let Some(bevy::mesh::VertexAttributeValues::Float32x4(colors)) =
            mesh.attribute(Mesh::ATTRIBUTE_COLOR)
        else {
            return Err("missing interpolated vertex colors".into());
        };
        let Some(bevy::mesh::VertexAttributeValues::Float32x3(positions)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            return Err("missing world positions".into());
        };
        assert!(
            positions
                .windows(2)
                .zip(colors.windows(2))
                .any(|(p, c)| p[0][2] == p[1][2] && c[0][0] != c[1][0])
        );
        app.update();
        assert_eq!(
            app.world().resource::<SceneCache>().smooth.batches[0].0,
            entity
        );
        app.world_mut().non_send_mut::<HostOwner>().play = None;
        app.update();
        assert_eq!(
            app.world().get::<Visibility>(entity),
            Some(&Visibility::Hidden)
        );
        Ok(())
    }
}

#[cfg(test)]
mod atlas_growth_tests {
    use super::*;
    use crate::play::{PlayView, Pushed, play_channel};
    use bevy::{asset::AssetPlugin, ecs::message::Messages};
    use oteryn_renderer::TileCoord;
    use oteryn_session::{
        ActorPosition, EntityDetail, EntityDisplayName, EntityKind, EntityRef, StepDirection,
        VisibleAppearance, WorldSpatialEntity,
    };

    type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

    /// A new name appends glyph cells, so the drawn atlas becomes wider.
    fn push(app: &mut App, name: &str, light: Option<(u8, u8)>) -> TestResult {
        let mut host = app.world_mut().non_send_mut::<HostOwner>();
        host.play
            .as_mut()
            .ok_or("play")?
            .view
            .apply_pushed(&Pushed {
                world_clock: Some(oteryn_session::world_clock::WorldClock {
                    tibian_minute: 720,
                    light_level: 255,
                    light_color: 215,
                }),
                appearances: Some(vec![VisibleAppearance {
                    entity: WorldSpatialEntity {
                        motion: None,
                        display_name: Some(EntityDisplayName::new(name).map_err(|_| "name")?),
                        kind: EntityKind::Player,
                        entity: EntityRef {
                            identity: [1; 16],
                            generation: 1,
                        },
                        position: ActorPosition {
                            x: 0,
                            y: 0,
                            floor: 7,
                        },
                        detail: EntityDetail::Actor {
                            direction: StepDirection::South,
                            appearance_ref: 1,
                            health_percent: 100,
                        },
                    },
                    look: None,
                    light,
                    forge_stacks: None,
                }]),
                ..default()
            })?;
        Ok(())
    }

    fn fixture() -> TestResult<App> {
        let mut host = HostOwner::new(None)?;
        let (link, _, _) = play_channel();
        host.play = Some(super::super::super::owner::ActivePlay {
            view: PlayView::new(TileCoord::new(0, 0), 7, &[])?,
            link,
        });
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Mesh>()
            .init_asset::<ColorMaterial>()
            .insert_non_send(host)
            .init_resource::<SceneCache>()
            .insert_resource(WorldViewport {
                origin: UVec2::ZERO,
                size: UVec2::new(640, 480),
            })
            .add_systems(Update, project);
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        Ok(app)
    }

    /// Runs one frame. Bevy rebuilds a 2D material's texture binding only on this event.
    fn frame_rebuilds_material(app: &mut App) -> bool {
        app.update();
        app.world_mut()
            .resource_mut::<Messages<AssetEvent<ColorMaterial>>>()
            .drain()
            .any(|event| matches!(event, AssetEvent::Modified { .. }))
    }

    fn image_width(app: &App) -> TestResult<u32> {
        let cache = app.world().resource::<SceneCache>();
        let images = app.world().resource::<Assets<Image>>();
        let handle = cache.atlas_image().ok_or("atlas image")?;
        Ok(images.get(handle).ok_or("image")?.width())
    }

    #[test]
    fn a_grown_atlas_rebinds_the_lit_material_on_this_and_the_next_frame() -> TestResult {
        let mut app = fixture()?;
        push(&mut app, "A", Some((8, 215)))?;
        app.update();
        app.update();
        let width = image_width(&app)?;
        push(&mut app, "ABCDEF", Some((8, 215)))?;
        assert!(frame_rebuilds_material(&mut app));
        assert!(image_width(&app)? > width);
        // The atlas can also grow in a frame without light, so every lit frame binds again.
        assert!(frame_rebuilds_material(&mut app));
        Ok(())
    }

    #[test]
    fn an_atlas_grown_in_daylight_is_rebound_when_the_light_returns() -> TestResult {
        let mut app = fixture()?;
        push(&mut app, "A", Some((8, 215)))?;
        app.update();
        app.update();
        let width = image_width(&app)?;
        push(&mut app, "ABCDEF", None)?;
        frame_rebuilds_material(&mut app);
        frame_rebuilds_material(&mut app);
        assert!(image_width(&app)? > width);
        push(&mut app, "ABCDEF", Some((8, 215)))?;
        assert!(frame_rebuilds_material(&mut app));
        let cache = &app.world().resource::<SceneCache>();
        let material = cache.smooth.material.as_ref().ok_or("material")?;
        let materials = app.world().resource::<Assets<ColorMaterial>>();
        assert_eq!(
            materials.get(material).and_then(|m| m.texture.as_ref()),
            cache.atlas_image()
        );
        Ok(())
    }
}

#[cfg(test)]
mod preparation_order_tests {
    use super::*;
    use bevy::{
        ecs::schedule::{Schedule, ScheduleLabel, Schedules},
        render::{
            Render, RenderApp, erased_render_asset::prepare_erased_assets,
            render_asset::prepare_assets, texture::GpuImage,
        },
    };
    use std::any::TypeId;

    /// Whether the render schedule prepares images before materials when the two systems are
    /// added in the given order.
    fn image_first(image_added_first: bool) -> Result<bool, Box<dyn std::error::Error>> {
        fn type_of<M>(system: impl IntoSystem<(), (), M>) -> TypeId {
            IntoSystem::into_system(system).system_type()
        }
        let mut render = SubApp::new();
        render.update_schedule = Some(Render.intern());
        render.add_schedule(Schedule::new(Render));
        if image_added_first {
            render.add_systems(Render, prepare_assets::<GpuImage>);
        }
        render.add_systems(
            Render,
            prepare_erased_assets::<MeshMaterial2d<ColorMaterial>>,
        );
        if !image_added_first {
            render.add_systems(Render, prepare_assets::<GpuImage>);
        }
        let mut app = App::new();
        app.insert_sub_app(RenderApp, render);
        install(&mut app);
        let world = app.sub_app_mut(RenderApp).world_mut();
        let mut schedule = world
            .resource_mut::<Schedules>()
            .remove(Render)
            .ok_or("render schedule")?;
        schedule.initialize(world)?;
        let order: Vec<_> = schedule
            .systems()?
            .map(|(_, system)| system.system_type())
            .collect();
        let at = |wanted| order.iter().position(|system| *system == wanted);
        let image = at(type_of(prepare_assets::<GpuImage>)).ok_or("image system")?;
        let material = at(type_of(
            prepare_erased_assets::<MeshMaterial2d<ColorMaterial>>,
        ))
        .ok_or("material system")?;
        Ok(image < material)
    }

    #[test]
    fn a_grown_atlas_image_is_prepared_before_its_material()
    -> Result<(), Box<dyn std::error::Error>> {
        // Bevy picks some order for unrelated systems, so only one of these could hold by chance.
        assert!(image_first(true)?);
        assert!(image_first(false)?);
        Ok(())
    }
}
