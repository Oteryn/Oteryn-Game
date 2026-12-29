//! One physical map rectangle shared by rendering, picking and viewport-dependent zoom.
use super::{
    super::{
        local_art::{LocalArt, skin},
        owner::HostOwner,
    },
    WorldRegion,
};
use bevy::{
    camera::{ClearColorConfig, Viewport, visibility::RenderLayers},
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
pub(in crate::bevy_shell) struct WorldCamera;
#[derive(Component)]
pub(in crate::bevy_shell) struct WorldBackdrop;
#[derive(Resource, Default, Clone, Copy)]
pub(in crate::bevy_shell) struct WorldViewport {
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
pub(super) fn sidebar_texture(
    assets: &AssetServer,
    catalog: Option<&crate::bevy_shell::ui::OptionalArt>,
) -> Option<Handle<Image>> {
    const PATH: &str = "images/game/sidebar/widget-frame.png";
    catalog
        .filter(|art| art.contains(PATH))
        .map(|_| assets.load(PATH))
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
pub(in crate::bevy_shell) fn setup(
    mut commands: Commands,
    assets: Res<AssetServer>,
    catalog: Option<Res<crate::bevy_shell::ui::OptionalArt>>,
    local: Option<Res<LocalArt>>,
    columns: Query<Entity, With<super::hud_panes::Column>>,
) {
    // Reuse only the interior of the supplied sidebar skin, excluding the title and bevel.
    let texture = panel_texture(&assets, catalog.as_deref(), local.as_deref());
    let tile = Some(Rect::new(4., 19., 100., 111.));
    if let Some(texture) = &texture {
        for entity in &columns {
            commands.entity(entity).try_insert(ImageNode {
                image: texture.clone(),
                rect: tile,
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
        // The grey client background shows around the map.
        texture.map_or_else(
            || Sprite::from_color(Color::srgb_u8(70, 70, 70), Vec2::ZERO),
            |texture| Sprite {
                image: texture,
                rect: tile,
                image_mode: bevy::sprite::SpriteImageMode::Tiled {
                    tile_x: true,
                    tile_y: true,
                    stretch_value: 1.,
                },
                custom_size: Some(Vec2::ZERO),
                ..default()
            },
        ),
        Transform::from_xyz(0., 0., -10.),
        Visibility::Hidden,
        WorldBackdrop,
        RenderLayers::layer(1),
    ));
}
pub(in crate::bevy_shell) fn project(
    owner: NonSend<HostOwner>,
    nodes: Query<(&ComputedNode, &UiGlobalTransform), With<WorldRegion>>,
    regions: Res<super::GameRegions>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut viewport: ResMut<WorldViewport>,
    mut cameras: Query<&mut Camera, With<WorldCamera>>,
    mut backdrops: Query<(&mut Sprite, &mut Visibility), With<WorldBackdrop>>,
) {
    let (Ok(window), Ok(mut camera)) = (windows.single(), cameras.single_mut()) else {
        return;
    };
    if owner.play.is_none() {
        for (_, mut visibility) in &mut backdrops {
            *visibility = Visibility::Hidden;
        }
        camera.is_active = true;
        camera.viewport = None;
        *viewport = WorldViewport::default();
        return;
    }
    let Ok((node, transform)) = nodes.get(regions.world) else {
        return;
    };
    let start = (transform.translation - node.size() * 0.5)
        .round()
        .max(Vec2::ZERO)
        .as_uvec2();
    let end = (transform.translation + node.size() * 0.5)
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
            let fitted = (Vec2::new(15., 11.) * (size.x as f32 / 15.).min(size.y as f32 / 11.))
                .floor()
                .as_uvec2()
                .min(size);
            (start + (size - fitted) / 2, fitted)
        }
        ViewMode::Full => (
            UVec2::ZERO,
            UVec2::new(window.physical_width(), window.physical_height()),
        ),
    };
    for (mut sprite, mut visibility) in &mut backdrops {
        let next = Some(size.as_vec2() / window.scale_factor());
        if sprite.custom_size != next {
            sprite.custom_size = next;
        }
        let visible = if size.min_element() > 0 {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
        if *visibility != visible {
            *visibility = visible;
        }
    }
    if size.x == 0 || size.y == 0 {
        camera.is_active = false;
        camera.viewport = None;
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
        let mut owner = HostOwner::new(None)?;
        let (link, _, _) = crate::play::play_channel();
        owner.play = Some(ActivePlay {
            link,
            view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        });
        owner.phase = Phase::Playing;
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
}
