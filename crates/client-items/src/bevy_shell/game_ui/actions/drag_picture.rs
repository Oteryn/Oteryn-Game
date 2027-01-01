//! A dragged action button follows the pointer and the button below it has a white border:
//! OTClient `ActionButtonLogic.lua`, `button.item.onDragEnter` and `onDragMove`.
use super::*;
use crate::bevy_shell::ui::sheet;
use bevy::picking::{events::PointerDragStart, hover::Hovered};
use bevy::window::PrimaryWindow;

/// The slot and session generation of the running drag.
#[derive(Resource, Default)]
pub struct SlotDrag(pub Option<(usize, u64)>);

#[derive(Component)]
pub struct SlotPicture;

pub fn start(
    event: On<PointerDragStart>,
    guard: ModalGuard,
    slots: Query<(&ActionControl, &Generation)>,
    owner: NonSend<HostOwner>,
    editor: Res<editor::EditorState>,
    windows: Query<Entity, With<editor::EditorRoot>>,
    mut drag: ResMut<SlotDrag>,
) {
    // The multi-action window takes buttons of the bar; every other window keeps them still.
    let allowed = if editor.active() {
        editor.composing() && windows.iter().any(|window| guard.allows(window))
    } else {
        guard.allows(event.entity)
    };
    if event.button != PointerButton::Primary || !allowed || owner.modal_active() {
        return;
    }
    let Ok((ActionControl::Slot(slot), generation)) = slots.get(event.entity) else {
        return;
    };
    let movable = owner.play.as_ref().is_some_and(|play| {
        play.link.slot_filled(*slot)
            && play
                .link
                .bar_layout()
                .rows
                .get(slot / ROW_SLOTS)
                .is_some_and(|row| !row.locked)
    });
    if generation.0 == owner.generation() && movable {
        drag.0 = Some((*slot, generation.0));
    }
}

pub(super) fn end(_: On<PointerDragEnd>, mut drag: ResMut<SlotDrag>) {
    drag.0 = None;
}

pub(super) fn cancel(_: On<PointerCancel>, mut drag: ResMut<SlotDrag>) {
    drag.0 = None;
}

// One system owns the picture and the border, so a drag can never leave one of them behind.
#[allow(clippy::too_many_arguments)]
pub fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    scale: Option<Res<UiScale>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    icons: Query<(&SlotIcon, &ImageNode)>,
    captions: Query<(&SlotCaption, &Text)>,
    slots: Query<(Entity, &ActionControl, &Hovered, Has<Outline>)>,
    mut pictures: Query<(Entity, &mut Node), With<SlotPicture>>,
    mut drag: ResMut<SlotDrag>,
) {
    if drag
        .0
        .is_some_and(|(_, generation)| owner.play.is_none() || generation != owner.generation())
    {
        drag.0 = None;
    }
    for (entity, control, hovered, outlined) in &slots {
        let wanted = drag.0.is_some() && hovered.get() && matches!(control, ActionControl::Slot(_));
        if wanted && !outlined {
            commands
                .entity(entity)
                .try_insert(Outline::new(px(1.), px(-1.), Color::WHITE));
        } else if !wanted && outlined {
            commands.entity(entity).remove::<Outline>();
        }
    }
    let point = drag.0.zip(
        windows
            .single()
            .ok()
            .and_then(Window::cursor_position)
            .map(|point| point / scale.as_ref().map_or(1., |scale| scale.0)),
    );
    let Some(((slot, _), point)) = point else {
        for (entity, _) in &pictures {
            commands.entity(entity).despawn();
        }
        return;
    };
    if let Some((_, mut node)) = pictures.iter_mut().next() {
        let (left, top) = (px(point.x), px(point.y));
        if (node.left, node.top) != (left, top) {
            (node.left, node.top) = (left, top);
        }
        return;
    }
    let picture = commands
        .spawn((
            SlotPicture,
            source::frame(skins.buttons.up.clone(), [1.; 4]),
            sheet::styled(
                "Dragged action button",
                Node {
                    position_type: PositionType::Absolute,
                    left: px(point.x),
                    top: px(point.y),
                    width: px(SLOT_SIZE),
                    height: px(SLOT_SIZE),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            GlobalZIndex(i32::MAX - 1),
            Pickable::IGNORE,
        ))
        .id();
    if let Some((icon, image)) = icons.iter().find(|(icon, _)| icon.0 == slot) {
        let copy = commands
            .spawn((
                image.clone(),
                sheet::styled(
                    "action_bar.dragged.icon",
                    Node {
                        position_type: PositionType::Absolute,
                        width: px(ICON_SIZE),
                        height: px(ICON_SIZE),
                        ..default()
                    },
                ),
                Pickable::IGNORE,
            ))
            .id();
        if let Some(projection::SlotArtwork::Item(item)) = icon.1 {
            commands.entity(copy).try_insert(item);
        }
        commands.entity(picture).add_child(copy);
    }
    if let Some((_, text)) = captions.iter().find(|(caption, _)| caption.0 == slot) {
        let copy = commands
            .spawn(source::text(
                &text.0,
                source::font(skins.font.clone(), true),
            ))
            .id();
        commands.entity(picture).add_child(copy);
    }
}
