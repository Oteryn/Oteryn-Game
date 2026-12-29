//! The menu of a stash row (`onStashItemMouseRelease` in `game_stash.lua`).
use super::*;
use crate::bevy_shell::{game_ui::hud_panes::context_menu, gameplay_dialogs::popup};
use bevy::window::PrimaryWindow;
use popup::context_caption as caption;

#[derive(Component, Clone, Copy)]
pub(super) struct Entry {
    generation: u64,
    row: [u8; 16],
    choice: Choice,
}

#[derive(Clone, Copy)]
enum Choice {
    Retrieve,
    Cyclopedia(u32),
    Action(StashRowAction),
}

/// Whether the active quick-loot list names the item; `None` while either is unknown.
fn listed(play: &crate::bevy_shell::owner::ActivePlay, definition: Option<u32>) -> Option<bool> {
    use oteryn_client_ui::quick_loot::QuickLootFilterMode;
    let panel = play.link.quick_loot_panel();
    let list = match panel.active_filter_mode? {
        QuickLootFilterMode::Skip => &panel.skipped,
        QuickLootFilterMode::Accept => &panel.accepted,
    };
    Some(list.contains(&definition?))
}

#[allow(
    clippy::too_many_arguments,
    reason = "the menu reads the row, the session and the pointer at once"
)]
pub(super) fn open(
    mut event: On<PointerClick>,
    rows: Query<(&Row, &Control)>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    windows: Query<&Window, With<PrimaryWindow>>,
    scale: Option<Res<UiScale>>,
    mut state: ResMut<State>,
    mut commands: Commands,
) {
    if event.button != PointerButton::Secondary || !guard.allows(event.entity) {
        return;
    }
    let Ok((row, control)) = rows.get(event.entity) else {
        return;
    };
    if control.generation != state.generation
        || control.revision != state.revision
        || state.amount.is_some()
        || !valid(&owner, &state)
    {
        return;
    }
    let (Some(play), Some(panel)) = (&owner.play, &state.panel) else {
        return;
    };
    let Some(item) = panel
        .rows
        .iter()
        .find(|item| item.handle == row.0 && !item.migration_required)
        .filter(|_| panel.selected && !panel.pending)
    else {
        return;
    };
    event.propagate(false);
    let definition = crate::play::PlayLink::key_definition(&item.definition_key);
    let mut choices = vec![(caption("Retrieve", "Pobierz"), Choice::Retrieve)];
    let mut groups = Vec::new();
    if let Some(definition) = definition {
        groups.push(vec![(
            caption("Cyclopedia", "Cyklopedia"),
            Choice::Cyclopedia(definition),
        )]);
    }
    if panel.actions_selected && state.market_available {
        groups.push(vec![(
            caption("Show in Market", "Pokaż na rynku"),
            Choice::Action(StashRowAction::Market),
        )]);
    }
    if panel.actions_selected && state.loot_available {
        let add = (
            caption("Add to Loot List", "Dodaj do listy łupów"),
            Choice::Action(StashRowAction::LootAdd),
        );
        let remove = (
            caption("Remove from Loot List", "Usuń z listy łupów"),
            Choice::Action(StashRowAction::LootRemove),
        );
        // An unlisted state leaves both to the server.
        groups.push(match listed(play, definition) {
            Some(false) => vec![add],
            Some(true) => vec![remove],
            None => vec![add, remove],
        });
    }
    let mut items = vec![popup::Item::entry(choices[0].0)];
    for group in groups {
        items.push(popup::Item::Separator);
        items.extend(group.iter().map(|(label, _)| popup::Item::entry(*label)));
        choices.extend(group);
    }
    let look = popup::Look {
        font: skins.font.clone(),
        frame: skins.frame.clone(),
        checked: Some(skins.checked.clone()),
        unchecked: Some(skins.unchecked.clone()),
    };
    let cursor = windows
        .single()
        .ok()
        .and_then(Window::cursor_position)
        .unwrap_or_default();
    let (opened, layer) =
        context_menu::spawn(&mut commands, &look, cursor, scale.as_deref(), &items);
    commands.entity(opened.scrim).observe(dismiss);
    for (entity, (_, choice)) in opened.entries.iter().zip(choices) {
        commands
            .entity(*entity)
            .try_insert(Entry {
                generation: state.generation,
                row: row.0,
                choice,
            })
            .observe(choose);
    }
    state.carried_menu = None;
    state.row_menu = Some(row.0);
    if let Some(old) = state.menu.replace(layer) {
        commands.entity(old).despawn();
    }
}

fn dismiss(_event: On<PointerClick>, mut state: ResMut<State>) {
    state.row_menu = None;
}

fn choose(
    event: On<Activate>,
    entries: Query<&Entry>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
) {
    let Ok(entry) = entries.get(event.entity) else {
        return;
    };
    if !guard.allows(event.entity)
        || entry.generation != state.generation
        || state.row_menu != Some(entry.row)
        || !valid(&owner, &state)
    {
        return;
    }
    match entry.choice {
        Choice::Retrieve => {
            let place = state.panel.as_ref().and_then(|panel| {
                visible_rows(panel)
                    .iter()
                    .position(|index| panel.rows[*index].handle == entry.row)
            });
            if let Some(place) = place {
                perform(&owner, &mut state, Kind::Row(place));
            }
        }
        Choice::Cyclopedia(definition) => {
            if let Some(play) = &owner.play
                && play.link.item_catalogue_show(definition)
            {
                play.link.stash_close();
            }
        }
        Choice::Action(action) => {
            if let (Some(play), Some(panel)) = (&owner.play, &state.panel) {
                play.link.stash_row_action(
                    panel,
                    oteryn_client_ui::stash::stash::StashRowIntent {
                        row: entry.row,
                        action,
                    },
                );
            }
        }
    }
    state.row_menu = None;
}

/// The menu ends with the row it was opened on.
pub(super) fn close(mut state: ResMut<State>, mut commands: Commands) {
    if state.row_menu.is_none()
        && let Some(layer) = state.menu.take()
    {
        commands.entity(layer).despawn();
    }
}
