//! The small menu that the right button opens on a row of a window. The caller gives the rows
//! their meaning; a choice, a click beside the menu, Escape and the end of the session close it.
use super::{HostOwner, Skins, hud_panes::context_menu};
use crate::bevy_shell::gameplay_dialogs::popup::{Item, Look};
use bevy::{picking::events::PointerClick, prelude::*, ui_widgets::Activate};

#[derive(Component)]
struct RowMenu(u64);

pub(super) fn install(app: &mut App) {
    app.add_systems(Update, close.after(crate::bevy_shell::input::RouteInput));
}

/// Opens the menu at the pointer and returns its entries in the order of the labels.
pub(super) fn open(
    commands: &mut Commands,
    skins: &Skins,
    scale: Option<&UiScale>,
    pointer: Vec2,
    generation: u64,
    labels: &[&str],
) -> Vec<Entity> {
    let look = Look {
        font: skins.font.clone(),
        frame: skins.frame.clone(),
        checked: Some(skins.checked.clone()),
        unchecked: Some(skins.unchecked.clone()),
    };
    let items: Vec<_> = labels.iter().map(|label| Item::entry(*label)).collect();
    let (menu, layer) = context_menu::spawn(commands, &look, pointer, scale, &items);
    commands.entity(layer).try_insert(RowMenu(generation));
    commands
        .entity(menu.scrim)
        .observe(move |_: On<PointerClick>, mut commands: Commands| {
            commands.entity(layer).try_despawn();
        });
    for entry in &menu.entries {
        commands
            .entity(*entry)
            .observe(move |_: On<Activate>, mut commands: Commands| {
                commands.entity(layer).try_despawn();
            });
    }
    menu.entries
}

fn close(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    owner: NonSend<HostOwner>,
    menus: Query<(Entity, &RowMenu)>,
    mut commands: Commands,
) {
    let escape = keys.is_some_and(|keys| keys.just_pressed(KeyCode::Escape));
    for (layer, menu) in &menus {
        if escape || owner.play.is_none() || menu.0 != owner.generation() {
            commands.entity(layer).try_despawn();
        }
    }
}
