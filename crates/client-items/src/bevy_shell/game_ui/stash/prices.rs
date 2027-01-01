//! Price hints follow the displayed row and the user's tooltip delay.
use super::*;
use crate::bevy_shell::ui::sheet;
use bevy::{picking::hover::Hovered, ui::UiGlobalTransform};
use std::time::Duration;

#[derive(Component)]
pub struct Label;

#[derive(Default)]
pub struct Dwell {
    entity: Option<Entity>,
    since: Duration,
    requested: bool,
}

pub(super) fn tooltip_node(position: Option<Vec2>) -> Node {
    let point = position.unwrap_or_default();
    sheet::layout(
        "stash.tooltip",
        Node {
            display: if position.is_some() {
                Display::Flex
            } else {
                Display::None
            },
            position_type: PositionType::Absolute,
            left: px(point.x),
            top: px(point.y),
            ..default()
        },
    )
}

// Read the modal tree first, then apply tooltip position without a second UI pass.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn hover(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    state: Res<State>,
    time: Res<Time<Real>>,
    focus: Res<InputFocus>,
    guard: ModalGuard,
    rows: Query<(Entity, &Row, &Hovered, &ComputedNode, &UiGlobalTransform)>,
    mut labels: Query<(Entity, &Node, &mut Text), With<Label>>,
    mut dwell: Local<Dwell>,
) {
    let Ok((label, node, mut text)) = labels.single_mut() else {
        return;
    };
    let prefs = &owner.settings.preferences;
    let target = (prefs.tooltips_enabled && state.amount.is_none() && !owner.input_locked())
        .then(|| {
            rows.iter()
                .find(|(_, _, hovered, _, _)| hovered.get())
                .or_else(|| focus.get().and_then(|entity| rows.get(entity).ok()))
        })
        .flatten()
        .filter(|(entity, _, _, _, _)| guard.allows(*entity));
    let entity = target.map(|(entity, ..)| entity);
    let now = time.elapsed();
    if dwell.entity != entity {
        dwell.entity = entity;
        dwell.since = now;
        dwell.requested = false;
    }
    let ready =
        now.saturating_sub(dwell.since) >= Duration::from_millis(prefs.tooltip_delay_ms.into());
    let mut quote = None;
    let mut position = None;
    if let (Some((_, row, _, bounds, transform)), Some(panel), Some(play)) = (
        target.filter(|_| ready),
        state.panel.as_ref(),
        owner.play.as_ref(),
    ) {
        dwell.requested = play
            .link
            .stash_request_prices(panel, row.0, dwell.requested);
        if dwell.requested {
            quote = play.link.stash_price_feedback(row.0).map(|quote| {
                let item = panel.rows.iter().find(|item| item.handle == row.0);
                item.map_or(quote.clone(), |item| {
                    let name = item_facts::key_name(&state.names, &item.definition_key);
                    quote.replacen(&item.definition_key, &name, 1)
                })
            });
            if quote.is_some() {
                let top_left =
                    (transform.translation - bounds.size() * 0.5) * bounds.inverse_scale_factor;
                position = Some(Vec2::new(top_left.x, (top_left.y - 53.).max(0.)));
            }
        }
    }
    let value = quote.unwrap_or_default();
    if text.0 != value {
        text.0 = value;
    }
    let layout = tooltip_node(position);
    if node.display != layout.display || node.left != layout.left || node.top != layout.top {
        commands.entity(label).try_insert(layout);
    }
}
