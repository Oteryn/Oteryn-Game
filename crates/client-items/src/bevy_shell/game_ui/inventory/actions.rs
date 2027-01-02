use super::extras::ItemExtras;
use super::*;
use crate::bevy_shell::game_ui::modal::ModalGuard;
use bevy::picking::events::{PointerDragDrop, PointerDragStart};
pub(super) fn escape(
    guard: ModalGuard,
    overlays: Query<Entity, (With<super::super::GameModal>, With<super::view::Projection>)>,
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
    owner: NonSend<HostOwner>,
    mut ui: ResMut<InventoryUi>,
) {
    let server_modal = owner
        .play
        .as_ref()
        .is_some_and(|play| play.link.server_modal_active());
    let allowed = guard.allows_focus(None) || overlays.iter().any(|entity| guard.allows(entity));
    if keys.just_pressed(KeyCode::Escape) && !server_modal && allowed {
        ui.menu = None;
        ui.stow = None;
        if let Some(play) = &owner.play {
            if play.link.item_movement().prompt.is_some() {
                play.link.item_move_confirm(None);
            }
            play.link.item_drag_abort();
        }
        ui.stow = None;
        ui.dragged = None;
    }
    if ui.looked_with_both && !buttons.any_pressed([MouseButton::Left, MouseButton::Right]) {
        ui.looked_with_both = false;
    }
    let lost_focus = windows.single().is_ok_and(|window| !window.focused);
    if ui.dragged.is_some_and(|slot| {
        !buttons.pressed(MouseButton::Left)
            || lost_focus
            || server_modal
            || slot.current_item(&owner).is_none()
    }) {
        if let Some(play) = &owner.play {
            play.link.item_drag_abort();
        }
        ui.dragged = None;
    }
}
pub fn select(
    event: On<Activate>,
    guard: ModalGuard,
    slots: Query<&Slot>,
    owner: NonSend<HostOwner>,
    mut ui: ResMut<InventoryUi>,
) {
    if !guard.allows(event.entity) {
        return;
    }
    if ui.prompt.is_none()
        && ui.menu.is_none()
        && let Ok(slot) = slots.get(event.entity)
    {
        select_slot(*slot, &owner, &mut ui);
    }
}
pub fn drag_start(
    event: On<PointerDragStart>,
    guard: ModalGuard,
    slots: Query<&Slot>,
    owner: NonSend<HostOwner>,
    mut ui: ResMut<InventoryUi>,
    capture: super::world_drag::DropCapture,
) {
    if !guard.allows(event.entity) {
        return;
    }
    if event.button == bevy::picking::pointer::PointerButton::Primary
        && ui.prompt.is_none()
        && ui.menu.is_none()
        && let Ok(slot) = slots.get(event.entity)
        && capture.admits_source(*slot, event.pointer.id, event.original_event_target())
    {
        begin_slot(*slot, &owner, &mut ui);
    }
}
pub fn drag_drop(
    event: On<PointerDragDrop>,
    guard: ModalGuard,
    slots: Query<&Slot>,
    owner: NonSend<HostOwner>,
    mut ui: ResMut<InventoryUi>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut capture: super::world_drag::DropCapture,
) {
    if !guard.allows(event.entity) {
        return;
    }
    if event.button != bevy::picking::pointer::PointerButton::Primary
        || !capture.matches_pointer(event.pointer.id)
    {
        return;
    }
    if let Ok(target) = slots.get(event.entity) {
        if !capture.slot(&event, &owner, *target) {
            return;
        }
        if let Ok(source) = slots.get(event.dropped) {
            let ctrl = keys
                .as_ref()
                .is_some_and(|k| k.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]));
            let shift = keys
                .as_ref()
                .is_some_and(|k| k.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]));
            drop_slot(*source, *target, &owner, &mut ui, ctrl, shift);
            capture.completed();
        }
    }
}

pub(super) fn can_rotate(slot: Slot, owner: &HostOwner) -> bool {
    let Location::Container { view, handle } = slot.location else {
        return false;
    };
    let Some((play, item)) = owner.play.as_ref().zip(slot.current_item(owner)) else {
        return false;
    };
    play.link.item_rotate_available()
        && !play.view.gameplay_input_blocked(&play.link)
        && play.view.scene().item_rotatable(item.appearance_id)
        && play.link.container_panel().views.is_some_and(|views| {
            views.views.iter().any(|entry| {
                entry.view_id == view && entry.container_handle == handle && entry.browse.is_none()
            })
        })
}

