//! Transient destination selection over the retained, ordered container-transfer owner.
use super::*;
use crate::bevy_shell::gameplay_dialogs::popup::context_caption;
use crate::bevy_shell::ui::sheet;
use crate::play::feature_0602_managed_container_move::protocol::Status;
use bevy::{input_focus::tab_navigation::TabGroup, ui_widgets::ScrollArea};
use oteryn_client_ui_bevy as source;
use oteryn_session::container_tree::{ContainerPage, ContainerView};
#[derive(Resource, Default)]
pub struct Picker {
    next: u64,
    pub pending: Option<Selection>,
    loading: Option<Transfer>,
}
struct Transfer {
    generation: u64,
    logout_generation: u64,
    source: ContainerView,
    destination: ContainerView,
    move_nested: bool,
    entries: Vec<ItemEntry>,
    total: Option<u16>,
}
pub struct Selection {
    pub id: u64,
    pub generation: u64,
    logout_generation: u64,
    pub source: ContainerView,
    destinations: Vec<ContainerView>,
    /// One button caption per destination: its window title.
    captions: Vec<String>,
    move_nested: bool,
    managed_available: bool,
    managed: bool,
}
#[derive(Component)]
pub struct Open {
    pub generation: u64,
    pub source: ContainerView,
}
#[derive(Component)]
struct Choice {
    id: u64,
    destination: Destination,
}
#[derive(Clone, Copy)]
pub enum Destination {
    Open(usize),
    Managed,
    Confirm,
    Cancel,
}
#[derive(Component)]
pub struct Root;
pub fn install(app: &mut App) {
    app.init_resource::<Picker>()
        .add_systems(Update, finish_loading.before(super::view::project))
        .add_systems(
            Update,
            (escape, confirm_unasked, project)
                .chain()
                .after(super::view::project),
        );
}
/// Makes the menu entry `entity` ask where the contents of `source` go.
pub fn entry(commands: &mut Commands, entity: Entity, generation: u64, source: &ContainerView) {
    commands
        .entity(entity)
        .try_insert((
            Name::new("inventory.bulk.open"),
            Open {
                generation,
                source: source.clone(),
            },
        ))
        .observe(open);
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
    if let Ok(button) = buttons.get(event.entity)
        && guard.allows(event.entity)
    {
        begin(&owner, &ui, &mut picker, button.generation, &button.source);
    }
}
/// Asks where the contents of this container go.
fn begin(
    owner: &HostOwner,
    ui: &InventoryUi,
    picker: &mut Picker,
    generation: u64,
    source: &ContainerView,
) {
    if !allowed(owner)
        || ui.menu.is_some()
        || ui.prompt.is_some()
        || ui.dragged.is_some()
        || picker.loading.is_some()
    {
        return;
    }
    if generation != owner.generation() {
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
    let Some(views) = &panel.views else {
        return;
    };
    if !views.views.iter().any(|view| view == source) {
        return;
    }
    let move_nested = ui
        .windows
        .get(&source.view_id)
        .is_some_and(|window| window.move_nested);
    // A container cannot move into itself, so what lies below a moved container is no target.
    let moved_below = |view: &ContainerView| {
        let mut handle = view.container_handle;
        let mut parent = view.parent_handle;
        for _ in 0..=views.views.len() {
            if source.entries.iter().any(|item| {
                item.handle == handle
                    && (move_nested
                        || play.view.scene().container_flag(item.appearance_id) == Some(false))
            }) || (move_nested && parent == Some(source.container_handle))
            {
                return true;
            }
            let Some(next) = parent else {
                return false;
            };
            handle = next;
            parent = views
                .views
                .iter()
                .find(|view| view.container_handle == next)
                .and_then(|view| view.parent_handle);
        }
        false
    };
    let destinations = views
        .views
        .iter()
        .filter(|view| {
            view.browse.is_none()
                && view.container_handle != source.container_handle
                && !moved_below(view)
        })
        .cloned()
        .collect::<Vec<_>>();
    let managed_available = play.link.managed_move_available();
    if destinations.is_empty() && !managed_available {
        play.link.action_bar_notice(context_caption(
            "Open another container first.",
            "Najpierw otwórz drugi pojemnik.",
        ));
        return;
    }
    let Some(id) = picker.next.checked_add(1) else {
        return;
    };
    picker.next = id;
    picker.pending = Some(Selection {
        id,
        generation: owner.generation(),
        logout_generation: play.link.logout_generation(),
        source: source.clone(),
        captions: captions(&destinations, &panel, ui),
        destinations,
        move_nested,
        managed_available,
        managed: false,
    });
}
/// Window titles with the fill count; a repeated title also carries its window number.
fn captions(
    destinations: &[ContainerView],
    panel: &oteryn_client_ui::container_tree::ContainerPanel,
    ui: &InventoryUi,
) -> Vec<String> {
    let names: Vec<_> = destinations
        .iter()
        .map(|view| {
            ui.windows
                .get(&view.view_id)
                .and_then(|window| window.name.clone())
                .unwrap_or_else(|| lfmt!("Container #{}", view.view_id + 1))
        })
        .collect();
    destinations
        .iter()
        .zip(&names)
        .map(|(view, name)| {
            let total = panel
                .page(view)
                .map_or(view.entries.len(), |page| usize::from(page.total));
            let number = if names.iter().filter(|other| *other == name).count() > 1 {
                format!(" #{}", view.view_id + 1)
            } else {
                String::new()
            };
            format!("{name}{number} ({total}/{})", view.capacity)
        })
        .collect()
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
        selection.id != choice.id
            || selection.generation != owner.generation()
            || owner
                .play
                .as_ref()
                .is_none_or(|play| selection.logout_generation != play.link.logout_generation())
    }) {
        return;
    }
    if matches!(
        choice.destination,
        Destination::Managed | Destination::Confirm
    ) {
        let (Some(selection), Some(play)) = (&mut picker.pending, &owner.play) else {
            return;
        };
        let confirm = matches!(choice.destination, Destination::Confirm);
        if (confirm && selection.managed)
            || (!confirm && selection.managed_available && !selection.managed)
        {
            if play.link.managed_move(
                selection.id,
                selection.source.container_handle,
                selection.move_nested,
                confirm,
            ) {
                selection.managed = true;
            } else {
                picker.pending = None;
            }
        }
        return;
    }
    let Some(selection) = picker.pending.take() else {
        return;
    };
    if let Destination::Open(index) = choice.destination
        && !selection.managed
        && let Some(destination) = selection.destinations.get(index)
        && let Some(play) = &owner.play
    {
        let panel = play.link.container_panel();
        if panel.has_all_contents(&selection.source) {
            move_contents(play, &selection.source, destination, selection.move_nested);
        } else if play.link.container_load_contents_page(&selection.source, 0) {
            picker.loading = Some(Transfer {
                generation: selection.generation,
                logout_generation: selection.logout_generation,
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
    let Some(play) = owner.play.as_ref().filter(|play| {
        transfer.generation == owner.generation()
            && transfer.logout_generation == play.link.logout_generation()
            && allowed(&owner)
    }) else {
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
/// The player asked for no question: the preview is confirmed as it comes. The state of the move
/// leaves the preview with that, so each one is confirmed only once. While another step is still
/// unanswered the question stays, and the next frame tries again.
fn confirm_unasked(owner: NonSend<HostOwner>, picker: Res<Picker>) {
    if owner.settings.preferences.gameplay.confirm_managed_move || !allowed(&owner) {
        return;
    }
    let (Some(selection), Some(play)) = (&picker.pending, &owner.play) else {
        return;
    };
    if selection.managed
        && selection.generation == owner.generation()
        && selection.logout_generation == play.link.logout_generation()
        && matches!(
            play.link.managed_move_status(selection.id),
            Some(Status::Preview { .. })
        )
    {
        play.link.managed_move(
            selection.id,
            selection.source.container_handle,
            selection.move_nested,
            true,
        );
    }
}
pub fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut picker: ResMut<Picker>,
    roots: Query<Entity, With<Root>>,
    mut previous: Local<Option<(u64, Option<Status>)>>,
) {
    if picker.pending.as_ref().is_some_and(|selection| {
        selection.generation != owner.generation()
            || !allowed(&owner)
            || owner
                .play
                .as_ref()
                .is_none_or(|play| selection.logout_generation != play.link.logout_generation())
    }) {
        picker.pending = None;
    }
    let status = picker
        .pending
        .as_ref()
        .filter(|selection| selection.managed)
        .and_then(|selection| owner.play.as_ref()?.link.managed_move_status(selection.id));
    let id = picker
        .pending
        .as_ref()
        .map(|selection| (selection.id, status));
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
            GlobalZIndex(150),
            sheet::named("item_bulk.overlay"),
            sheet::background("item_bulk.overlay"),
        ))
        .id();
    let panel = commands
        .spawn((
            ScrollArea,
            TabGroup {
                order: 4,
                modal: true,
            },
            crate::bevy_shell::game_ui::dialog::dialog_frame(skins.frame.clone()),
            sheet::named("item_bulk.panel"),
        ))
        .id();
    commands.entity(overlay).add_child(panel);
    if selection.managed {
        let (caption, close) = match status {
            Some(Status::Previewing) => ("Requesting move preview…".into(), "Cancel"),
            Some(Status::Preview { stacks, .. }) => {
                let caption = if selection.move_nested {
                    format!(
                        "Move {stacks} stacks to managed destinations? Includes nested contents."
                    )
                } else {
                    format!("Move {stacks} stacks to managed destinations?")
                };
                button(
                    &mut commands,
                    &skins,
                    panel,
                    selection.id,
                    Destination::Confirm,
                    "Confirm move",
                );
                (caption, "Cancel")
            }
            Some(Status::Confirming) => ("Moving contents…".into(), "Close"),
            Some(Status::Moved(stacks)) => (format!("Moved {stacks} stacks."), "Close"),
            Some(Status::Uncertain) => (
                tr!(
                    "Check both locations before moving the item again. It may already have moved."
                )
                .into(),
                "Close",
            ),
            Some(Status::Refused) | None => ("Sorry, not possible.".into(), "Close"),
        };
        let label = commands
            .spawn((
                Text::new(caption),
                TextFont {
                    font: skins.font.clone().into(),
                    font_size: FontSize::Px(13.),
                    ..default()
                },
            ))
            .id();
        commands.entity(panel).insert_children(0, &[label]);
        button(
            &mut commands,
            &skins,
            panel,
            selection.id,
            Destination::Cancel,
            close,
        );
        return;
    }
    source::dialog_caption(&mut commands, panel, "Move contents to", skins.font.clone());
    if selection.managed_available {
        button(
            &mut commands,
            &skins,
            panel,
            selection.id,
            Destination::Managed,
            "Managed destinations",
        );
    }
    for (index, caption) in selection.captions.iter().enumerate() {
        button(
            &mut commands,
            &skins,
            panel,
            selection.id,
            Destination::Open(index),
            caption,
        );
    }
    button(
        &mut commands,
        &skins,
        panel,
        selection.id,
        Destination::Cancel,
        "Cancel",
    );
}
pub fn button(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    id: u64,
    destination: Destination,
    caption: &str,
) {
    let button = commands
        .spawn((
            source::button(skins.buttons.clone(), 240.),
            Choice { id, destination },
        ))
        .observe(choose)
        .id();
    if matches!(destination, Destination::Open(_)) {
        commands
            .entity(button)
            .try_insert(Name::new("inventory.bulk.destination"));
    }
    let caption = commands
        .spawn(source::button_caption(caption, skins.font.clone()))
        .id();
    commands.entity(button).add_child(caption);
    commands.entity(parent).add_child(button);
}
