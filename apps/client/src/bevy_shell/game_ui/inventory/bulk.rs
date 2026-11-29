//! Transient destination selection over the retained, ordered container-transfer owner.
use super::*;
use bevy::{input_focus::tab_navigation::TabGroup, ui_widgets::ScrollArea};
use oteryn_client_ui_bevy as source;
use oteryn_session::container_tree::{ContainerPage, ContainerView};
#[derive(Resource, Default)]
struct Picker {
    next: u64,
    pending: Option<Selection>,
    loading: Option<Transfer>,
}
struct Transfer {
    generation: u64,
    source: ContainerView,
    destination: ContainerView,
    move_nested: bool,
    entries: Vec<ItemEntry>,
    total: Option<u16>,
}
struct Selection {
    id: u64,
    generation: u64,
    source: ContainerView,
    destinations: Vec<ContainerView>,
    move_nested: bool,
}
#[derive(Component)]
struct Open {
    generation: u64,
    source: ContainerView,
}
#[derive(Component)]
struct Choice {
    id: u64,
    destination: Option<usize>,
}
#[derive(Component)]
struct Root;
pub(super) fn install(app: &mut App) {
    app.init_resource::<Picker>()
        .add_systems(Update, finish_loading.before(super::view::project))
        .add_systems(
            Update,
            (escape, project).chain().after(super::view::project),
        );
}
// container.qml uses a configuration action in the sidebar header. No item-name/art inference.
pub(super) fn header(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    generation: u64,
    source: &ContainerView,
) {
    if source.browse.is_some() || source.entries.is_empty() {
        return;
    }
    let button = commands
        .spawn((
            source::button(skins.buttons.clone(), 84.),
            Name::new("inventory.bulk.open"),
            Open {
                generation,
                source: source.clone(),
            },
        ))
        .observe(open)
        .id();
    let caption = commands
        .spawn(source::button_caption("Move contents…", skins.font.clone()))
        .id();
    commands.entity(button).add_child(caption);
    commands.entity(parent).add_child(button);
}
fn allowed(owner: &HostOwner) -> bool {
    owner.phase == crate::bevy_shell::owner::Phase::Playing
        && !owner.modal_active()
        && owner
            .play
            .as_ref()
            .is_some_and(|play| !play.view.gameplay_input_blocked(&play.link))
}
fn open(
    event: On<Activate>,
    buttons: Query<&Open>,
    owner: NonSend<HostOwner>,
    ui: Res<InventoryUi>,
    mut picker: ResMut<Picker>,
    guard: ModalGuard,
) {
    if !guard.allows(event.entity)
        || !allowed(&owner)
        || ui.menu.is_some()
        || ui.prompt.is_some()
        || ui.dragged.is_some()
        || picker.loading.is_some()
    {
        return;
    }
    let Ok(button) = buttons.get(event.entity) else {
        return;
    };
    if button.generation != owner.generation() {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    let panel = play.link.container_panel();
    let movement = play.link.item_movement();
    if panel.pending
        || panel.bulk.pending
        || movement.pending
        || movement.dragged.is_some()
        || movement.prompt.is_some()
    {
        return;
    }
    let Some(views) = panel.views else {
        return;
    };
    if !views.views.iter().any(|view| view == &button.source) {
        return;
    }
    let move_nested = ui
        .windows
        .get(&button.source.view_id)
        .is_none_or(|window| window.move_nested);
    let destinations = views
        .views
        .into_iter()
        .filter(|view| {
            view.browse.is_none()
                && view.container_handle != button.source.container_handle
                && !button.source.entries.iter().any(|item| {
                    item.handle == view.container_handle
                        && (move_nested
                            || play.view.scene().container_flag(item.appearance_id) == Some(false))
                })
        })
        .collect::<Vec<_>>();
    if destinations.is_empty() {
        return;
    }
    let Some(id) = picker.next.checked_add(1) else {
        return;
    };
    picker.next = id;
    picker.pending = Some(Selection {
        id,
        generation: owner.generation(),
        source: button.source.clone(),
        destinations,
        move_nested,
    });
}
fn choose(
    event: On<Activate>,
    choices: Query<&Choice>,
    owner: NonSend<HostOwner>,
    mut picker: ResMut<Picker>,
    guard: ModalGuard,
) {
    if !guard.allows(event.entity) || !allowed(&owner) {
        return;
    }
    let Ok(choice) = choices.get(event.entity) else {
        return;
    };
    if picker.pending.as_ref().is_none_or(|selection| {
        selection.id != choice.id || selection.generation != owner.generation()
    }) {
        return;
    }
    let Some(selection) = picker.pending.take() else {
        return;
    };
    if let Some(destination) = choice
        .destination
        .and_then(|index| selection.destinations.get(index))
        && let Some(play) = &owner.play
    {
        let panel = play.link.container_panel();
        if panel.has_all_contents(&selection.source) {
            move_contents(play, &selection.source, destination, selection.move_nested);
        } else if play.link.container_load_contents_page(&selection.source, 0) {
            picker.loading = Some(Transfer {
                generation: selection.generation,
                source: selection.source,
                destination: destination.clone(),
                move_nested: selection.move_nested,
                entries: Vec::new(),
                total: None,
            });
        } else {
            play.link.container_contents_refused();
        }
    }
}
fn move_contents(
    play: &crate::bevy_shell::owner::ActivePlay,
    source: &ContainerView,
    destination: &ContainerView,
    move_nested: bool,
) -> bool {
    if move_nested {
        play.link.container_move_all_bound(source, destination)
    } else {
        play.link
            .container_move_filtered_bound(source, destination, |item| {
                play.view.scene().container_flag(item.appearance_id) == Some(false)
            })
    }
}
fn finish_loading(owner: NonSend<HostOwner>, mut picker: ResMut<Picker>) {
    let Some(transfer) = &picker.loading else {
        return;
    };
    let Some(play) = owner
        .play
        .as_ref()
        .filter(|_| transfer.generation == owner.generation() && allowed(&owner))
    else {
        picker.loading = None;
        return;
    };
    let panel = play.link.container_panel();
    if panel.pending || panel.contents_retry_pending(transfer.source.view_id) {
        return;
    }
    let Some(mut transfer) = picker.loading.take() else {
        return;
    };
    if panel.feedback.is_some() {
        return;
    }
    let page = panel.views.as_ref().and_then(|views| {
        let source = views.views.iter().find(|view| {
            view.view_id == transfer.source.view_id
                && view.container_handle == transfer.source.container_handle
                && view.browse.is_none()
        })?;
        Some((source, panel.contents_page(source)?))
    });
    let Some((source, page)) = page else {
        play.link.container_contents_refused();
        return;
    };
    let ContainerPage {
        offset,
        total,
        page_size,
    } = page;
    if usize::from(offset) != transfer.entries.len()
        || transfer.total.is_some_and(|previous| previous != total)
        || total > u16::from(source.capacity)
        || source.entries.len()
            != usize::from((total.saturating_sub(offset)).min(u16::from(page_size)))
        || source.entries.iter().any(|entry| {
            transfer
                .entries
                .iter()
                .any(|seen| seen.handle == entry.handle)
        })
    {
        play.link.container_contents_refused();
        return;
    }
    transfer.entries.extend_from_slice(&source.entries);
    let next = offset + u16::from(page_size);
    if next < total && play.link.container_load_contents_page(source, next) {
        transfer.total = Some(total);
        picker.loading = Some(transfer);
        return;
    }
    if transfer.entries.len() != usize::from(total)
        || !play.link.container_move_loaded_bound(
            source,
            &transfer.destination,
            page,
            &transfer.entries,
            |item| {
                transfer.move_nested
                    || play.view.scene().container_flag(item.appearance_id) == Some(false)
            },
        )
    {
        play.link.container_contents_refused();
    }
}
fn escape(
    keys: Res<ButtonInput<KeyCode>>,
    roots: Query<Entity, With<Root>>,
    guard: ModalGuard,
    mut picker: ResMut<Picker>,
) {
    if keys.just_pressed(KeyCode::Escape) && roots.iter().any(|entity| guard.allows(entity)) {
        picker.pending = None;
    }
}
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut picker: ResMut<Picker>,
    roots: Query<Entity, With<Root>>,
    mut previous: Local<Option<u64>>,
) {
    if picker
        .pending
        .as_ref()
        .is_some_and(|selection| selection.generation != owner.generation() || !allowed(&owner))
    {
        picker.pending = None;
    }
    let id = picker.pending.as_ref().map(|selection| selection.id);
    if *previous == id {
        return;
    }
    *previous = id;
    for root in &roots {
        commands.entity(root).despawn();
    }
    let Some(selection) = &picker.pending else {
        return;
    };
    let overlay = commands
        .spawn((
            Root,
            super::super::GameModal,
            GlobalZIndex(90),
            Node {
                width: percent(100.),
                height: percent(100.),
                position_type: PositionType::Absolute,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            BackgroundColor(Color::srgba(0., 0., 0., 0.4)),
        ))
        .id();
    let panel = commands
        .spawn((
            ScrollArea,
            TabGroup {
                order: 4,
                modal: true,
            },
            source::frame(skins.frame.clone(), [4., 17., 4., 4.]),
            Node {
                width: px(280.),
                max_width: percent(95.),
                max_height: percent(95.),
                flex_direction: FlexDirection::Column,
                padding: UiRect::axes(px(10.), px(24.)),
                row_gap: px(4.),
                overflow: Overflow::scroll_y(),
                ..default()
            },
        ))
        .id();
    commands.entity(overlay).add_child(panel);
    source::dialog_caption(&mut commands, panel, "Move contents to", skins.font.clone());
    for (index, destination) in selection.destinations.iter().enumerate() {
        // Same truthful fallback as the existing open-container panels.
        let caption = format!(
            "Backpack ({}/{})",
            destination.entries.len(),
            destination.capacity
        );
        button(
            &mut commands,
            &skins,
            panel,
            selection.id,
            Some(index),
            &caption,
        );
    }
    button(&mut commands, &skins, panel, selection.id, None, "Cancel");
}
fn button(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    id: u64,
    destination: Option<usize>,
    caption: &str,
) {
    let button = commands
        .spawn((
            source::button(skins.buttons.clone(), 240.),
            Choice { id, destination },
        ))
        .observe(choose)
        .id();
    if destination.is_some() {
        commands
            .entity(button)
            .insert(Name::new("inventory.bulk.destination"));
    }
    let caption = commands
        .spawn(source::button_caption(caption, skins.font.clone()))
        .id();
    commands.entity(button).add_child(caption);
    commands.entity(parent).add_child(button);
}
