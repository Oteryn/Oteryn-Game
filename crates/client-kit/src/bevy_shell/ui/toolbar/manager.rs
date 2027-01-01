//! Immediate, persisted button-strip editing. The manager itself cannot be hidden.
use super::*;
use crate::bevy_shell::ui::sheet;
use crate::bevy_shell::{
    game_ui::{GameModal, modal::ModalGuard},
    gameplay_dialogs::popup::context_caption,
    ui::{Skins, window_tree},
};
use bevy::{input_focus::tab_navigation::TabGroup, ui_widgets::Activate};
use oteryn_client_ui_bevy as source;

#[derive(Resource, Default)]
pub struct Manager {
    pub open: bool,
    root: Option<Entity>,
    /// The button chosen in one of the two lists.
    picked: Option<&'static str>,
    snapshot: Option<Snapshot>,
}
/// The play session, the order shown, the edit of the window's tree and the chosen button.
type Snapshot = (u64, Option<Vec<String>>, u64, Option<&'static str>);
/// The scrolled button lists, rebuilt after each change.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub enum ManagerList {
    Available,
    Displayed,
}
#[derive(Component, Clone, Copy)]
enum Edit {
    Pick(&'static str),
    /// Puts the chosen button beside the game, or takes it away.
    Show(bool),
    /// Moves the chosen button towards the start of the row, or towards its end.
    Move(bool),
    Reset,
    Close,
}
/// The actions of `window_tree::MANAGE_SHORTCUTS`.
fn action(name: &str) -> Option<Edit> {
    match name {
        "show" => Some(Edit::Show(true)),
        "hide" => Some(Edit::Show(false)),
        "up" => Some(Edit::Move(true)),
        "down" => Some(Edit::Move(false)),
        "reset" => Some(Edit::Reset),
        "close" => Some(Edit::Close),
        _ => None,
    }
}

fn order(owner: &HostOwner) -> Vec<String> {
    let mut ids = owner
        .settings
        .preferences
        .toolbar_order
        .clone()
        .unwrap_or_else(|| grid::DEFAULT.iter().map(|id| (*id).to_owned()).collect());
    ids.retain(|id| grid::entries().any(|(_, entry, _)| entry == id));
    ids
}
fn edit(
    event: On<Activate>,
    actions: Query<&Edit>,
    guard: ModalGuard,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<Manager>,
) {
    if !state.open
        || !guard.allows(event.entity)
        || owner.play.is_none()
        || state
            .snapshot
            .as_ref()
            .is_none_or(|snapshot| snapshot.0 != owner.generation())
    {
        return;
    }
    let Ok(action) = actions.get(event.entity) else {
        return;
    };
    let mut ids = order(&owner);
    let place = |id: &str| ids.iter().position(|entry| entry == id);
    match (*action, state.picked) {
        (Edit::Close, _) => {
            state.open = false;
            return;
        }
        (Edit::Pick(id), _) => {
            state.picked = Some(id);
            return;
        }
        (Edit::Reset, _) => {}
        (Edit::Show(show), Some(id)) => match (place(id), show) {
            (None, true) => ids.push(id.into()),
            (Some(index), false) => {
                ids.remove(index);
            }
            _ => return,
        },
        (Edit::Move(up), Some(id)) => {
            let Some(index) = place(id) else { return };
            let next = if up {
                index.checked_sub(1)
            } else {
                index.checked_add(1).filter(|next| *next < ids.len())
            };
            let Some(next) = next else { return };
            ids.swap(index, next);
        }
        (Edit::Show(_) | Edit::Move(_), None) => return,
    }
    let mut preferences = owner.settings.preferences.clone();
    preferences.toolbar_order = if matches!(action, Edit::Reset) {
        None
    } else {
        Some(ids)
    };
    owner.settings.apply(preferences);
}

#[allow(clippy::too_many_arguments)]
pub fn project_manager(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    keys: Res<ButtonInput<KeyCode>>,
    guard: ModalGuard,
    mut state: ResMut<Manager>,
    mut focus: ResMut<bevy::input_focus::InputFocus>,
    lists: Query<(&ManagerList, &ScrollPosition)>,
    live: Option<Res<window_tree::Live>>,
) {
    let (edited, tree) = window_tree::MANAGE_SHORTCUTS.tree(live.as_deref());
    if (keys.just_pressed(KeyCode::Escape) && state.root.is_some_and(|root| guard.allows(root)))
        || owner.play.is_none()
        || state
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.0 != owner.generation())
    {
        state.open = false;
    }
    let snapshot = (
        owner.generation(),
        owner.settings.preferences.toolbar_order.clone(),
        edited,
        state.picked,
    );
    if state.open && state.snapshot.as_ref() == Some(&snapshot) {
        return;
    }
    // The rebuild after a change keeps the scroll offsets.
    let scroll = |wanted: ManagerList| {
        lists
            .iter()
            .find(|(list, _)| **list == wanted)
            .map(|(_, scroll)| scroll.clone())
            .unwrap_or_default()
    };
    let scroll = [
        scroll(ManagerList::Available),
        scroll(ManagerList::Displayed),
    ];
    if let Some(root) = state.root.take() {
        focus.clear();
        commands.entity(root).despawn();
    }
    state.snapshot = None;
    if !state.open {
        state.picked = None;
        return;
    }
    let root = commands
        .spawn((
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("manage_shortcuts"),
            GlobalZIndex(110),
            TabGroup {
                order: 2,
                modal: true,
            },
            sheet::styled(
                "manage_shortcuts.overlay",
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.),
                    height: percent(100.),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            BackgroundColor(Color::srgba(0., 0., 0., 0.65)),
        ))
        .id();
    let built = window_tree::build(&mut commands, &skins, tree);
    commands.entity(root).add_child(built.root);
    let title = context_caption("Manage Buttons", "Zarządzaj przyciskami");
    source::dialog_caption(&mut commands, built.root, title, skins.font.clone());
    let [available, displayed] = ["available", "displayed"].map(|name| built.slot(name).entity);
    let [left, right] = scroll;
    commands
        .entity(available)
        .try_insert((ManagerList::Available, left));
    commands
        .entity(displayed)
        .try_insert((ManagerList::Displayed, right));
    let ids = order(&owner);
    let place = |id: &str| ids.iter().position(|entry| entry == id);
    let mut entries: Vec<_> = grid::entries().collect();
    entries.sort_by_key(|(_, entry, _)| place(entry).unwrap_or(usize::MAX));
    for (caption, id, _) in entries {
        let list = if place(id).is_some() {
            displayed
        } else {
            available
        };
        let picked = state.picked == Some(id);
        row(&mut commands, &skins, list, (id, caption), picked);
    }
    let chosen = state.picked.map(place);
    for (entity, name) in built.buttons {
        if let Some(action) = action(name) {
            commands.entity(entity).try_insert(action).observe(edit);
            let possible = match (action, chosen) {
                (Edit::Show(show), Some(place)) => show == place.is_none(),
                (Edit::Move(up), Some(Some(index))) => {
                    if up {
                        index > 0
                    } else {
                        index + 1 < ids.len()
                    }
                }
                (Edit::Show(_) | Edit::Move(_), _) => false,
                _ => true,
            };
            if !possible {
                commands
                    .entity(entity)
                    .try_insert(bevy::ui::InteractionDisabled);
            }
        }
    }
    state.root = Some(root);
    state.snapshot = Some(snapshot);
}
/// One line of a list; a click chooses it.
fn row(
    commands: &mut Commands,
    skins: &Skins,
    list: Entity,
    (id, caption): (&'static str, &str),
    picked: bool,
) {
    let row = commands
        .spawn((
            bevy::ui_widgets::Button,
            bevy::input_focus::tab_navigation::TabIndex(0),
            Edit::Pick(id),
            sheet::styled(
                "manage_shortcuts.row",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            BackgroundColor(if picked {
                Color::srgb_u8(88, 88, 88)
            } else {
                Color::NONE
            }),
            ChildOf(list),
        ))
        .observe(edit)
        .id();
    commands.spawn((
        source::text(
            crate::bevy_shell::ui::toolbar::shortcut_label(caption),
            source::font(skins.font.clone(), false),
        ),
        ChildOf(row),
    ));
}

#[cfg(test)]
#[path = "manager_tests.rs"]
mod tests;
