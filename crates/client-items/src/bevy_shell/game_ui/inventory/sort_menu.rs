//! The menu button in the title of a container window (`showContainersContextMenu` of `game_containers`).
use super::super::container_tools::{ToolUi, sort_container};
use super::*;
use crate::bevy_shell::{
    game_ui::hud_panes::context_menu,
    gameplay_dialogs::popup::{Item, context_caption},
};
use bevy::ui::{InteractionDisabled, UiGlobalTransform};
use oteryn_client_runtime::container_sort::SortKey;
use oteryn_session::{ItemHandle, container_tree::ContainerView};

/// The menu button in the title of a container window.
#[derive(Component)]
pub struct Launch {
    pub generation: u64,
    pub view: u8,
    pub handle: ItemHandle,
}
#[derive(Clone, Copy)]
enum Kind {
    Sort(SortKey, bool),
    ContainersFirst,
    Nested,
    Manual,
    MoveContents,
    MoveNested,
}
#[derive(Component)]
pub struct Entry {
    generation: u64,
    view: u8,
    handle: ItemHandle,
    kind: Kind,
}

fn playing(owner: &HostOwner, generation: u64) -> Option<&super::super::super::owner::ActivePlay> {
    if generation != owner.generation() || owner.modal_active() {
        return None;
    }
    owner
        .play
        .as_ref()
        .filter(|play| !play.view.gameplay_input_blocked(&play.link))
}
fn container(
    play: &super::super::super::owner::ActivePlay,
    id: (u8, ItemHandle),
) -> Option<ContainerView> {
    play.link
        .container_panel()
        .views?
        .views
        .into_iter()
        .find(|view| (view.view_id, view.container_handle) == id && view.browse.is_none())
}

pub fn open(
    event: On<Activate>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut ui: ResMut<InventoryUi>,
    buttons: Query<(
        &Launch,
        Has<InteractionDisabled>,
        &ComputedNode,
        &UiGlobalTransform,
    )>,
    (skins, scale): (Res<Skins>, Option<Res<UiScale>>),
    mut commands: Commands,
) {
    let Ok((launch, false, node, place)) = buttons.get(event.entity) else {
        return;
    };
    let Some(play) = playing(&owner, launch.generation).filter(|_| guard.allows(event.entity))
    else {
        return;
    };
    let Some(view) = container(play, (launch.view, launch.handle)) else {
        return;
    };
    // The check starts from the saved option and keeps the player's choice until that changes.
    let option = owner.settings.preferences.gameplay.sort_recursive;
    let choices = ui.choices();
    if ui.sort_seeded != Some((launch.generation, option)) {
        ui.sort_seeded = Some((launch.generation, option));
        let chosen = choices.nested.filter(|(under, _)| *under == option);
        play.link
            .seed_container_sort_recursive(chosen.map_or(option, |(_, nested)| nested));
    }
    let mode = play.link.container_manual_sort_mode();
    let nested = play.link.container_sort_panel().fields[3] == "1";
    let (first, move_nested) = ui
        .windows
        .get(&launch.view)
        .map_or((false, false), |window| {
            (window.containers_first, window.move_nested)
        });
    let entry = |kind| Entry {
        generation: launch.generation,
        view: launch.view,
        handle: launch.handle,
        kind,
    };
    let panel = play.link.container_sort_panel();
    let sorting = |kind| {
        let ready = match kind {
            Kind::Sort(..) => panel.selected && !panel.pending,
            // An answer that is still awaited keeps the nested choice as it was sent.
            Kind::Nested => !panel.pending,
            _ => true,
        };
        (!mode.active() && ready).then(|| entry(kind))
    };
    let order = choices.order;
    let mut rows = Vec::new();
    for (key, [up, down]) in [
        (
            SortKey::Name,
            [
                ("Sort Ascending by Name", "Sortuj rosnąco według nazwy"),
                ("Sort Descending by Name", "Sortuj malejąco według nazwy"),
            ],
        ),
        (
            SortKey::Weight,
            [
                ("Sort Ascending by Weight", "Sortuj rosnąco według wagi"),
                ("Sort Descending by Weight", "Sortuj malejąco według wagi"),
            ],
        ),
        (
            SortKey::Expiry,
            [
                ("Sort Ascending by Expiry", "Sortuj rosnąco według czasu"),
                ("Sort Descending by Expiry", "Sortuj malejąco według czasu"),
            ],
        ),
        (
            SortKey::StackSize,
            [
                (
                    "Sort Ascending by Stack Size",
                    "Sortuj rosnąco według ilości",
                ),
                (
                    "Sort Descending by Stack Size",
                    "Sortuj malejąco według ilości",
                ),
            ],
        ),
    ] {
        for ((en, pl), descending) in [(up, false), (down, true)] {
            rows.push((
                Item::check(context_caption(en, pl), order == Some((key, descending))),
                sorting(Kind::Sort(key, descending)),
            ));
        }
    }
    rows.push((Item::Separator, None));
    rows.push((
        Item::check(
            context_caption("Sort Containers First", "Najpierw pojemniki"),
            first,
        ),
        sorting(Kind::ContainersFirst),
    ));
    rows.push((
        Item::check(
            context_caption("Sort Nested Containers", "Sortuj zagnieżdżone pojemniki"),
            nested,
        ),
        sorting(Kind::Nested),
    ));
    if mode.selected {
        rows.push((
            Item::check(
                context_caption("Use Manual Sort Mode", "Ręczne układanie"),
                mode.active(),
            ),
            Some(entry(Kind::Manual)),
        ));
    }
    rows.push((Item::Separator, None));
    rows.push((
        Item::entry(context_caption(
            "Move Contents to 'Obtain' Containers",
            "Przenieś zawartość do pojemników na łupy",
        )),
        (!view.entries.is_empty()).then(|| entry(Kind::MoveContents)),
    ));
    rows.push((
        Item::check(
            context_caption("Move Nested Containers", "Przenoś zagnieżdżone pojemniki"),
            move_nested,
        ),
        Some(entry(Kind::MoveNested)),
    ));
    let kinds: Vec<_> = rows
        .iter()
        .filter_map(|(_, entry)| entry.as_ref().map(|entry: &Entry| entry.kind))
        .collect();
    let scale = scale.as_deref();
    let at = context_menu::below(node, place, scale);
    let opened = context_menu::open(&mut commands, &skins, (at, scale), rows);
    for (entity, kind) in opened.entries.into_iter().zip(kinds) {
        let name = match kind {
            // `bulk` shows the destinations.
            Kind::MoveContents => {
                bulk::entry(&mut commands, entity, launch.generation, &view);
                continue;
            }
            Kind::Sort(..) => "sort",
            Kind::ContainersFirst => "containers-first",
            Kind::Nested => "sort-nested",
            Kind::Manual => "manual-sort",
            Kind::MoveNested => "move-nested",
        };
        commands
            .entity(entity)
            .try_insert(Name::new(format!(
                "inventory.container.{}.{name}",
                launch.view
            )))
            .observe(choose);
    }
}

