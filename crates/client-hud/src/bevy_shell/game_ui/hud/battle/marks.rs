use super::*;
use crate::bevy_shell::game_ui::viewport::WorldViewport;
use crate::bevy_shell::ui::sheet;
use bevy::{camera::visibility::RenderLayers, picking::hover::Hovered, window::PrimaryWindow};

// Keep ordinary names at native size. For small overflows, compress only the
// horizontal axis and pin the left edge next to the party marks. Extremely
// long captions stay legible and have the complete name in a hover tooltip.
fn caption_transform(available: f32, text: f32) -> UiTransform {
    if available <= 0. || text <= available || !text.is_finite() {
        return UiTransform::IDENTITY;
    }
    let factor = ((available - 1.) / text).clamp(0.85, 1.);
    let mut transform = UiTransform::from_scale(Vec2::new(factor, 1.));
    transform.translation.x = percent((factor - 1.) * 50.);
    transform
}

/// The colours of a row's name and of the frame around its creature (`CreatureButtonColors` in
/// OTClient's `uicreaturebutton.lua`): red for the target, green for the followed one.
pub(super) fn row_colors(
    entity: EntityRef,
    target: Option<EntityRef>,
    follow: Option<EntityRef>,
    hovered: bool,
) -> (Color, Color) {
    let marked = if target == Some(entity) {
        Some([Color::srgb_u8(255, 0, 0), Color::srgb_u8(255, 136, 136)])
    } else if follow == Some(entity) {
        Some([Color::srgb_u8(0, 255, 0), Color::srgb_u8(136, 255, 136)])
    } else {
        None
    };
    let [name, lit] = marked.unwrap_or([Color::srgb_u8(136, 136, 136), Color::WHITE]);
    let name = if hovered { lit } else { name };
    let framed = marked.is_some() || hovered;
    (name, if framed { name } else { Color::NONE })
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)] // Captions and their glyph marks share one battle row.
pub(in crate::bevy_shell::game_ui::hud) fn captions(
    owner: NonSend<HostOwner>,
    mut captions: Query<(
        &RowCaption,
        &mut Text,
        &mut TextColor,
        &ChildOf,
        &ComputedNode,
        &bevy::text::TextLayoutInfo,
        &mut UiTransform,
    )>,
    parents: Query<&ChildOf>,
    entries: Query<&Hovered, With<Chord>>,
    mut frames: Query<(&TargetFrame, &mut BorderColor, &ChildOf)>,
    mut marks: Query<(&glyphs::Mark, &mut ImageNode, &mut Node)>,
    mut icons: Query<(&glyphs::IconSlot, &mut ImageNode, &mut Node), Without<glyphs::Mark>>,
    mut emblems: glyphs::EmblemSlots,
    mut glyphs: Local<glyphs::Glyphs>,
    mut images: ResMut<Assets<Image>>,
    own: Option<Res<crate::bevy_shell::game_ui::art::LocalIcons>>,
    time: Res<Time<Real>>,
) {
    let Some(play) = &owner.play else { return };
    let panel = play.link.battle_panel();
    let party = play.link.party_skull_panel();
    let (graphics, _) = play.view.scene().hud_graphics();
    glyphs.project(
        graphics,
        &party.icons,
        &mut images,
        own.as_deref(),
        &time,
        &mut marks,
    );
    glyphs.guild_emblems(
        |entity| play.view.guild_emblem(entity),
        &mut images,
        &mut emblems,
    );
    glyphs.creature_icons(&panel.visible_actors, &mut images, &mut icons);
    let target = panel.combat.and_then(|combat| combat.target);
    let follow = play.link.actor_live_state().follow_target();
    let modal = owner.modal_active();
    let lit = |entry: Entity| !modal && entries.get(entry).is_ok_and(|hover| hover.get());
    for (frame, mut border, parent) in &mut frames {
        let (_, color) = row_colors(frame.0, target, follow, lit(parent.parent()));
        border.set_if_neq(BorderColor::all(color));
    }
    for (row, mut text, mut tint, parent, node, layout, mut transform) in &mut captions {
        let fit = caption_transform(node.size().x, layout.size.x);
        if *transform != fit {
            *transform = fit;
        }
        let highlighted = parents
            .get(parent.parent())
            .is_ok_and(|item| lit(item.parent()));
        let (next, _) = row_colors(row.0, target, follow, highlighted);
        if tint.0 != next {
            tint.0 = next;
        }
        let Some(actor) = panel
            .visible_actors
            .iter()
            .find(|actor| actor.entity == row.0)
        else {
            continue;
        };
        // Skulls, shields and icons are pictures; the name stays the name.
        let caption = name(actor);
        if text.0 != caption {
            text.0 = caption;
        }
    }
}

