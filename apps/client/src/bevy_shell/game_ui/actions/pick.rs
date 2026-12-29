//! OTClient's `assignItemEvent`: "Assign Object" on an empty slot takes the item that the next
//! click points at, then opens the object window with it.
use super::*;
use bevy::{
    picking::events::PointerClick,
    ui::{CalculatedClip, ComputedStackIndex, UiGlobalTransform},
    window::{PrimaryWindow, WindowResized},
};

/// The full-window layer that waits for the click.
#[derive(Component)]
pub(super) struct Pick {
    slot: usize,
    generation: u64,
}

pub(super) fn start(commands: &mut Commands, slot: usize, generation: u64) {
    commands
        .spawn((
            Pick { slot, generation },
            crate::bevy_shell::hints::Aiming,
            super::super::GameModal,
            GlobalZIndex(200),
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                ..default()
            },
        ))
        .observe(choose);
}

type Items<'w, 's> = Query<
    'w,
    's,
    (
        &'static super::super::ItemDragSource,
        &'static ComputedNode,
        &'static UiGlobalTransform,
        &'static InheritedVisibility,
        Option<&'static CalculatedClip>,
        Option<&'static ComputedStackIndex>,
    ),
>;

/// The front item widget under `point`, in physical pixels.
fn item_at(items: &Items, point: Vec2) -> Option<super::super::ItemDragSource> {
    items
        .iter()
        .filter(|(_, node, transform, visibility, clip, _)| {
            visibility.get()
                && node.contains_point(*transform, point)
                && clip.is_none_or(|clip| clip.contains_point(point))
        })
        .max_by_key(|(.., stack)| stack.map(|stack| stack.0))
        .map(|(source, ..)| *source)
}

fn choose(
    event: On<PointerClick>,
    guard: ModalGuard,
    picks: Query<&Pick>,
    items: Items,
    windows: Query<&Window, With<PrimaryWindow>>,
    owner: NonSend<HostOwner>,
    mut editor: ResMut<editor::EditorState>,
    mut commands: Commands,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let Ok(pick) = picks.get(event.entity) else {
        return;
    };
    commands.entity(event.entity).try_despawn();
    let Some(play) = &owner.play else {
        return;
    };
    if pick.generation != owner.generation() {
        return;
    }
    let scale = windows.single().map_or(1., |window| window.scale_factor());
    let item = item_at(&items, event.pointer.location().position * scale)
        .and_then(|source| super::super::inventory::current_drag_item(&owner, source));
    match item {
        Some(item) => editor.open_object(
            pick.slot,
            pick.generation,
            (item.item_definition_ref, item.sub_type),
        ),
        None => play.link.local_persistence_notice(
            popup::context_caption("Invalid object", "Nieprawidłowy przedmiot").into(),
        ),
    }
}

/// Escape, a window resize and the end of the session give the click back.
pub(super) fn cancel(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut resized: MessageReader<WindowResized>,
    owner: NonSend<HostOwner>,
    picks: Query<(Entity, &Pick)>,
    mut commands: Commands,
) {
    let resized = resized.read().count() > 0;
    let escape = keys.is_some_and(|keys| keys.just_pressed(KeyCode::Escape));
    for (entity, pick) in &picks {
        if escape || resized || owner.play.is_none() || pick.generation != owner.generation() {
            commands.entity(entity).try_despawn();
        }
    }
}
