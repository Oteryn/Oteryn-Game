//! Cursor-anchored HUD menus use the scaled dimensions of their UI target.
//!
//! As OTClient's `UIPopupMenu`: one menu at a time; a choice, a press outside, Escape, a window
//! resize and the end of the session close it.
use crate::bevy_shell::{gameplay_dialogs::popup, owner::HostOwner, ui::Skins};
use bevy::{
    ecs::observer::IntoEntityObserver, picking::events::PointerPress, prelude::*,
    ui_widgets::Activate, window::WindowResized,
};

/// The full-window layer of an open menu and the pointer it opened at.
#[derive(Component)]
pub(in crate::bevy_shell::game_ui) struct CursorAnchor(Vec2);

/// A menu opened with [`open`]: its layer and the entries that run something, in order.
pub(in crate::bevy_shell::game_ui) struct Opened {
    pub(in crate::bevy_shell::game_ui) layer: Entity,
    pub(in crate::bevy_shell::game_ui) entries: Vec<Entity>,
}

pub(in crate::bevy_shell::game_ui) fn look(skins: &Skins) -> popup::Look {
    popup::Look {
        font: skins.font.clone(),
        frame: skins.frame.clone(),
        checked: Some(skins.checked.clone()),
        unchecked: Some(skins.unchecked.clone()),
    }
}

/// Opens a menu at the pointer. Each entry carries the control of its row, on which the caller
/// observes the choice; an entry without one is disabled. A choice closes the menu.
pub(in crate::bevy_shell::game_ui) fn open<B: Bundle>(
    commands: &mut Commands,
    skins: &Skins,
    (pointer, scale): (Vec2, Option<&UiScale>),
    rows: Vec<(popup::Item, Option<B>)>,
) -> Opened {
    let items: Vec<_> = rows.iter().map(|(item, _)| item.clone()).collect();
    let (menu, layer) = spawn(commands, &look(skins), pointer, scale, &items);
    let controls = rows
        .into_iter()
        .filter(|(item, _)| !matches!(item, popup::Item::Separator))
        .map(|(_, control)| control);
    let mut entries = Vec::new();
    for (entity, control) in menu.entries.into_iter().zip(controls) {
        let Some(control) = control else {
            commands
                .entity(entity)
                .try_insert(bevy::ui::InteractionDisabled);
            continue;
        };
        commands.entity(entity).try_insert(control).observe(
            move |_: On<Activate>, mut commands: Commands| {
                commands.entity(layer).try_despawn();
            },
        );
        entries.push(entity);
    }
    Opened { layer, entries }
}

/// [`open`], with one observer for the choice of any entry. Returns the layer.
pub(in crate::bevy_shell::game_ui) fn open_with<B: Bundle, M>(
    commands: &mut Commands,
    skins: &Skins,
    place: (Vec2, Option<&UiScale>),
    rows: Vec<(popup::Item, Option<B>)>,
    action: impl IntoEntityObserver<M> + Copy,
) -> Entity {
    let opened = open(commands, skins, place, rows);
    for entry in opened.entries {
        commands.entity(entry).observe(action);
    }
    opened.layer
}

/// The point below a control, in the window coordinates that [`open`] takes.
pub(in crate::bevy_shell::game_ui) fn below(
    node: &ComputedNode,
    place: &UiGlobalTransform,
    scale: Option<&UiScale>,
) -> Vec2 {
    (place.translation + node.size() * Vec2::new(-0.5, 0.5))
        * node.inverse_scale_factor
        * scale.map_or(1., |scale| scale.0)
}

// Reserve the menu's intrinsic size first. The preceding track can then grow
// up to the cursor coordinate using only the space left on this axis.
fn tracks(cursor: f32) -> Vec<RepeatedGridTrack> {
    vec![
        GridTrack::minmax(
            MinTrackSizingFunction::Px(0.),
            MaxTrackSizingFunction::Px(cursor.max(0.)),
        ),
        GridTrack::max_content(),
    ]
}

pub(in crate::bevy_shell::game_ui) fn spawn(
    commands: &mut Commands,
    look: &popup::Look,
    pointer: Vec2,
    scale: Option<&UiScale>,
    items: &[popup::Item],
) -> (popup::Popup, Entity) {
    commands.queue(|world: &mut World| {
        let mut open = world.query_filtered::<Entity, With<CursorAnchor>>();
        let open: Vec<_> = open.iter(world).collect();
        for menu in open {
            world.despawn(menu);
        }
    });
    let anchor = pointer / scale.map_or(1., |scale| scale.0);
    let menu = popup::spawn(commands, look, Vec2::ZERO, items);
    commands
        .entity(menu.root)
        .remove::<popup::PopupMenu>()
        .entry::<Node>()
        .and_modify(|mut node| {
            node.position_type = PositionType::Relative;
            node.grid_column = GridPlacement::start(2);
            node.grid_row = GridPlacement::start(2);
        });
    let layer = commands
        .spawn((
            super::super::GameModal,
            GlobalZIndex(200),
            CursorAnchor(pointer),
            Node {
                position_type: PositionType::Absolute,
                display: Display::Grid,
                width: percent(100.),
                height: percent(100.),
                justify_content: JustifyContent::Start,
                align_content: AlignContent::Start,
                grid_template_columns: tracks(anchor.x),
                grid_template_rows: tracks(anchor.y),
                ..default()
            },
        ))
        .add_children(&[menu.scrim, menu.root])
        .id();
    commands
        .entity(menu.scrim)
        .observe(move |_: On<PointerPress>, mut commands: Commands| {
            commands.entity(layer).try_despawn();
        });
    (menu, layer)
}

/// Bevy's button activates for every mouse button. On one with a context menu the right button
/// only opens the menu; observe this beside the menu.
pub(in crate::bevy_shell::game_ui) fn left_only(event: On<PointerPress>, mut commands: Commands) {
    if event.button == bevy::picking::pointer::PointerButton::Secondary {
        commands.entity(event.entity).remove::<bevy::ui::Pressed>();
    }
}

/// Runs after the frame's own Escape handlers, which the open menu still fences.
pub(super) fn close(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut resized: MessageReader<WindowResized>,
    owner: Option<NonSend<HostOwner>>,
    menus: Query<Entity, With<CursorAnchor>>,
    mut session: Local<Option<u64>>,
    mut commands: Commands,
) {
    let current = owner
        .filter(|owner| owner.play.is_some())
        .map(|owner| owner.generation());
    let ended = session.is_some() && *session != current;
    *session = current;
    let escape = keys.is_some_and(|keys| keys.just_pressed(KeyCode::Escape));
    if resized.read().count() > 0 || escape || ended {
        for menu in &menus {
            commands.entity(menu).try_despawn();
        }
    }
}

pub(super) fn layout(scale: Option<Res<UiScale>>, mut menus: Query<(&CursorAnchor, &mut Node)>) {
    let Some(scale) = scale.filter(|scale| scale.is_changed()) else {
        return;
    };
    for (cursor, mut node) in &mut menus {
        node.grid_template_columns = tracks(cursor.0.x / scale.0);
        node.grid_template_rows = tracks(cursor.0.y / scale.0);
    }
}

#[cfg(test)]
pub(in crate::bevy_shell::game_ui) fn assert_anchor(world: &World, frame: Entity, anchor: Vec2) {
    let layer = world
        .get::<ChildOf>(frame)
        .map(ChildOf::parent)
        .and_then(|parent| world.get::<Node>(parent));
    assert!(
        layer.is_some_and(|node| node.grid_template_columns == tracks(anchor.x)
            && node.grid_template_rows == tracks(anchor.y))
    );
}