enum TipLabel {
    Creature(oteryn_session::EntityDisplayName),
    Control(&'static str),
}

impl TipLabel {
    fn text(&self) -> Option<&str> {
        match self {
            Self::Creature(name) => name.as_str().ok(),
            Self::Control(label) => Some(*label),
        }
    }
}

#[derive(Default)]
pub struct NameTip {
    hovered: Option<(u64, Entity, std::time::Duration)>,
    entity: Option<Entity>,
}

impl NameTip {
    fn update(
        &mut self,
        commands: &mut Commands,
        target: Option<(u64, Entity)>,
        now: std::time::Duration,
        delay: std::time::Duration,
    ) -> bool {
        if self.hovered.map(|(g, id, _)| (g, id)) != target {
            if let Some(old) = self.entity.take() {
                commands.entity(old).try_despawn();
            }
            self.hovered = target.map(|(g, id)| (g, id, now));
        }
        self.entity.is_none()
            && self
                .hovered
                .is_some_and(|(_, _, start)| now.saturating_sub(start) >= delay)
    }
}

#[test]
fn moving_between_battle_controls_restarts_the_hint_delay_and_despawns_the_old_tip() {
    use std::time::Duration;
    let mut world = World::new();
    let first = world.spawn_empty().id();
    let second = world.spawn_empty().id();
    let mut tip = NameTip::default();
    let delay = Duration::from_millis(300);
    let mut update = |tip: &mut NameTip, target, millis| {
        tip.update(
            &mut world.commands(),
            target,
            Duration::from_millis(millis),
            delay,
        )
    };
    assert!(!update(&mut tip, Some((1, first)), 0));
    assert!(!update(&mut tip, Some((1, second)), 290));
    assert!(!update(&mut tip, Some((1, second)), 300));
    assert!(update(&mut tip, Some((1, second)), 590));
    let old = world.spawn_empty().id();
    tip.entity = Some(old);
    assert!(!tip.update(&mut world.commands(), None, Duration::from_secs(1), delay));
    world.flush();
    assert!(tip.entity.is_none());
    assert!(world.get_entity(old).is_err());
}

#[allow(clippy::too_many_arguments)]
pub fn hover(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    hovered: Query<(Entity, &HudAction, &Hovered, Option<&FilterButton>)>,
    viewport: Option<Res<WorldViewport>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut tip: Local<NameTip>,
    time: Res<Time<Real>>,
    skins: Option<Res<Skins>>,
    scale: Option<Res<UiScale>>,
    mut borders: Local<Vec<Entity>>,
    mut strips: Query<&mut Transform>,
    mut strip: Local<Option<(Handle<Mesh>, Handle<ColorMaterial>)>>,
    mut assets: (ResMut<Assets<Mesh>>, ResMut<Assets<ColorMaterial>>),
) {
    let mut hint = None;
    let target = owner.play.as_ref().and_then(|play| {
        if owner.modal_active() || play.view.gameplay_input_blocked(&play.link) {
            return None;
        }
        let (row, action, _, filter) = hovered.iter().find(|(_, action, hover, filter)| {
            hover.get()
                && action.generation == owner.generation()
                && (filter.is_some() || matches!(action.command, Command::Attack(_)))
        })?;
        let pointer = || {
            if !owner.settings.preferences.tooltips_enabled {
                return None;
            }
            let window = windows.single().ok().filter(|w| w.focused)?;
            Some((row, window.cursor_position()?, window, skins.as_deref()?))
        };
        if let Some(filter) = filter {
            hint = pointer().map(|pos| (pos, TipLabel::Control(filter.0)));
            return None;
        }
        let Command::Attack(target) = action.command else {
            return None;
        };
        let panel = play.link.battle_panel();
        let actor = panel.visible_actors.iter().find(|a| a.entity == target)?;
        if !oteryn_client_ui::creature_health_hidden::hidden(actor)
            && let Some(name) = actor.display_name
        {
            hint = pointer().map(|pos| (pos, TipLabel::Creature(name)));
        }
        let scene = play.view.scene();
        let tile = oteryn_renderer::TileCoord::new(actor.position.x, actor.position.y);

        let (w, h) = scene.view().viewport_px();
        let clip = Vec2::new(w as f32, h as f32);
        let size = viewport
            .as_ref()
            .filter(|v| v.size.min_element() > 0)
            .map_or(clip, |v| v.size.as_vec2());
        let at = Vec2::from(scene.view().tile_to_screen(tile))
            + Vec2::from(scene.actor_offset(target))
            + play.view.drawn_camera().map_or(Vec2::ZERO, Vec2::from)
            + ((size - clip) * 0.5).floor()
            - size * 0.5;
        let (color, _) = row_colors(
            target,
            panel.combat.and_then(|combat| combat.target),
            play.link.actor_live_state().follow_target(),
            true,
        );
        Some((
            color,
            at,
            scene.view().tile_px() as f32,
            ((size - clip) * 0.5).floor() - size * 0.5,
            clip,
        ))
    });
    let candidate = hint
        .as_ref()
        .map(|((row, ..), _)| (owner.generation(), *row));
    let delay =
        std::time::Duration::from_millis(u64::from(owner.settings.preferences.tooltip_delay_ms));
    if tip.update(&mut commands, candidate, time.elapsed(), delay)
        && let Some(((_, cursor, window, skins), name)) = hint
        && let Some(label) = name.text()
    {
        let factor = scale.as_deref().map_or(1., |s| s.0.max(0.01));
        let size = Vec2::new(window.width(), window.height()) / factor;
        let pointer = cursor / factor;
        let (rule, mut node, mark) = sheet::styled_as("battle.tooltip", Node::default());
        if pointer.x > size.x * 0.5 {
            node.right = px(size.x - pointer.x + 10.);
            node.max_width = px((pointer.x - 12.).clamp(1., 380.));
        } else {
            node.left = px(pointer.x + 10.);
            node.max_width = px((size.x - pointer.x - 12.).clamp(1., 380.));
        }
        if pointer.y > size.y * 0.5 {
            node.bottom = px(size.y - pointer.y + 8.);
        } else {
            node.top = px(pointer.y + 14.);
        }
        tip.entity = Some(
            commands
                .spawn((
                    Name::new(match &name {
                        TipLabel::Creature(_) => "Battle creature tooltip",
                        TipLabel::Control(_) => "Battle filter tooltip",
                    }),
                    (rule, node, mark),
                    source::text(label, source::font(skins.font.clone(), false)),
                    sheet::background("battle.tooltip"),
                    GlobalZIndex(120),
                ))
                .try_insert(TextLayout::default())
                .id(),
        );
    }
    let Some((color, at, side, origin, clip)) = target else {
        for e in borders.drain(..) {
            commands.entity(e).try_despawn();
        }
        return;
    };
    let scale = windows.single().map_or(1., Window::scale_factor);
    // No sprites: Direct3D 12 showed only one of the four.
    let (mesh, material) = strip.get_or_insert_with(|| {
        (
            assets.0.add(Rectangle::new(1., 1.)),
            assets.1.add(ColorMaterial::from(color)),
        )
    });
    // `setStaticSquare` takes the colour of the row.
    if assets
        .1
        .get(&*material)
        .is_some_and(|old| old.color != color)
        && let Some(mut material) = assets.1.get_mut(&*material)
    {
        material.color = color;
    }
    for (i, (offset, size)) in [
        (Vec2::ZERO, Vec2::new(side, 1.)),
        (Vec2::Y * (side - 1.), Vec2::new(side, 1.)),
        (Vec2::ZERO, Vec2::new(1., side)),
        (Vec2::X * (side - 1.), Vec2::new(1., side)),
    ]
    .into_iter()
    .enumerate()
    {
        let (center, size) = border_strip(at + offset, size, origin, clip);
        let transform = Transform::from_xyz(center.x / scale, -center.y / scale, 101.)
            .with_scale((size / scale).extend(1.));
        if let Some(e) = borders.get(i) {
            if let Ok(mut old) = strips.get_mut(*e) {
                old.set_if_neq(transform);
            }
        } else {
            borders.push(
                commands
                    .spawn((
                        Name::new("Battle hover border"),
                        Mesh2d(mesh.clone()),
                        MeshMaterial2d(material.clone()),
                        transform,
                        RenderLayers::layer(1),
                    ))
                    .id(),
            );
        }
    }
}

fn border_strip(at: Vec2, size: Vec2, origin: Vec2, clip: Vec2) -> (Vec2, Vec2) {
    let start = at.max(origin);
    let end = (at + size).min(origin + clip);
    let visible = (end - start).max(Vec2::ZERO);
    (start + visible * 0.5, visible)
}
#[test]
fn moving_hover_strips_stay_inside_the_world_clip() {
    let origin = Vec2::new(-16., -16.);
    assert_eq!(
        border_strip(
            Vec2::new(-20., 0.),
            Vec2::new(32., 1.),
            origin,
            Vec2::splat(32.)
        ),
        (Vec2::new(-2., 0.5), Vec2::new(28., 1.))
    );
    assert_eq!(
        border_strip(
            Vec2::new(14., 12.),
            Vec2::new(1., 32.),
            origin,
            Vec2::splat(32.)
        ),
        (Vec2::new(14.5, 14.), Vec2::new(1., 4.))
    );
}

#[test]
fn battle_caption_fits_small_overflow_without_shrinking_short_names() {
    assert_eq!(caption_transform(130., 90.), UiTransform::IDENTITY);
    let fit = caption_transform(130., 137.);
    assert!(fit.scale.x * 137. <= 130.);
    assert_eq!(fit.scale.y, 1.);
    assert_eq!(fit.translation.x, percent((fit.scale.x - 1.) * 50.));
    assert_eq!(caption_transform(75., 255.).scale.x, 0.85);
}
