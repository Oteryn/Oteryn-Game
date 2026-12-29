//! The menu of a container window (`showContainersContextMenu` in `containers.lua`).
use super::super::hud_panes::context_menu;
use super::*;
use crate::bevy_shell::{controls::ContainerTool, gameplay_dialogs::popup};
use bevy::{picking::events::PointerClick, window::PrimaryWindow};
use oteryn_client_runtime::container_sort::{Request, SortKey};
use oteryn_session::{ItemHandle, container_tree::ContainerView};

/// The menu button in the title of the window of one container.
#[derive(Component, Clone, Copy)]
pub(super) struct MenuButton {
    pub generation: u64,
    pub view: u8,
    pub handle: ItemHandle,
}
#[derive(Resource, Default)]
pub(super) struct OpenMenu(pub(super) Option<Entity>);
#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    Sort(SortKey, bool),
    ContainersFirst,
    Nested,
    Manual,
    MoveContents,
    MoveNested,
}
#[derive(Component, Clone, Copy)]
struct Entry {
    button: MenuButton,
    choice: Choice,
}

pub(super) fn install(app: &mut App) {
    app.init_resource::<OpenMenu>()
        .add_systems(Update, close.after(super::view::project));
}

/// The container this button belongs to, while it is still shown there.
fn current(button: MenuButton, owner: &HostOwner) -> Option<ContainerView> {
    if owner.generation() != button.generation
        || owner.phase != crate::bevy_shell::owner::Phase::Playing
        || owner.modal_active()
    {
        return None;
    }
    let play = owner.play.as_ref()?;
    if play.view.gameplay_input_blocked(&play.link) {
        return None;
    }
    play.link
        .container_panel()
        .views?
        .views
        .into_iter()
        .find(|view| {
            view.view_id == button.view
                && view.container_handle == button.handle
                && view.browse.is_none()
        })
}

fn rows(
    view: &ContainerView,
    window: Option<&presentation::Window>,
    link: &crate::play::PlayLink,
    recursive: bool,
) -> Vec<(popup::Item, Option<Choice>)> {
    use popup::context_caption as caption;
    let manual = link.container_manual_sort_mode();
    let mut rows = Vec::new();
    if link.container_sort_panel().selected {
        for (label, key, descending) in [
            (
                caption("Sort Ascending by Name", "Sortuj rosnąco wg nazwy"),
                SortKey::Name,
                false,
            ),
            (
                caption("Sort Descending by Name", "Sortuj malejąco wg nazwy"),
                SortKey::Name,
                true,
            ),
            (
                caption("Sort Ascending by Weight", "Sortuj rosnąco wg wagi"),
                SortKey::Weight,
                false,
            ),
            (
                caption("Sort Descending by Weight", "Sortuj malejąco wg wagi"),
                SortKey::Weight,
                true,
            ),
            (
                caption("Sort Ascending by Expiry", "Sortuj rosnąco wg ważności"),
                SortKey::Expiry,
                false,
            ),
            (
                caption("Sort Descending by Expiry", "Sortuj malejąco wg ważności"),
                SortKey::Expiry,
                true,
            ),
            (
                caption("Sort Ascending by Stack Size", "Sortuj rosnąco wg ilości"),
                SortKey::StackSize,
                false,
            ),
            (
                caption("Sort Descending by Stack Size", "Sortuj malejąco wg ilości"),
                SortKey::StackSize,
                true,
            ),
        ] {
            rows.push((
                popup::Item::entry(label),
                Some(Choice::Sort(key, descending)),
            ));
        }
        rows.push((popup::Item::Separator, None));
    }
    if !manual.active() {
        rows.push((
            popup::Item::check(
                caption("Sort Containers First", "Pojemniki na początku"),
                window.is_some_and(|window| window.containers_first),
            ),
            Some(Choice::ContainersFirst),
        ));
        if link.container_sort_panel().selected {
            rows.push((
                popup::Item::check(
                    caption("Sort Nested Containers", "Sortuj też zawarte pojemniki"),
                    recursive,
                ),
                Some(Choice::Nested),
            ));
        }
    }
    if manual.selected {
        rows.push((
            popup::Item::check(
                caption("Use Manual Sort Mode", "Tryb ręcznego układania"),
                manual.active(),
            ),
            Some(Choice::Manual),
        ));
    }
    rows.push((popup::Item::Separator, None));
    if !view.entries.is_empty() {
        rows.push((
            popup::Item::entry(caption("Move Contents ...", "Przenieś zawartość…")),
            Some(Choice::MoveContents),
        ));
    }
    rows.push((
        popup::Item::check(
            caption("Move Nested Containers", "Przenoś zawarte pojemniki"),
            window.is_none_or(|window| window.move_nested),
        ),
        Some(Choice::MoveNested),
    ));
    rows
}

