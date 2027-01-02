//! The frame of a window and the scroll positions that windows remember.
use crate::bevy_shell::ui::window_layout::resize::ResizeGrip;
use bevy::{
    picking::events::{PointerCancel, PointerDragEnd, PointerRelease},
    prelude::*,
    ui::{InteractionDisabled, Pressed},
};
use oteryn_client_ui_bevy::{DialogCaption, Waiting};
#[derive(Component)]
pub struct OtuiDialog;

pub fn dialog_frame(fallback: Handle<Image>) -> impl Bundle {
    (
        OtuiDialog,
        oteryn_client_ui_bevy::frame(fallback, [4., 17., 4., 4.]),
    )
}

/// Empties the frame of an open window for its next content. The overlay, the frame, its caption
/// and its resize grips stay, so the window keeps its place, its size and its depth, and a
/// drag goes on while an answer arrives.
pub fn clear_frame(commands: &mut Commands, frame: Entity) {
    commands.queue(move |world: &mut World| {
        let parts: Vec<Entity> = world
            .get::<Children>(frame)
            .map(|children| children.iter().collect())
            .unwrap_or_default();
        for part in parts {
            if world.get::<ResizeGrip>(part).is_some() {
                // The next content comes after the grips, which still lie over it.
                world.entity_mut(part).insert(ZIndex(1));
            } else if world.get::<DialogCaption>(part).is_none()
                && let Ok(part) = world.get_entity_mut(part)
            {
                part.despawn();
            }
        }
    });
}

/// The controls of a window with their action.
pub type Controls<'w, 's, C> =
    Query<'w, 's, (Entity, &'static C, Has<InteractionDisabled>, Has<Waiting>)>;

/// Stops the controls that have to wait for the server and frees them with its answer. They stay
/// the same entities with the same look.
pub fn hold<C: Component>(
    commands: &mut Commands,
    controls: &Controls<C>,
    waits: impl Fn(&C) -> bool,
) {
    for (entity, control, disabled, waiting) in controls {
        if waits(control) {
            if !disabled {
                commands
                    .entity(entity)
                    .try_insert((InteractionDisabled, Waiting));
            }
        } else if waiting {
            commands
                .entity(entity)
                .try_remove::<(InteractionDisabled, Waiting)>();
        }
    }
}

type HeldDown = (With<Pressed>, With<Waiting>);

/// Bevy leaves a disabled button pressed when the pointer lets it go.
fn let_go(commands: &mut Commands, held: &Query<(), HeldDown>, entity: Entity) {
    if held.contains(entity) {
        commands.entity(entity).try_remove::<Pressed>();
    }
}
fn released(event: On<PointerRelease>, held: Query<(), HeldDown>, mut commands: Commands) {
    let_go(&mut commands, &held, event.entity);
}
fn dragged(event: On<PointerDragEnd>, held: Query<(), HeldDown>, mut commands: Commands) {
    let_go(&mut commands, &held, event.entity);
}
fn cancelled(event: On<PointerCancel>, held: Query<(), HeldDown>, mut commands: Commands) {
    let_go(&mut commands, &held, event.entity);
}

// The HUD skin becomes available after some dialogs have already been spawned.
fn apply_dialog_skin(
    frame: Option<Res<ReportFrame>>,
    mut dialogs: Query<&mut ImageNode, With<OtuiDialog>>,
) {
    let Some(frame) = frame else { return };
    for mut dialog in &mut dialogs {
        if dialog.image != frame.0 {
            dialog.image = frame.0.clone();
        }
    }
}

/// A stable viewport role, independent of the entities used for its changing content.
#[derive(Component, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct RememberScroll(pub &'static str, pub u32);

#[derive(Component)]
struct ScrollScope(u64);

#[derive(Resource, Default)]
struct ScrollMemory {
    generation: Option<u64>,
    positions: std::collections::BTreeMap<RememberScroll, ScrollPosition>,
}

pub fn install(app: &mut App) {
    app.add_systems(PostUpdate, apply_dialog_skin)
        .add_observer(released)
        .add_observer(dragged)
        .add_observer(cancelled);
    install_scroll_memory(app);
}
pub fn install_scroll_memory(app: &mut App) {
    if app.world().contains_resource::<ScrollMemory>() {
        return;
    }
    app.init_resource::<ScrollMemory>()
        .add_observer(remember_scroll)
        .add_observer(restore_scroll);
}

fn remember_scroll(
    event: On<bevy::ecs::lifecycle::Remove<RememberScroll>>,
    owner: Option<NonSend<super::super::owner::HostOwner>>,
    areas: Query<(&RememberScroll, &ScrollPosition, &ScrollScope)>,
    mut memory: ResMut<ScrollMemory>,
) {
    let Some(owner) = owner else {
        return;
    };
    if let Ok((key, position, scope)) = areas.get(event.entity)
        && scope.0 == owner.generation()
        && memory.generation == Some(scope.0)
    {
        memory.positions.insert(*key, position.clone());
    }
}

fn restore_scroll(
    event: On<bevy::ecs::lifecycle::Add<RememberScroll>>,
    owner: Option<NonSend<super::super::owner::HostOwner>>,
    areas: Query<&RememberScroll>,
    mut memory: ResMut<ScrollMemory>,
    mut commands: Commands,
) {
    let Some(owner) = owner else {
        return;
    };
    let Ok(key) = areas.get(event.entity) else {
        return;
    };
    let generation = owner.generation();
    if memory.generation != Some(generation) {
        memory.positions.clear();
        memory.generation = Some(generation);
    }
    commands
        .entity(event.entity)
        .try_insert(ScrollScope(generation));
    if let Some(position) = memory.positions.get(key).cloned() {
        commands.entity(event.entity).try_insert(position);
    }
}

#[derive(Resource)]
pub struct ReportFrame(pub Handle<Image>);
