//! The frame of a window and the scroll positions that windows remember.
use bevy::prelude::*;
#[derive(Component)]
struct OtuiDialog;

pub(in crate::bevy_shell) fn dialog_frame(fallback: Handle<Image>) -> impl Bundle {
    (
        OtuiDialog,
        oteryn_client_ui_bevy::frame(fallback, [4., 17., 4., 4.]),
    )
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
pub(in crate::bevy_shell) struct RememberScroll(pub &'static str, pub u32);

#[derive(Component)]
struct ScrollScope(u64);

#[derive(Resource, Default)]
struct ScrollMemory {
    generation: Option<u64>,
    positions: std::collections::BTreeMap<RememberScroll, ScrollPosition>,
}

pub(super) fn install(app: &mut App) {
    app.add_systems(PostUpdate, apply_dialog_skin);
    install_scroll_memory(app);
}
pub(in crate::bevy_shell) fn install_scroll_memory(app: &mut App) {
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
pub(in crate::bevy_shell) struct ReportFrame(pub(in crate::bevy_shell) Handle<Image>);