// The menu reads the owner, the window state and where the cursor stands.
#[allow(clippy::too_many_arguments)]
pub(super) fn open(
    event: On<Activate>,
    guard: ModalGuard,
    buttons: Query<&MenuButton>,
    owner: NonSend<HostOwner>,
    ui: Res<InventoryUi>,
    skins: Res<Skins>,
    windows: Query<&Window, With<PrimaryWindow>>,
    scale: Option<Res<UiScale>>,
    mut menu: ResMut<OpenMenu>,
    mut commands: Commands,
) {
    if !guard.allows(event.entity)
        || ui.menu.is_some()
        || ui.prompt.is_some()
        || ui.dragged.is_some()
    {
        return;
    }
    let Ok(button) = buttons.get(event.entity).copied() else {
        return;
    };
    let (Some(view), Some(play)) = (current(button, &owner), &owner.play) else {
        return;
    };
    if let Some(old) = menu.0.take() {
        commands.entity(old).despawn();
    }
    let recursive = owner.settings.preferences.gameplay.sort_recursive;
    let rows = rows(&view, ui.windows.get(&button.view), &play.link, recursive);
    let items: Vec<_> = rows.iter().map(|(item, _)| item.clone()).collect();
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
    for (entity, choice) in opened
        .entries
        .iter()
        .zip(rows.iter().filter_map(|(_, choice)| *choice))
    {
        commands
            .entity(*entity)
            .try_insert(Entry { button, choice })
            .observe(choose);
        let name = match choice {
            Choice::ContainersFirst => "containers-first",
            Choice::MoveNested => "move-nested",
            Choice::Nested => "sort-nested",
            Choice::Manual => "manual-sort",
            Choice::Sort(..) => "sort",
            Choice::MoveContents => {
                bulk::entry(&mut commands, *entity, button.generation, &view);
                continue;
            }
        };
        commands.entity(*entity).try_insert(Name::new(format!(
            "inventory.container.{}.{name}",
            button.view
        )));
    }
    menu.0 = Some(layer);
}

fn dismiss(_event: On<PointerClick>, mut menu: ResMut<OpenMenu>, mut commands: Commands) {
    if let Some(layer) = menu.0.take() {
        commands.entity(layer).despawn();
    }
}

/// Escape closes the menu; so does the end of the container it belongs to.
fn close(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    owner: NonSend<HostOwner>,
    entries: Query<&Entry>,
    mut menu: ResMut<OpenMenu>,
    mut commands: Commands,
) {
    let Some(layer) = menu.0 else { return };
    if keys.is_some_and(|keys| keys.just_pressed(KeyCode::Escape))
        || entries
            .iter()
            .any(|entry| current(entry.button, &owner).is_none())
    {
        commands.entity(layer).despawn();
        menu.0 = None;
    }
}

fn choose(
    event: On<Activate>,
    guard: ModalGuard,
    entries: Query<&Entry>,
    mut owner: NonSendMut<HostOwner>,
    mut ui: ResMut<InventoryUi>,
    mut menu: ResMut<OpenMenu>,
    mut commands: Commands,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let Ok(Entry { button, choice }) = entries.get(event.entity).copied() else {
        return;
    };
    if let Some(layer) = menu.0.take() {
        commands.entity(layer).despawn();
    }
    if current(button, &owner).is_none() {
        return;
    }
    let Some(play) = &owner.play else { return };
    let link = &play.link;
    match choice {
        Choice::Sort(key, descending) => {
            // A sort choice ends the manual mode.
            if link.container_manual_sort_active() {
                link.toggle_container_manual_sort();
            }
            let recursive = owner.settings.preferences.gameplay.sort_recursive;
            if recursive && owner.settings.preferences.gameplay.warn_recursive_sort {
                // The sort window asks before it sorts nested containers.
                owner.request_container_tool(
                    ContainerTool::Sort,
                    None,
                    Some((button.view, button.handle)),
                );
                return;
            }
            let request = Request {
                view: button.view,
                key,
                descending,
                recursive,
            };
            let Some(bytes) = request.encode() else {
                return;
            };
            for (index, value) in bytes.into_iter().enumerate() {
                link.container_sort_edit(index, value.to_string());
            }
            link.container_sort_request(oteryn_client_ui::container_sort::Intent::Sort);
        }
        Choice::Nested => {
            // The menu keeps the option (`g_settings.setNode('containers', ...)`).
            let mut values = owner.settings.preferences.clone();
            values.gameplay.sort_recursive = !values.gameplay.sort_recursive;
            owner.settings.accept(values);
        }
        Choice::Manual => {
            link.toggle_container_manual_sort();
        }
        Choice::ContainersFirst | Choice::MoveNested => {
            if let Some(window) = ui
                .windows
                .get_mut(&button.view)
                .filter(|window| window.handle == button.handle)
            {
                if choice == Choice::MoveNested {
                    window.move_nested = !window.move_nested;
                } else {
                    window.containers_first = !window.containers_first;
                }
            }
        }
        // `bulk::open` on the same entry shows the destinations.
        Choice::MoveContents => {}
    }
}