fn choose(
    event: On<Activate>,
    guard: ModalGuard,
    entries: Query<&Entry>,
    owner: NonSend<HostOwner>,
    mut ui: ResMut<InventoryUi>,
    tool: Option<ResMut<ToolUi>>,
) {
    let Ok(entry) = entries.get(event.entity) else {
        return;
    };
    let Some(play) = playing(&owner, entry.generation).filter(|_| guard.allows(event.entity))
    else {
        return;
    };
    let id = (entry.view, entry.handle);
    let Some(view) = container(play, id) else {
        return;
    };
    let mode = play.link.container_manual_sort_mode();
    match entry.kind {
        Kind::Sort(key, descending) => {
            let panel = play.link.container_sort_panel();
            if mode.active() || !panel.selected || panel.pending {
                return;
            }
            let recursive = panel.fields[3] == "1";
            if recursive && owner.settings.preferences.gameplay.warn_recursive_sort {
                if let Some(mut tool) = tool {
                    tool.confirm_sort(play, entry.generation, id, (key, descending));
                }
                return;
            }
            let first = ui.containers_first(entry.view, entry.handle);
            sort_container(play, entry.view, (key, descending), (recursive, first));
            ui.choose(&owner, |choices| choices.order = Some((key, descending)));
        }
        Kind::Nested if !mode.active() => {
            let on = play.link.container_sort_panel().fields[3] == "1";
            play.link.container_sort_edit(3, u8::from(!on).to_string());
            let option = owner.settings.preferences.gameplay.sort_recursive;
            ui.choose(&owner, |choices| choices.nested = Some((option, !on)));
        }
        // The same per-session mode as the ToggleManualSortMode hotkey (Shift+S).
        Kind::Manual if mode.selected => {
            play.link.toggle_container_manual_sort();
        }
        Kind::ContainersFirst if !mode.active() => {
            let first = !ui.window(&view).containers_first;
            for window in ui.windows.values_mut() {
                window.containers_first = first;
            }
            ui.choose(&owner, |choices| choices.containers_first = first);
        }
        Kind::MoveNested => {
            let nested = !ui.window(&view).move_nested;
            for window in ui.windows.values_mut() {
                window.move_nested = nested;
            }
            ui.choose(&owner, |choices| choices.move_nested = nested);
        }
        Kind::MoveContents | Kind::Nested | Kind::Manual | Kind::ContainersFirst => {}
    }
}