pub fn choose(control: Control, owner: &HostOwner, ui: &mut InventoryUi) {
    if owner
        .play
        .as_ref()
        .is_some_and(|play| play.link.server_modal_active())
    {
        return;
    }
    match control {
        Control::Open(slot) | Control::OpenSeparate(slot) => {
            if let Some(item) = slot.current_item(owner)
                && let Some(play) = &owner.play
            {
                if let Location::Container { view, handle } = slot.location {
                    play.link.container_open_nested(
                        view,
                        handle,
                        item.handle,
                        matches!(control, Control::OpenSeparate(_)),
                    );
                } else {
                    play.link.container_open(item.handle);
                }
                ui.menu = None;
            }
        }
        Control::TradeWith(slot) => {
            if ItemExtras::of(slot, owner).trade
                && let Some((play, item)) = owner.play.as_ref().zip(slot.current_item(owner))
            {
                play.link.player_trade_pick_partner(item.handle);
            }
            ui.menu = None;
        }
        Control::MoveUp(slot, parent) => {
            if let Some(play) = &owner.play
                && let Some(item) = slot.current_item(owner)
                && let Location::Container { view, handle } = slot.location
            {
                play.link
                    .container_move_to_parent(view, handle, item.handle, parent);
            }
            ui.menu = None;
        }
        Control::QuickLoot(slot) => {
            if let Some(item) = slot.current_item(owner)
                && let Some(play) = &owner.play
                && slot.offers_quick_loot(play)
            {
                play.link
                    .quick_loot_action(oteryn_client_ui::quick_loot::Action::Item(item.handle));
            }
            ui.menu = None;
        }
        Control::Rotate(slot) => {
            if can_rotate(slot, owner)
                && let Some((play, item)) = owner.play.as_ref().zip(slot.current_item(owner))
            {
                play.link.item_rotate(
                    &oteryn_session::world_context::world_object::UseTarget::Item(item.handle),
                );
            }
            ui.menu = None;
        }
        Control::Stow(slot) | Control::StowMatching(slot) | Control::StowContents(slot) => {
            let offered = ItemExtras::of(slot, owner);
            if let Some(item) = slot.current_item(owner)
                && let Some(play) = &owner.play
            {
                use oteryn_client_ui::stash::Intent;
                match control {
                    // OTClient's `stashItem` stows one piece at once and asks for a part of more.
                    Control::Stow(_)
                        if offered.stow
                            && item.count.get() > 1
                            && play.link.stash_panel().actions_selected =>
                    {
                        ui.stow = Some(Prompt {
                            generation: owner.generation(),
                            item: DragItem {
                                equipped: matches!(slot.location, Location::Equipment(_)),
                                handle: item.handle,
                                count: item.count.get(),
                            },
                            destination: ItemMoveDestination::MainBackpack,
                        });
                    }
                    Control::Stow(_) if offered.stow => {
                        play.link.stash_request(Intent::Stow(item.handle));
                    }
                    Control::StowMatching(_) if offered.stow_matching => {
                        play.link.stash_request(Intent::StowMatching(item.handle));
                    }
                    Control::StowContents(_) if offered.stow_contents => {
                        play.link.stash_container_preview_item(
                            item.handle,
                            owner.settings.preferences.gameplay.confirm_stow_container,
                        );
                    }
                    _ => {}
                }
            }
            ui.menu = None;
        }
        Control::LootList(slot, offered) => {
            if let Some(listing) = ItemExtras::of(slot, owner).loot
                && listing.1 == offered
                && let Some((item, play)) = slot.current_item(owner).zip(owner.play.as_ref())
            {
                crate::bevy_shell::gameplay_dialogs::item_rows::toggle_loot(
                    &play.link,
                    item.item_definition_ref.get(),
                    listing,
                );
            }
            ui.menu = None;
        }
        Control::InspectItem(slot) | Control::ManageContainers(slot) => {
            let offered = ItemExtras::of(slot, owner);
            if let Some(item) = slot.current_item(owner)
                && let Some(play) = &owner.play
            {
                match control {
                    Control::InspectItem(_) if offered.cyclopedia => {
                        play.link
                            .inspect(oteryn_client_ui::inspection::Request::Item(item.handle));
                        play.link.inspection_set_open(true);
                    }
                    Control::ManageContainers(_) if offered.manage => {
                        play.link.discovery_open(98);
                    }
                    _ => {}
                }
            }
            ui.menu = None;
        }
        Control::Cyclopedia(slot) | Control::Proficiency(slot) => {
            let offered = ItemExtras::of(slot, owner);
            if let Some(item) = slot.current_item(owner)
                && let Some(play) = &owner.play
            {
                let definition = item.item_definition_ref.get();
                match control {
                    Control::Cyclopedia(_) if offered.cyclopedia => {
                        play.link.item_catalogue_show(definition);
                    }
                    Control::Proficiency(_) if offered.proficiency => {
                        play.link.open_weapon_proficiency(definition);
                    }
                    _ => {}
                }
            }
            ui.menu = None;
        }
        Control::Context(slot, action) => {
            if let Some(item) = slot.current_item(owner)
                && let Some(play) = &owner.play
            {
                use oteryn_client_ui::world_interaction::menu::{Menu, Target};
                let menu = Menu::new(Target::Item(item.handle), true, false).with_targeting(true);
                // The retained view revalidates every action against negotiated capabilities.
                play.view.world_context_choose(&play.link, &menu, action);
                ui.menu = None;
            }
        }
        Control::Write(slot) | Control::Timed(slot) => {
            if let Some(item) = slot.current_item(owner)
                && let Some(play) = &owner.play
            {
                if matches!(control, Control::Write(_)) {
                    play.link.mail_write_item(item.handle);
                } else {
                    play.link.timed_item_inspect(item.handle);
                }
                ui.menu = None;
            }
        }
        Control::Up {
            generation,
            view,
            handle,
        }
        | Control::Close {
            generation,
            view,
            handle,
        } if generation == owner.generation() && !owner.modal_active() => {
            if let Some(play) = &owner.play {
                if matches!(control, Control::Up { .. }) {
                    play.link.container_up_bound(view, handle);
                } else {
                    play.link.container_close_bound(view, handle);
                }
            }
        }
        Control::CloseCorpse { generation, handle }
            if generation == owner.generation() && !owner.modal_active() =>
        {
            if let Some(play) = &owner.play {
                play.link.corpse_dismiss(handle);
            }
        }
        Control::GroundUp {
            generation,
            view,
            handle,
        } if generation == owner.generation() && !owner.modal_active() => {
            if let Some(play) = &owner.play {
                play.link.browse_field_up_bound(view, handle);
            }
        }
        Control::Count(prompt, delta) if prompt_current(prompt, owner, ui) => {
            super::amount::change_count(owner, ui, prompt, Some(delta));
        }
        Control::All(prompt) if prompt_current(prompt, owner, ui) => {
            super::amount::change_count(owner, ui, prompt, None);
        }
        Control::Confirm(prompt) => super::amount::confirm(owner, ui, prompt),
        Control::Cancel { generation, prompt } if generation == owner.generation() => {
            if let Some(prompt) = prompt {
                if ui.stow == Some(prompt) {
                    ui.stow = None;
                } else if prompt_current(prompt, owner, ui)
                    && let Some(play) = &owner.play
                {
                    play.link.item_move_confirm(None);
                }
            } else {
                ui.menu = None;
            }
        }
        _ => {}
    }
}
pub(super) fn prompt_current(prompt: Prompt, owner: &HostOwner, ui: &InventoryUi) -> bool {
    prompt.generation == owner.generation()
        && ui.prompt == Some(prompt)
        && !owner.modal_active()
        && owner.play.as_ref().is_some_and(|play| {
            ui.stow == Some(prompt)
                || play.link.item_movement().prompt == Some((prompt.item, prompt.destination))
        })
}
pub(super) fn select_slot(slot: Slot, owner: &HostOwner, ui: &mut InventoryUi) {
    let Some(item) = slot.current_item(owner) else {
        return;
    };
    let Some(play) = &owner.play else {
        return;
    };
    if slot.location == Location::Inventory {
        play.link.inventory_select(item.handle);
    } else if let Location::Container { view, .. } = slot.location {
        play.link.container_select(view, item.handle);
    }
    ui.selection = Some(slot);
}
pub fn begin_slot(slot: Slot, owner: &HostOwner, ui: &mut InventoryUi) {
    if let Some(item) = slot.drag(owner)
        && let Some(play) = &owner.play
        && play.link.item_drag_begin(item)
    {
        ui.ground_source = None;
        ui.dragged = Some(slot);
        ui.menu = None;
    }
}
pub fn drop_slot(
    source: Slot,
    target: Slot,
    owner: &HostOwner,
    ui: &mut InventoryUi,
    ctrl: bool,
    shift: bool,
) {
    if ui.dragged != Some(source) {
        return;
    }
    ui.dragged = None;
    let Some(play) = &owner.play else {
        return;
    };
    let destination = target
        .drop_destination(owner, source.item.map(|item| item.handle))
        .filter(|destination| {
            !matches!(destination, ItemMoveDestination::Ground(_))
                || super::world_drag::world_input_allowed(owner)
        })
        .filter(|_| !source.holds_the_same_item(&target));
    if let Some(item) = source.drag(owner)
        && destination.is_some()
        && play.link.item_drag_refresh(item)
    {
        play.link.drop_stack(
            destination,
            owner.settings.preferences.controls.move_whole_stack ^ ctrl,
            shift,
        );
    } else {
        play.link.item_drag_abort();
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn carried_rotate_views(
    item: ItemEntry,
) -> Result<oteryn_session::container_tree::ContainerViews, Box<dyn std::error::Error>> {
    use oteryn_session::container_tree::{ContainerView, ContainerViews};

    Ok(ContainerViews {
        views: vec![ContainerView {
            view_id: 0,
            container_handle: 10.try_into()?,
            parent_handle: None,
            capacity: 20,
            entries: vec![item],
            browse: None,
        }],
    })
}
