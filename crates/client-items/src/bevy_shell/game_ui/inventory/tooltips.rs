//! Inventory hover facts use current item identity and retained, server-confirmed templates.
use super::*;
use crate::bevy_shell::ui::sheet;
use bevy::{picking::hover::Hovered, window::PrimaryWindow};
use oteryn_client_ui_bevy as source;
use std::time::Duration;

#[derive(Component)]
pub struct Tooltip(pub Entity);

pub(super) fn attach(commands: &mut Commands, skins: &Skins, parent: Entity, item: ItemEntry) {
    // Float outside the scrollable sidebar so its clip cannot hide the tooltip.
    commands
        .spawn((
            Tooltip(parent),
            source::text(
                summary(item, None, None),
                source::font(skins.font.clone(), false),
            ),
            sheet::styled(
                "inventory.tooltip",
                Node {
                    display: Display::None,
                    ..default()
                },
            ),
            sheet::background("inventory.tooltip"),
            GlobalZIndex(100),
        ))
        .try_insert(TextLayout::default());
}
fn summary(
    item: ItemEntry,
    template: Option<&oteryn_client_ui::inspection::InspectedItem>,
    name: Option<&str>,
) -> String {
    let mut text = String::new();
    if template.is_none()
        && let Some(name) = name
    {
        text.push_str(name);
        text.push('\n');
    }
    if let Some(template) = template {
        text.push_str(&template.name);
        text.push('\n');
        for (name, value) in &template.attributes {
            text.push_str(name);
            text.push_str(": ");
            text.push_str(value);
            text.push('\n');
        }
    }
    if item.count.get() > 1 {
        text.push_str(&format!("Count: {}", item.count));
    }
    text.truncate(text.trim_end().len());
    text
}

/// As wide as the longest line; only very long lines wrap.
fn width_for(text: &str) -> f32 {
    let longest = text.lines().map(|line| line.chars().count()).max();
    (longest.unwrap_or(0) as f32 * 7. + 14.).clamp(60., 340.)
}

#[cfg(test)]
#[test]
fn a_tooltip_is_wide_enough_for_its_longest_line() {
    assert_eq!(width_for("Count: 3"), 70.);
    assert!(width_for("Attack: 25\nImbuements: Powerful Vampirism, Strike") > 170.);
    assert_eq!(width_for(&"x".repeat(200)), 340.);
}

#[derive(Default)]
pub struct State {
    target: Option<(Entity, ItemEntry)>,
    since: Duration,
}
#[derive(Resource, Default)]
pub struct HoverTarget(pub Option<(Entity, ItemEntry)>);

pub fn hover(
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
    slots: Query<(Entity, &Slot, &Hovered)>,
    mut target: ResMut<HoverTarget>,
) {
    target.0 = slots.iter().find_map(|(entity, slot, hovered)| {
        (hovered.get() && guard.allows(entity))
            .then(|| slot.current_item(&owner))
            .flatten()
            .map(|item| (entity, item))
    });
}
// The modal hierarchy is read in hover, before tooltip nodes are mutated here.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    hover: Res<HoverTarget>,
    time: Res<Time<Real>>,
    scale: Res<UiScale>,
    windows: Query<&Window, With<PrimaryWindow>>,
    slots: Query<(), With<Slot>>,
    mut tooltips: Query<(Entity, &Tooltip, &ComputedNode, &mut Node, &mut Text)>,
    mut state: Local<State>,
) {
    let window = windows.single().ok().filter(|window| window.focused);
    let target = window
        .filter(|window| window.cursor_position().is_some())
        .filter(|_| owner.settings.preferences.tooltips_enabled)
        // The dragged item's picture is at the pointer instead.
        .filter(|_| {
            owner
                .play
                .as_ref()
                .is_some_and(|play| play.link.item_movement().dragged.is_none())
        })
        .and(hover.0);
    if target != state.target {
        state.target = target;
        state.since = time.elapsed();
    }
    let ready = time.elapsed().saturating_sub(state.since)
        >= Duration::from_millis(u64::from(owner.settings.preferences.tooltip_delay_ms));
    let catalogue = target
        .and_then(|_| owner.play.as_ref())
        .map(|play| play.link.inspection_panel());
    for (entity, tooltip, computed, mut node, mut text) in &mut tooltips {
        if slots.get(tooltip.0).is_err() {
            commands.entity(entity).despawn();
            continue;
        }
        let current = target.filter(|(entity, _)| *entity == tooltip.0);
        if (!ready || current.is_none()) && node.display != Display::None {
            node.display = Display::None;
        }
        let Some((_, item)) = current else {
            continue;
        };
        let definition = item.item_definition_ref.get();
        let template = catalogue
            .as_ref()
            .and_then(|panel| panel.catalogue.get(&definition));
        // An item that nobody inspected yet has at least its name.
        let names = owner
            .play
            .as_ref()
            .filter(|_| ready && template.is_none())
            .map(|play| play.link.item_names_in_a_gap(&[definition]));
        let name = names.as_ref().and_then(|names| names.get(&definition));
        let next = summary(item, template, name.map(String::as_str));
        let fresh = text.0 != next;
        if fresh {
            text.0 = next;
        }
        // An unnamed single item has nothing to tell yet.
        if !ready || text.0.is_empty() {
            continue;
        }
        if let Some(window) = window {
            let viewport = Vec2::new(window.width(), window.height()) / scale.0;
            let width = width_for(&text.0).min(viewport.x - 8.).max(1.);
            let factor = window.scale_factor() * scale.0;
            let height = if !fresh && computed.size().y > 0. {
                computed.size().y / factor
            } else {
                // Before layout, reserve a conservative wrapped line bound.
                text.0
                    .lines()
                    .map(|line| {
                        (line.chars().count() as f32 * 11. / (width - 12.).max(1.))
                            .ceil()
                            .max(1.)
                    })
                    .sum::<f32>()
                    * 13.
                    + 12.
            };
            let bound = Vec2::new(width, height.min(viewport.y));
            let pointer = window.cursor_position().unwrap_or_default() / scale.0;
            let position = (pointer + Vec2::new(12., 20.)).min((viewport - bound).max(Vec2::ZERO));
            if node.left != px(position.x) {
                node.left = px(position.x);
            }
            if node.top != px(position.y) {
                node.top = px(position.y);
            }
            if node.width != px(width) {
                node.width = px(width);
            }
            if node.max_height != px(viewport.y) {
                node.max_height = px(viewport.y);
            }
            if node.display != Display::Flex {
                node.display = Display::Flex;
            }
        }
    }
}
