//! The menu of a stash row, opened with the right button or with Ctrl and the left button.
use super::*;
use crate::bevy_shell::{game_ui::hud_panes::context_menu, gameplay_dialogs::popup};
use bevy::picking::{events::PointerClick, pointer::PointerButton};
use popup::{Item, context_caption as caption};

/// An entry of the menu, about the row that it was opened on.
#[derive(Component, Clone, Copy)]
pub struct Choice {
    generation: u64,
    row: [u8; 16],
    /// The server resolves the item for each of these; without one the row is retrieved.
    action: Option<StashRowAction>,
}

pub fn ctrl(keys: Option<&ButtonInput<KeyCode>>) -> bool {
    keys.is_some_and(|keys| keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]))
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

fn rows(row: Choice, state: &State, owner: &HostOwner) -> Vec<(Item, Option<Choice>)> {
    let mut rows = Vec::new();
    let Some(panel) = &state.panel else {
        return rows;
    };
    let Some(item) = panel.rows.iter().find(|item| item.handle == row.row) else {
        return rows;
    };
    if item.quantity > 0 && !item.migration_required {
        rows.push((Item::entry(caption("Retrieve", "Wyjmij")), Some(row)));
    }
    if !panel.actions_selected || item.migration_required {
        return rows;
    }
    let mut group = |entries: &[(StashRowAction, &str)]| {
        if !rows.is_empty() {
            rows.push((Item::Separator, None));
        }
        for (action, label) in entries {
            let action = Some(*action);
            rows.push((Item::entry(*label), Some(Choice { action, ..row })));
        }
    };
    let inspection = owner
        .play
        .as_ref()
        .is_some_and(|play| play.link.inspection_panel().selected);
    if inspection {
        group(&[(StashRowAction::Inspect, caption("Cyclopedia", "Cyklopedia"))]);
    }
    if state.market_available && item.can_open_market() {
        let label = caption("Show in Market", "Pokaż na rynku");
        group(&[(StashRowAction::Market, label)]);
    }
    if state.loot_available {
        let add = (
            StashRowAction::LootAdd,
            caption("Add to Loot List", "Dodaj do listy łupów"),
        );
        let remove = (
            StashRowAction::LootRemove,
            caption("Remove from Loot List", "Usuń z listy łupów"),
        );
        let definition = crate::play::PlayLink::key_definition(&item.definition_key);
        // An unknown list or item leaves both to the server.
        match owner
            .play
            .as_ref()
            .and_then(|play| listed(play, definition))
        {
            Some(false) => group(&[add]),
            Some(true) => group(&[remove]),
            None => group(&[add, remove]),
        }
    }
    rows
}

/// The held keys and what draws the menu.
pub type Look<'w> = (
    Option<Res<'w, ButtonInput<KeyCode>>>,
    Res<'w, Skins>,
    Option<Res<'w, UiScale>>,
);

pub fn open(
    mut event: On<PointerClick>,
    clicked: Query<(&Row, &Control)>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    state: Res<State>,
    (keys, skins, scale): Look<'_>,
    mut commands: Commands,
) {
    let wanted = event.button == PointerButton::Secondary
        || event.button == PointerButton::Primary && ctrl(keys.as_deref());
    if !wanted || !guard.allows(event.entity) {
        return;
    }
    let Ok((row, control)) = clicked.get(event.entity) else {
        return;
    };
    if control.generation != state.generation
        || control.revision != state.revision
        || state.amount.is_some()
        || !valid(&owner, &state)
        || !state
            .panel
            .as_ref()
            .is_some_and(|panel| panel.selected && !panel.pending)
    {
        return;
    }
    event.propagate(false);
    let row = Choice {
        generation: state.generation,
        row: row.0,
        action: None,
    };
    let rows = rows(row, &state, &owner);
    if !rows.is_empty() {
        let place = (event.pointer.location().position, scale.as_deref());
        context_menu::open_with(&mut commands, &skins, place, rows, choose);
    }
}

fn choose(
    event: On<Activate>,
    choices: Query<&Choice>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
) {
    let Ok(choice) = choices.get(event.entity) else {
        return;
    };
    if choice.generation != state.generation {
        return;
    }
    let kind = match choice.action {
        Some(action) => Some(Kind::RowAction(choice.row, action)),
        None => state.panel.as_ref().and_then(|panel| {
            visible_rows(panel)
                .into_iter()
                .position(|index| {
                    panel
                        .rows
                        .get(index)
                        .is_some_and(|item| item.handle == choice.row)
                })
                .map(Kind::Row)
        }),
    };
    if let Some(kind) = kind {
        perform(&owner, &mut state, kind);
    }
}
