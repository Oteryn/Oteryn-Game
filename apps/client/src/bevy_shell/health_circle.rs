//! Optional HP/MP circles projected from confirmed session vitals.
use super::{game_ui::viewport::WorldViewport, owner::HostOwner};
use bevy::{prelude::*, window::PrimaryWindow};

const SEGMENTS: usize = 64;

#[derive(Clone, PartialEq)]
struct CircleSegment {
    mana: bool,
    position: Vec2,
    length: f32,
    thickness: f32,
    colour: Color,
}

#[derive(Resource, Default)]
struct ArcLayer {
    drawn: Vec<CircleSegment>,
    /// The empty part of each arc, dimmed under the filled one.
    track: Vec<CircleSegment>,
    entity: Option<Entity>,
    image: Handle<Image>,
}

// Bake only changed readings. One transparent surface keeps HP and mana
// together through extraction, regardless of parallel sprite ordering.
fn raster(track: &[CircleSegment], lines: &[CircleSegment]) -> Image {
    use bevy::{
        asset::RenderAssetUsages,
        render::render_resource::{Extent3d, TextureDimension, TextureFormat},
    };
    let extent = track.iter().chain(lines).fold(Vec2::ZERO, |e, l| {
        e.max(l.position.abs() + Vec2::splat(l.thickness * 0.5 + 2.))
    });
    let half = extent.ceil().as_ivec2();
    let w = 2 * half.x;
    let h = 2 * half.y;
    let mut pixels = vec![0u8; (4 * w * h) as usize];
    for line in track.iter().chain(lines) {
        let c = line.position + half.as_vec2();
        let r = line.thickness * 0.5;
        let outer = r + 1.;
        let [red, green, blue, alpha] = line.colour.to_srgba().to_u8_array();
        for y in (c.y - outer).floor() as i32..=(c.y + outer).floor() as i32 {
            for x in (c.x - outer).floor() as i32..=(c.x + outer).floor() as i32 {
                let d = (Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - c).length();
                let a = (alpha as f32 * (outer - d).clamp(0., 1.)) as u8;
                let i = (4 * (y * w + x)) as usize;
                if a > pixels[i + 3] {
                    let k = if d > r - 0.7 { 0.35 } else { 1. };
                    pixels[i..i + 4].copy_from_slice(&[
                        (red as f32 * k) as u8,
                        (green as f32 * k) as u8,
                        (blue as f32 * k) as u8,
                        a,
                    ]);
                }
            }
        }
    }
    Image::new(
        Extent3d {
            width: w as u32,
            height: h as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        pixels,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    )
}

pub(super) fn install(app: &mut App) {
    app.init_resource::<WorldViewport>()
        .init_resource::<ArcLayer>()
        .add_systems(Update, project.after(super::scene::project));
}

fn fill(current: u32, maximum: u32) -> f32 {
    if maximum == 0 {
        0.
    } else {
        current.min(maximum) as f32 / maximum as f32
    }
}

pub(super) fn health_colour(current: u32, maximum: u32) -> Color {
    // OTClient floors the percentage before comparing these strict thresholds.
    let percent = if maximum == 0 {
        0
    } else {
        u64::from(current.min(maximum)) * 100 / u64::from(maximum)
    };
    let [r, g, b] = match percent {
        93.. => [0, 188, 0],
        61..=92 => [80, 161, 80],
        31..=60 => [161, 161, 0],
        9..=30 => [191, 10, 10],
        4..=8 => [145, 15, 15],
        _ => [133, 12, 12],
    };
    Color::srgb_u8(r, g, b)
}

#[derive(Component)]
struct ArcOverlay;

#[allow(clippy::too_many_arguments)] // The arc layer combines viewport, window scale, image and overlay state.
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    viewport: Res<WorldViewport>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut layer: ResMut<ArcLayer>,
    mut images: ResMut<Assets<Image>>,
    mut lines: Local<Vec<CircleSegment>>,
    mut track: Local<Vec<CircleSegment>>,
    mut shield_seen: Local<u32>,
    mut overlays: Query<&mut Node, With<ArcOverlay>>,
    ui_scale: Option<Res<UiScale>>,
) {
    let preferences = &owner.settings.preferences;
    let active = owner
        .play
        .as_ref()
        .filter(|_| preferences.health_circle && preferences.player_hud_enabled)
        .and_then(|play| play.link.actor_vitals().map(|vitals| (play, vitals)));
    lines.clear();
    track.clear();
    let mut anchor = Vec2::ZERO;
    let mut factor = 1.;
    if let Some((play, vitals)) = active {
        let scene = play.view.scene();
        let (width, height) = scene.view().viewport_px();
        let scene_size = UVec2::new(width, height);
        let size = if viewport.size.min_element() > 0 {
            viewport.size
        } else {
            scene_size
        };
        let offset = ((size.as_vec2() - scene_size.as_vec2()) * 0.5).floor();
        let center = Vec2::from(scene.health_circle_center()) + offset + viewport.origin.as_vec2();
        let scale = windows.single().map_or(1., Window::scale_factor);
        factor = scale * ui_scale.as_ref().map_or(1., |s| s.0);
        let ui_scale = ui_scale
            .as_ref()
            .map_or(preferences.interface_scale as f32 / 100., |s| s.0);
        let width = f32::from(preferences.arcs.width.unwrap_or(preferences.arcs.size)) * ui_scale;
        let height = f32::from(preferences.arcs.height.unwrap_or(preferences.arcs.size)) * ui_scale;
        let distance = preferences.arcs.distance as f32 * ui_scale;
        let stroke = preferences.arcs.stroke_px() * ui_scale;
        anchor = center;
        let step = std::f32::consts::FRAC_PI_2 / SEGMENTS as f32;
        let progress = (preferences.arcs.experience || preferences.arcs.skill)
            .then(|| play.link.skill_progress_panel());
        let xp = progress
            .as_ref()
            .and_then(|p| p.complete.as_ref())
            .map(|s| s.level_percent);
        let skill_index = usize::from(preferences.arcs.tracked_skill);
        let skill = progress
            .as_ref()
            .and_then(|p| p.snapshot.as_ref())
            .and_then(|s| s.skills.get(skill_index))
            .filter(|s| s.required != 0);
        let colours = [
            [0, 255, 204],
            [153, 0, 204],
            [204, 51, 153],
            [255, 127, 0],
            [105, 105, 105],
            [166, 42, 42],
            [102, 51, 0],
            [255, 255, 51],
        ];
        // The server sends what is left of the shield; the highest amount seen is its size.
        let shield = play.link.actor_live_state().shield_capacity();
        *shield_seen = shield.map_or(0, |left| left.max(*shield_seen));
        let [r, g, b] = colours.get(skill_index).copied().unwrap_or(colours[0]);
        for (mana, horizontal, enabled, current, maximum, side, inset, colour) in [
            (
                false,
                false,
                preferences.arcs.health,
                vitals.health,
                vitals.max_health,
                -1.,
                0.,
                health_colour(vitals.health, vitals.max_health),
            ),
            (
                true,
                false,
                preferences.arcs.mana,
                vitals.mana,
                vitals.max_mana,
                1.,
                0.,
                Color::srgb_u8(0, 70, 180),
            ),
            // The mana shield is a second arc inside the mana arc while it holds.
            (
                true,
                false,
                preferences.arcs.mana && shield.is_some(),
                shield.unwrap_or(0),
                *shield_seen,
                1.,
                stroke * 1.25,
                Color::srgb_u8(130, 90, 220),
            ),
            (
                false,
                true,
                preferences.arcs.experience,
                u32::from(xp.unwrap_or(0)),
                10000,
                -1.,
                0.,
                Color::srgb_u8(236, 255, 87),
            ),
            (
                false,
                true,
                preferences.arcs.skill,
                skill.map_or(0, |s| u32::from(s.percent)),
                10000,
                1.,
                0.,
                Color::srgb_u8(r, g, b),
            ),
        ] {
            if !enabled {
                continue;
            }
            let filled = fill(current, maximum) * SEGMENTS as f32;
            for index in 0..SEGMENTS {
                let portion = (filled - index as f32).clamp(0., 1.);
                let empty = portion == 0.;
                let portion = if empty { 1. } else { portion };
                // Fill from the bottom; the last segment preserves fractional vitals.
                let angle =
                    3. * std::f32::consts::FRAC_PI_4 - (index as f32 + portion * 0.5) * step;
                let (sin, cos) = angle.sin_cos();
                let (delta, tangent) = if horizontal {
                    (
                        Vec2::new(width * cos, side * (distance + height * sin)),
                        Vec2::new(-width * sin, -side * height * cos),
                    )
                } else {
                    (
                        Vec2::new(side * (distance + width * sin - inset), -height * cos),
                        Vec2::new(side * width * cos, -height * sin),
                    )
                };
                let opacity = f32::from(preferences.arcs.opacity) / 100.;
                let (list, colour) = if empty {
                    (
                        &mut *track,
                        Color::srgb_u8(40, 40, 40).with_alpha(opacity * 0.5),
                    )
                } else {
                    (&mut *lines, colour.with_alpha(opacity))
                };
                list.push(CircleSegment {
                    mana,
                    position: delta,
                    length: tangent.length() * step * portion,
                    thickness: stroke,
                    colour,
                });
            }
        }
    }
    if lines.is_empty() && track.is_empty() {
        if let Some(id) = layer.entity.take() {
            commands.entity(id).try_despawn();
        }
        layer.drawn.clear();
        layer.track.clear();
        layer.image = default();
        return;
    }
    if *lines != layer.drawn || *track != layer.track {
        let image = raster(&track, &lines);
        // The default handle resolves to Bevy's shared white image in
        // a real app. Never write into that asset on first use.
        if layer.entity.is_some()
            && let Some(mut existing) = images.get_mut(&layer.image)
        {
            *existing = image;
        } else {
            layer.image = images.add(image);
        }
        std::mem::swap(&mut layer.drawn, &mut *lines);
        std::mem::swap(&mut layer.track, &mut *track);
    }
    // Render through the UI camera so that sprite batching on the world
    // camera cannot swap the arc texture with the map backdrop.
    let Some(texture) = images.get(&layer.image) else {
        return;
    };
    let size = texture.size().as_vec2();
    let at = (anchor - size * 0.5).round() / factor;
    let placement = Node {
        position_type: PositionType::Absolute,
        left: px(at.x),
        top: px(at.y),
        width: px(size.x / factor),
        height: px(size.y / factor),
        ..default()
    };
    if let Some(mut old) = layer.entity.and_then(|id| overlays.get_mut(id).ok()) {
        old.set_if_neq(placement);
    } else {
        layer.entity = Some(
            commands
                .spawn((
                    ArcOverlay,
                    ImageNode::new(layer.image.clone()),
                    placement,
                    GlobalZIndex(2),
                    Pickable::IGNORE,
                ))
                .id(),
        );
    }
}
/// How many arc segments the overlay holds.
#[cfg(test)]
pub(super) fn drawn_segments(world: &World) -> usize {
    world.resource::<ArcLayer>().drawn.len()
}

