//! "Select Object": the crosshair that takes any object from the inventory, an open container or
//! the map (OTClient `assignItemEvent` and `onAssignItem`).
use super::*;
use crate::bevy_shell::game_ui::{
    GameModal, ItemDragSource, inventory::current_drag_item, viewport::WorldViewport,
};
use crate::bevy_shell::ui::sheet;
use bevy::ui::{CalculatedClip, ComputedNode, ComputedStackIndex, UiGlobalTransform};
use oteryn_session::ItemEntry;

#[derive(Component)]
pub struct Overlay;

/// While the crosshair is out the window is hidden and one layer takes the click.
pub fn project(
    mut commands: Commands,
    state: Res<EditorState>,
    overlays: Query<Entity, With<Overlay>>,
    mut roots: Query<&mut Visibility, With<EditorRoot>>,
) {
    let picking = state.active() && state.picking;
    let shown = if picking {
        Visibility::Hidden
    } else {
        Visibility::Inherited
    };
    for mut visibility in &mut roots {
        if *visibility != shown {
            *visibility = shown;
        }
    }
    if picking && overlays.is_empty() {
        commands
            .spawn((
                Overlay,
                GameModal,
                bevy::picking::hover::Hovered::default(),
                crate::bevy_shell::ui::window_layout::ResizeCursor(
                    bevy::window::SystemCursorIcon::Crosshair,
                ),
                GlobalZIndex(199),
                sheet::styled(
                    "action_editor.picker",
                    Node {
                        position_type: PositionType::Absolute,
                        width: percent(100.),
                        height: percent(100.),
                        ..default()
                    },
                ),
            ))
            .observe(pick);
    } else if !picking {
        for overlay in &overlays {
            commands.entity(overlay).despawn();
        }
    }
}

/// The object on the map tile below `point`, in window pixels.
fn map_object(owner: &HostOwner, viewport: &WorldViewport, point: Vec2) -> Option<ItemEntry> {
    let view = &owner.play.as_ref()?.view;
    let (width, height) = view.scene().view().viewport_px();
    let point = viewport.scene_point(point, UVec2::new(width, height))?;
    let tile = view.click_tile(f64::from(point.x), f64::from(point.y))?;
    let (definition, sub_type) = view.shortcut_object_at(tile)?;
    Some(ItemEntry {
        appearance_id: view.shortcut_appearance_at(tile, definition),
        handle: std::num::NonZeroU64::MIN,
        item_definition_ref: definition.try_into().ok()?,
        count: std::num::NonZeroU32::MIN,
        sub_type,
    })
}

// The click reads the window, the item slots and the map; none of them alias the editor.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn pick(
    event: On<PointerClick>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    viewport: Res<WorldViewport>,
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
    slots: Query<(
        &ItemDragSource,
        &ComputedNode,
        &UiGlobalTransform,
        &InheritedVisibility,
        Option<&CalculatedClip>,
        Option<&ComputedStackIndex>,
    )>,
    mut fields: Query<(&Field, &mut EditableText)>,
    mut state: ResMut<EditorState>,
    mut focus: ResMut<InputFocus>,
) {
    let Some((_, generation)) = state.selected else {
        return;
    };
    if !state.picking || generation != owner.generation() || !guard.allows(event.entity) {
        return;
    }
    let scale = windows.single().map_or(1., Window::scale_factor);
    let point = event.pointer.position * scale;
    // The last slot under the pointer is the innermost one that is drawn there.
    let carried = slots
        .iter()
        .filter(|(_, node, transform, visible, clip, _)| {
            visible.get()
                && !node.is_empty()
                && node.contains_point(**transform, point)
                && clip.is_none_or(|clip| clip.contains_point(point))
        })
        .max_by_key(|(.., index)| index.map_or(0, |index| index.0))
        .and_then(|(source, ..)| current_drag_item(&owner, *source));
    state.picking = false;
    let Some(item) = carried.or_else(|| map_object(&owner, &viewport, point)) else {
        if let Some(play) = &owner.play {
            play.link.action_bar_notice("Invalid object");
        }
        state.close();
        focus.clear();
        return;
    };
    state.object = Some(item);
    state.mode = None;
    for (field, mut text) in &mut fields {
        let value = match field.0 {
            1 => item.item_definition_ref.to_string(),
            4 => item.sub_type.to_string(),
            5 => String::new(),
            _ => continue,
        };
        text.pending_edits.clear();
        text.pending_paste = None;
        text.editor_mut().set_text(&value);
    }
}
