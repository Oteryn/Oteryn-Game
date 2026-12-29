//! One hover text for every part, over all dialogs (OTClient corelib/ui/tooltip.lua).
use super::*;
use bevy::{picking::hover::Hovered, ui::ComputedStackIndex, window::PrimaryWindow};
use std::time::Duration;

/// Shows this text beside the pointer while it rests on the node.
#[derive(Component, Clone, Debug)]
#[require(Hovered)]
pub(in crate::bevy_shell::game_ui) struct HoverText(pub String);

#[derive(Resource, Default)]
pub(super) struct HoverState {
    target: Option<Entity>,
    since: Duration,
    /// The pointer came with a button held: OTClient shows nothing until it comes back.
    held: bool,
    label: Option<String>,
}

#[derive(Component)]
pub(super) struct HoverRoot(String);

pub(super) fn resolve(
    owner: Option<NonSend<HostOwner>>,
    guard: ModalGuard,
    buttons: Option<Res<ButtonInput<MouseButton>>>,
    texts: Query<(Entity, &Hovered, &HoverText, Option<&ComputedStackIndex>)>,
    time: Res<Time<Real>>,
    mut state: ResMut<HoverState>,
) {
    let preferences = owner
        .as_ref()
        .map(|owner| &owner.settings.preferences)
        .filter(|preferences| preferences.tooltips_enabled);
    // Of nested nodes the front one speaks.
    let target = texts
        .iter()
        .filter(|(entity, hovered, text, _)| {
            hovered.get() && !text.0.is_empty() && guard.allows(*entity)
        })
        .max_by_key(|(_, _, _, stack)| stack.map_or(0, |stack| stack.0))
        .filter(|_| preferences.is_some());
    let found = target.map(|(entity, ..)| entity);
    if state.target != found {
        state.target = found;
        state.since = time.elapsed();
        state.held = buttons.is_some_and(|buttons| buttons.get_pressed().next().is_some());
    }
    let delay = preferences.map_or(0, |preferences| preferences.tooltip_delay_ms);
    let ready = !state.held
        && time.elapsed().saturating_sub(state.since) >= Duration::from_millis(u64::from(delay));
    let label = target
        .filter(|_| ready)
        .map(|(_, _, text, _)| text.0.clone());
    if state.label != label {
        state.label = label;
    }
}

pub(super) fn present(
    mut commands: Commands,
    skins: Option<Res<Skins>>,
    state: Res<HoverState>,
    windows: Query<&Window, With<PrimaryWindow>>,
    scale: Option<Res<UiScale>>,
    mut roots: Query<(
        Entity,
        &HoverRoot,
        &ComputedNode,
        &mut Node,
        &mut Visibility,
    )>,
) {
    let Some(skins) = skins else {
        return;
    };
    let mut shown = false;
    for (entity, root, computed, mut node, mut visibility) in &mut roots {
        if state.label.as_ref() != Some(&root.0) {
            commands.entity(entity).despawn();
            continue;
        }
        shown = true;
        let size = computed.size() * computed.inverse_scale_factor();
        let Ok(window) = windows.single() else {
            continue;
        };
        let factor = scale.as_ref().map_or(1., |scale| scale.0);
        let Some(pointer) = window.cursor_position() else {
            continue;
        };
        if size.min_element() <= 0. {
            continue;
        }
        let view = Vec2::new(window.width(), window.height()) / factor;
        let at = place(pointer / factor, size, view);
        node.left = px(at.x);
        node.top = px(at.y);
        *visibility = Visibility::Inherited;
    }
    if !shown && let Some(label) = &state.label {
        let [ground, text, edge] = style::HINT;
        commands
            .spawn((
                HoverRoot(label.clone()),
                Name::new("Hover text"),
                Node {
                    position_type: PositionType::Absolute,
                    border: px(1.).all(),
                    padding: UiRect::axes(px(5.), px(3.)),
                    max_width: px(400.),
                    ..default()
                },
                BackgroundColor(ground),
                BorderColor::all(edge),
                style::HINT_LAYER,
                Visibility::Hidden,
                Pickable::IGNORE,
            ))
            .with_children(|root| {
                root.spawn(source::text(
                    label.clone(),
                    source::font(skins.font.clone(), false),
                ))
                .try_insert((TextColor(text), TextLayout::default()));
            });
    }
}

/// `moveToolTip`: right below the pointer, or on its other side less than 10 px from the edge.
fn place(pointer: Vec2, size: Vec2, view: Vec2) -> Vec2 {
    let side = |pointer: f32, size: f32, view: f32| {
        let at = pointer + 1.;
        if view - (at + size) < 10. {
            (at - size - 3.).max(0.)
        } else {
            at + 10.
        }
    };
    Vec2::new(
        side(pointer.x, size.x, view.x),
        side(pointer.y, size.y, view.y),
    )
}

#[cfg(test)]
#[test]
fn hover_text_turns_to_the_other_side_at_the_window_edge() {
    let (size, view) = (Vec2::new(100., 20.), Vec2::new(800., 600.));
    assert_eq!(place(Vec2::new(50., 60.), size, view), Vec2::new(61., 71.));
    assert_eq!(
        place(Vec2::new(790., 590.), size, view),
        Vec2::new(688., 568.)
    );
}