#[cfg(test)]
#[path = "health_circle/batch14_live_arcs.rs"]
mod batch14_live_arcs;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bevy_shell::owner::{ActivePlay, HostOwner, Phase};
    use crate::play::{PlayView, play_channel};
    use oteryn_session::ActorVitals;

    fn segment_count(app: &mut App) -> usize {
        drawn_segments(app.world())
    }

    #[test]
    fn health_circle_fill() -> Result<(), Box<dyn std::error::Error>> {
        let mut app = App::new();
        app.init_resource::<Assets<Image>>();
        app.world_mut()
            .resource_mut::<Assets<Image>>()
            .insert(AssetId::default(), Image::default())?;
        let mut host = HostOwner::new(None)?;
        let (link, _commands, outbox) = play_channel();
        outbox.bevy_hud_fixture(
            &[],
            Some(ActorVitals {
                health: 25,
                max_health: 100,
                mana: 10,
                max_mana: 20,
                ..default()
            }),
        );
        host.phase = Phase::Playing;
        host.play = Some(ActivePlay {
            view: PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
            link,
        });
        app.insert_non_send(host);
        // OTClient shows both arcs from the start, at 35 percent opacity.
        install(&mut app);
        app.update();
        assert_eq!(segment_count(&mut app), 16 + 32);
        {
            let layer = app.world().resource::<ArcLayer>();
            assert_eq!(layer.track.len(), 48 + 32, "the empty part stays visible");
            assert!((layer.drawn[0].colour.alpha() - 0.35).abs() < 0.001);
            assert!((layer.track[0].colour.alpha() - 0.175).abs() < 0.001);
        }
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .settings
            .preferences
            .health_circle = false;
        app.update();
        assert_eq!(segment_count(&mut app), 0);
        assert!(app.world().resource::<ArcLayer>().track.is_empty());
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .settings
            .preferences
            .health_circle = true;
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .settings
            .preferences
            .arcs
            .opacity = 40;
        {
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            owner.settings.preferences.arcs.health = true;
            owner.settings.preferences.arcs.mana = true;
        }

        app.update();
        outbox.bevy_hud_skills_fixture()?;
        {
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            let options = &mut owner.settings.preferences.arcs;
            let mut value = serde_json::to_value(*options)?;
            value["experience"] = true.into();
            value["skill"] = true.into();
            value["tracked_skill"] = 3.into();
            *options = serde_json::from_value(value)?;
        }
        app.update();
        assert_eq!(segment_count(&mut app), 16 + 32 + 16 + 29);
        {
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            let mut value = serde_json::to_value(owner.settings.preferences.arcs)?;
            value["experience"] = false.into();
            value["skill"] = false.into();
            owner.settings.preferences.arcs = serde_json::from_value(value)?;
        }
        {
            let mut host = app.world_mut().non_send_mut::<HostOwner>();
            let arcs = &mut host.settings.preferences.arcs;
            arcs.health = false;
            arcs.mana = false;
            arcs.experience = true;
        }
        let xp_width = |app: &mut App| {
            let (left, right) = app
                .world()
                .resource::<ArcLayer>()
                .drawn
                .iter()
                .map(|t| t.position.x)
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(left, right), x| {
                    (left.min(x), right.max(x))
                });
            right - left
        };
        app.update();
        let original = xp_width(&mut app);
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .settings
            .preferences
            .arcs
            .width = Some(90);
        app.update();
        assert!(
            (xp_width(&mut app) / original - 1.5).abs() < 0.01,
            "Arc Width must resize the XP arc horizontally"
        );
        {
            let mut host = app.world_mut().non_send_mut::<HostOwner>();
            let arcs = &mut host.settings.preferences.arcs;
            arcs.experience = false;
            arcs.health = true;
            arcs.mana = true;
            arcs.width = None;
        }
        app.update();
        let mut lengths = [0.; 2];
        for segment in app.world().resource::<ArcLayer>().drawn.iter() {
            assert!((segment.colour.alpha() - 0.4).abs() < 0.001);
            lengths[usize::from(segment.mana)] += segment.length;
        }
        assert!((lengths[0] / lengths[1] - 0.5).abs() < 0.001);
        assert!(lengths[0] > 0.);
        for mana in [false, true] {
            {
                let mut owner = app.world_mut().non_send_mut::<HostOwner>();
                owner.settings.preferences.arcs.health = !mana;
                owner.settings.preferences.arcs.mana = mana;
            }
            app.update();
            assert!(
                app.world()
                    .resource::<ArcLayer>()
                    .drawn
                    .iter()
                    .all(|segment| segment.mana == mana)
            );
            assert!(segment_count(&mut app) > 0);
        }
        {
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            owner.settings.preferences.arcs.health = true;
            owner.settings.preferences.arcs.mana = true;
        }

        outbox.bevy_hud_fixture(
            &[],
            Some(ActorVitals {
                health: 100,
                max_health: 100,
                mana: 0,
                max_mana: 20,
                ..default()
            }),
        );
        app.update();
        let extent = |app: &mut App| {
            app.world().resource::<ArcLayer>().drawn.iter().fold(
                (Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY)),
                |(min, max), t| {
                    let point = t.position;
                    (min.min(point), max.max(point))
                },
            )
        };
        let (min, max) = extent(&mut app);
        let original = max - min;
        for (field, axis) in [("width", 0), ("height", 1)] {
            {
                let mut host = app.world_mut().non_send_mut::<HostOwner>();
                let mut saved = serde_json::to_value(host.settings.preferences.arcs)?;
                saved[field] = 90.into();
                host.settings.preferences.arcs = serde_json::from_value(saved)?;
            }
            app.update();
            let (min, max) = extent(&mut app);
            assert!(((max - min)[axis] / original[axis] - 1.5).abs() < 0.01);
            {
                let mut host = app.world_mut().non_send_mut::<HostOwner>();
                let mut saved = serde_json::to_value(host.settings.preferences.arcs)?;
                saved[field] = serde_json::Value::Null;
                host.settings.preferences.arcs = serde_json::from_value(saved)?;
            }
            app.update();
        }
        let mut full = 0.;
        for segment in app.world().resource::<ArcLayer>().drawn.iter() {
            assert!(!segment.mana);
            full += segment.length;
        }
        assert!((full / lengths[0] - 4.).abs() < 0.001);
        outbox.bevy_hud_fixture(
            &[],
            Some(ActorVitals {
                health: 1,
                max_health: 100,
                mana: 1,
                max_mana: 100,
                ..default()
            }),
        );
        app.update();
        assert_eq!(segment_count(&mut app), 2);
        let partial: f32 = app
            .world()
            .resource::<ArcLayer>()
            .drawn
            .iter()
            .map(|segment| segment.length)
            .sum();
        assert!((partial / full - 0.02).abs() < 0.001);
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .settings
            .preferences
            .health_circle = false;
        app.update();
        assert_eq!(segment_count(&mut app), 0);
        assert_eq!(fill(10, 0), 0.);
        assert_eq!(fill(200, 100), 1.);
        let (link, _commands, new_outbox) = play_channel();
        {
            let mut host = app.world_mut().non_send_mut::<HostOwner>();
            host.settings.preferences.health_circle = true;
            host.play.as_mut().ok_or("active play")?.link = link;
        }
        app.update();
        assert_eq!(segment_count(&mut app), 0);
        new_outbox.bevy_hud_fixture(
            &[],
            Some(ActorVitals {
                health: 100,
                max_health: 100,
                mana: 100,
                max_mana: 100,
                ..default()
            }),
        );
        app.update();
        assert_eq!(segment_count(&mut app), 128);
        let layer = app.world().resource::<ArcLayer>();
        let image = app
            .world()
            .resource::<Assets<Image>>()
            .get(&layer.image)
            .ok_or("arc image")?;
        assert_ne!(layer.image.id(), AssetId::default());
        let mut sides = [0; 2];
        for (i, pixel) in image
            .data
            .as_ref()
            .ok_or("pixels")?
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
        {
            if pixel[3] == 0 {
                continue;
            }
            let right = i % image.width() as usize >= image.width() as usize / 2;
            assert_eq!(pixel[2] > pixel[1], right);
            sides[usize::from(right)] += 1;
        }
        assert!(sides.iter().all(|n| *n > 0));
        app.world_mut().non_send_mut::<HostOwner>().play = None;
        app.update();
        assert_eq!(segment_count(&mut app), 0);
        Ok(())
    }

    #[test]
    fn health_circle_colour_thresholds() {
        for (percent, rgb) in [
            (100, [0, 188, 0]),
            (93, [0, 188, 0]),
            (92, [80, 161, 80]),
            (61, [80, 161, 80]),
            (60, [161, 161, 0]),
            (31, [161, 161, 0]),
            (30, [191, 10, 10]),
            (9, [191, 10, 10]),
            (8, [145, 15, 15]),
            (4, [145, 15, 15]),
            (3, [133, 12, 12]),
            (0, [133, 12, 12]),
        ] {
            assert_eq!(
                health_colour(percent, 100),
                Color::srgb_u8(rgb[0], rgb[1], rgb[2])
            );
        }
        assert_eq!(health_colour(929, 1000), health_colour(92, 100));
    }
}
