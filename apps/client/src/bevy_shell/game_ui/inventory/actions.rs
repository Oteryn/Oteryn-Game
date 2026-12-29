use super::extras::ItemExtras;
use super::*;
use crate::bevy_shell::game_ui::modal::ModalGuard;
use bevy::picking::events::{PointerClick, PointerDragDrop, PointerDragStart};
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
        if let Some(play) = &owner.play {
            if play.link.item_movement().prompt.is_some() {
                play.link.item_move_confirm(None);
            }
            play.link.item_drag_abort();
        }
        ui.dragged = None;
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
pub(super) fn select(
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
#[allow(clippy::too_many_arguments)]
pub(super) fn click(
    event: On<PointerClick>,
    guard: ModalGuard,
    slots: Query<&Slot>,
    owner: NonSend<HostOwner>,
    scale: Res<UiScale>,
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut ui: ResMut<InventoryUi>,
) {
    if !guard.allows(event.entity) {
        return;
    }
    use bevy::picking::pointer::PointerButton;
    if ui.prompt.is_some() {
        return;
    }
    let Ok(slot) = slots.get(event.entity) else {
        return;
    };
    if slot.current_item(&owner).is_none() {
        return;
    }
    // OTClient: Shift alone with either button looks at the item, in every scheme.
    let held = |wanted: [KeyCode; 2]| keys.as_ref().is_some_and(|keys| keys.any_pressed(wanted));
    if matches!(
        event.button,
        PointerButton::Primary | PointerButton::Secondary
    ) && held([KeyCode::ShiftLeft, KeyCode::ShiftRight])
        && !held([KeyCode::ControlLeft, KeyCode::ControlRight])
        && !held([KeyCode::AltLeft, KeyCode::AltRight])
    {
        let look = oteryn_client_ui::world_interaction::menu::Action::Look;
        choose(Control::Context(*slot, look), &owner, &mut ui);
        return;
    }
    // As on the map, Classic opens the menu with Ctrl and either button.
    let classic_menu = owner.settings.preferences.controls.scheme
        == crate::play::MouseScheme::Classic
        && matches!(
            event.button,
            PointerButton::Primary | PointerButton::Secondary
        )
        && keys
            .as_ref()
            .is_some_and(|keys| keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]));
    // OTClient: outside Classic, Ctrl alone with either button uses the item, and a container
    // opens. Left Smart does so only with a container outside other containers; for any other
    // item it opens the menu.
    let ctrl_use = owner.settings.preferences.controls.scheme != crate::play::MouseScheme::Classic
        && matches!(
            event.button,
            PointerButton::Primary | PointerButton::Secondary
        )
        && held([KeyCode::ControlLeft, KeyCode::ControlRight])
        && !held([KeyCode::ShiftLeft, KeyCode::ShiftRight])
        && !held([KeyCode::AltLeft, KeyCode::AltRight]);
    let smart_menu = ctrl_use
        && owner.settings.preferences.controls.scheme == crate::play::MouseScheme::LeftSmart
        && !(matches!(slot.location, Location::Equipment(_)) && is_container(*slot, &owner));
    let menu_click = classic_menu || smart_menu;
    let direct = !menu_click
        && (ctrl_use
            || matches!(
                (owner.settings.preferences.controls.scheme, event.button),
                (crate::play::MouseScheme::Classic, PointerButton::Secondary)
                    | (crate::play::MouseScheme::LeftSmart, PointerButton::Primary)
            ));
    if menu_click || !direct && event.button == PointerButton::Secondary {
        select_slot(*slot, &owner, &mut ui);
        let mut position = event.pointer.position;
        // The same capability flags decide which rows the menu shows (view::project).
        let extra = owner.play.as_ref().map_or((false, false, false), |play| {
            (
                play.link.mail_panel().selected,
                play.link.timed_item_panel().selected,
                slot.offers_quick_loot(play),
            )
        });
        use crate::bevy_shell::gameplay_dialogs::popup::{ENTRY_HEIGHT, ENTRY_SPACING};
        let rotate_height = if can_rotate(*slot, &owner) {
            ENTRY_HEIGHT + ENTRY_SPACING
        } else {
            0.
        };
        if let Ok(window) = windows.single() {
            position.x = position
                .x
                .clamp(0., (window.width() - 145. * scale.0).max(0.));
            position.y = position.y.clamp(
                0.,
                (window.height()
                    - (rotate_height
                        + super::dialogs::menu_height(
                            *slot,
                            extra,
                            owner.play.as_ref().and_then(|play| {
                                slot.parent_container(&play.link.container_panel())
                            }),
                            ItemExtras::of(*slot, &owner),
                        ))
                        * scale.0)
                    .max(0.),
            );
        }
        ui.menu = Some((*slot, position));
    } else if direct || event.button == PointerButton::Primary && event.count >= 2 {
        use oteryn_client_ui::world_interaction::menu::Action;
        let (Some(item), Some(play)) = (slot.current_item(&owner), owner.play.as_ref()) else {
            return;
        };
        let main = play
            .link
            .inventory_panel()
            .inventory
            .and_then(|inv| inv.main_backpack)
            .is_some_and(|pack| pack.handle == item.handle);
        let known_container = direct
            && play.link.container_panel().views.is_some_and(|set| {
                set.views
                    .iter()
                    .any(|view| view.container_handle == item.handle)
            });
        let action = direct
            .then(|| play.view.scene().smart_item_action(item.appearance_id))
            .flatten();
        let control = if main || known_container || action == Some(Action::Open) {
            Control::Open(*slot)
        } else {
            Control::Context(
                *slot,
                match action {
                    Some(Action::Look)
                        if owner.settings.preferences.controls.scheme
                            == crate::play::MouseScheme::LeftSmart =>
                    {
                        Action::Look
                    }
                    Some(Action::UseWith) => Action::UseWith,
                    _ => Action::Use,
                },
            )
        };
        choose(control, &owner, &mut ui);
    }
}
fn is_container(slot: Slot, owner: &HostOwner) -> bool {
    use oteryn_client_ui::world_interaction::menu::Action;
    slot.current_item(owner)
        .zip(owner.play.as_ref())
        .is_some_and(|(item, play)| {
            play.view.scene().smart_item_action(item.appearance_id) == Some(Action::Open)
        })
}
pub(super) fn drag_start(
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
pub(super) fn drag_drop(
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

pub(super) fn choose(control: Control, owner: &HostOwner, ui: &mut InventoryUi) {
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
            if let Some((mode, listed)) = ItemExtras::of(slot, owner).loot
                && listed == offered
                && let Some(item) = slot.current_item(owner)
                && let Some(play) = &owner.play
            {
                use oteryn_client_ui::quick_loot::Action;
                let definition = item.item_definition_ref.get();
                play.link.quick_loot_action(if listed {
                    Action::Remove { mode, definition }
                } else {
                    Action::Add { mode, definition }
                });
            }
            ui.menu = None;
        }
        Control::InspectItem(slot) | Control::ManageContainers(slot) => {
            let offered = ItemExtras::of(slot, owner);
            if offered.backpack
                && let Some(item) = slot.current_item(owner)
                && let Some(play) = &owner.play
            {
                match control {
                    Control::InspectItem(_) if offered.cyclopedia => {
                        play.link
                            .inspect(oteryn_client_ui::inspection::Request::Item(item.handle));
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
                if prompt_current(prompt, owner, ui)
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
            play.link.item_movement().prompt == Some((prompt.item, prompt.destination))
        })
}
fn select_slot(slot: Slot, owner: &HostOwner, ui: &mut InventoryUi) {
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
fn begin_slot(slot: Slot, owner: &HostOwner, ui: &mut InventoryUi) {
    if let Some(item) = slot.drag(owner)
        && let Some(play) = &owner.play
        && play.link.item_drag_begin(item)
    {
        ui.ground_source = None;
        ui.dragged = Some(slot);
        ui.menu = None;
    }
}
pub(super) fn drop_slot(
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

#[cfg(test)]
#[test]
fn inventory_right_click_places_popup_at_scaled_cursor() -> Result<(), Box<dyn std::error::Error>> {
    use crate::bevy_shell::gameplay_dialogs::popup;
    use bevy::picking::{backend::HitData, pointer::PointerButton};
    let (link, _, outbox) = crate::play::play_channel();
    let item = super::tests::entry(7, 3)?;
    outbox.push(vec![oteryn_session::SessionEvent::Inventory(
        oteryn_session::AppliedDelta {
            server_sequence: 1,
            base_revision: 0,
            new_revision: 1,
            value: oteryn_session::CharacterInventory {
                main_backpack: None,
                entries: vec![item],
                equipment: vec![],
            },
        },
    )]);
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .insert_resource(UiScale(2.))
        .init_resource::<InventoryUi>()
        .insert_non_send(super::tests::host(link)?)
        .add_systems(
            Startup,
            (crate::bevy_shell::ui::setup, super::super::setup).chain(),
        )
        .add_systems(
            Update,
            (super::super::project, super::view::project, popup::layout).chain(),
        );
    app.world_mut().spawn((
        Window {
            resolution: (1024, 768).into(),
            ..default()
        },
        bevy::window::PrimaryWindow,
    ));
    app.update();
    let entity = app
        .world_mut()
        .query::<(Entity, &Slot)>()
        .iter(app.world())
        .find_map(|(entity, slot)| (slot.item == Some(item)).then_some(entity))
        .ok_or("occupied slot")?;
    let mut pointer = super::tests::pointer();
    pointer.position = Vec2::new(400., 200.);
    app.world_mut().trigger(PointerClick {
        entity,
        pointer,
        button: PointerButton::Secondary,
        hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
        duration: std::time::Duration::ZERO,
        count: 1,
    });
    app.update();
    let node = app
        .world_mut()
        .query_filtered::<&Node, With<popup::PopupMenu>>()
        .single(app.world())?;
    assert_eq!((node.left, node.top), (px(200.), px(100.)));
    Ok(())
}

#[cfg(test)]
#[test]
fn carried_container_rotate_sends_current_item_handle() -> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;
    use oteryn_protocol_oteryn::{item_rotate as wire, world_object::UseTarget};

    let (link, mut commands, outbox) = crate::play::play_channel();
    let item = ItemEntry {
        appearance_id: 2025,
        ..super::tests::entry(7, 1)?
    };
    crate::play::PlayLink::bevy_items_fixture(
        &outbox,
        Some(Default::default()),
        Some(carried_rotate_views(item)?),
        true,
        true,
    );
    outbox.bevy_item_rotate_selected();
    let mut app = carried_rotate_app(link)?;
    activate_carried_rotate(&mut app, item)?;
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("Rotate command".into());
    };
    assert_eq!(command.capability, wire::CAPABILITY_ITEM_ROTATE_V1);
    assert_eq!(command.kind, wire::COMMAND_TYPE_ITEM_ROTATE);
    assert_eq!(
        wire::decode(&command.payload),
        Ok(UseTarget::Item(item.handle))
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[cfg(test)]
fn carried_rotate_views(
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

#[cfg(test)]
fn carried_rotate_app(link: crate::play::PlayLink) -> Result<App, Box<dyn std::error::Error>> {
    let mut owner = super::tests::host(link)?;
    owner.settings.preferences.controls.scheme = crate::play::MouseScheme::LeftSmart;
    owner
        .play
        .as_mut()
        .ok_or("play")?
        .view
        .prime_icon_assets(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .init_resource::<UiScale>()
        .init_resource::<InventoryUi>()
        .insert_non_send(owner)
        .add_systems(
            Startup,
            (crate::bevy_shell::ui::setup, super::super::setup).chain(),
        )
        .add_systems(
            Update,
            (super::super::project, super::view::project).chain(),
        );
    Ok(app)
}

#[cfg(test)]
fn activate_carried_rotate(
    app: &mut App,
    item: ItemEntry,
) -> Result<(), Box<dyn std::error::Error>> {
    use bevy::picking::{backend::HitData, pointer::PointerButton};

    app.update();
    let entity = app
        .world_mut()
        .query::<(Entity, &Slot)>()
        .iter(app.world())
        .find_map(|(entity, slot)| (slot.item == Some(item)).then_some(entity))
        .ok_or("occupied container slot")?;
    app.world_mut().trigger(PointerClick {
        entity,
        pointer: super::tests::pointer(),
        button: PointerButton::Secondary,
        hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
        duration: std::time::Duration::ZERO,
        count: 1,
    });
    app.update();
    let rotate = app
        .world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .find_map(|(entity, control)| matches!(control, Control::Rotate(_)).then_some(entity))
        .ok_or("Rotate menu choice")?;
    app.world_mut().trigger(Activate { entity: rotate });
    Ok(())
}

#[cfg(test)]
#[test]
fn gap_6466_carried_rotate_shows_confirmation_and_refusals()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::bevy_shell::{game_ui::hud::wire_tests, text_messages};
    use oteryn_protocol_oteryn::{
        CommandStatus, container_tree, item_rotate as rotate, item_view, world_map,
        world_object::UseTarget,
    };
    use oteryn_session::test_support::wire::{self, DomainSnapshot};
    use rotate::UseDisposition as Use;

    wire_tests::run(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let item = ItemEntry {
                    appearance_id: 2025,
                    ..super::tests::entry(7, 1)?
                };
                let inventory = item_view::encode_character_inventory_with_appearances(
                    &item_view::CharacterInventory {
                        main_backpack: Some(ItemEntry {
                            handle: 10.try_into()?,
                            ..item
                        }),
                        ..Default::default()
                    },
                    true,
                    true,
                )
                .map_err(|_| "encode inventory")?;
                let open =
                    item_view::encode_open_container_with_appearances(&Default::default(), true)
                        .map_err(|_| "encode open container")?;
                let views = container_tree::encode_container_views_with_appearances(
                    &carried_rotate_views(item)?,
                    false,
                    false,
                    true,
                )
                .map_err(|_| "encode carried container")?;
                let map = world_map::encode_world_map_snapshot(&world_map::WorldMapViewSnapshot {
                    header: world_map::MapViewHeader {
                        content_generation: [17; 32],
                        bundle_digest: [18; 32],
                        reset_epoch: 0,
                        origin: oteryn_session::ActorPosition {
                            x: 100,
                            y: 100,
                            floor: 7,
                        },
                        first_visible_floor: 7,
                    },
                    tiles: vec![],
                })
                .map_err(|_| "encode map view")?;
                let (session, mut peer) = wire_tests::admit(
                    &[
                        4,
                        6,
                        11,
                        12,
                        14,
                        15,
                        18,
                        499,
                        rotate::CAPABILITY_ITEM_ROTATE_V1,
                    ],
                    &[
                        DomainSnapshot {
                            domain_id: 9,
                            revision: 1,
                            snapshot_type: 1,
                            payload: &inventory,
                        },
                        DomainSnapshot {
                            domain_id: 11,
                            revision: 1,
                            snapshot_type: 1,
                            payload: &open,
                        },
                        DomainSnapshot {
                            domain_id: 14,
                            revision: 1,
                            snapshot_type: 1,
                            payload: &views,
                        },
                        DomainSnapshot {
                            domain_id: 17,
                            revision: 1,
                            snapshot_type: 1,
                            payload: &map,
                        },
                    ],
                )
                .await?;
                let (link, commands, outbox) = crate::play::play_channel();
                let mut app = carried_rotate_app(link)?;
                text_messages::install(&mut app);
                let task = tokio::spawn(crate::play::run_session(session, commands, outbox));
                wire_tests::until(&mut app, "container item ready to rotate", |world| {
                    let ready = world
                        .non_send::<HostOwner>()
                        .play
                        .as_ref()
                        .is_some_and(|play| play.link.item_rotate_available());
                    ready
                        && world
                            .query::<&Slot>()
                            .iter(world)
                            .any(|slot| slot.item.is_some_and(|entry| entry.handle == item.handle))
                })
                .await?;
                let request = rotate::encode(&UseTarget::Item(item.handle))
                    .map_err(oteryn_session::SessionError::WorldObject)?;
                for (index, (status, disposition, expected)) in [
                    (
                        CommandStatus::Accepted,
                        Some(Use::Committed),
                        "Item rotated.",
                    ),
                    (
                        CommandStatus::Accepted,
                        Some(Use::NothingToUse),
                        "This item cannot be rotated.",
                    ),
                    (
                        CommandStatus::Accepted,
                        Some(Use::StaleState),
                        "The item changed. Select it again to rotate it.",
                    ),
                    (CommandStatus::Accepted, Some(Use::TooFar), "Move closer."),
                    (
                        CommandStatus::Rejected,
                        Some(Use::Rejected),
                        "Item rotation was refused.",
                    ),
                    (
                        CommandStatus::Accepted,
                        Some(Use::Exhausted),
                        "You are exhausted.",
                    ),
                    (CommandStatus::Accepted, Some(Use::Locked), "It is locked."),
                    (
                        CommandStatus::Accepted,
                        Some(Use::NotPossible),
                        "Sorry, not possible.",
                    ),
                    (CommandStatus::Rejected, None, "Item rotation was refused."),
                ]
                .into_iter()
                .enumerate()
                {
                    let id = u64::try_from(index)? + 1;
                    activate_carried_rotate(&mut app, item)?;
                    wire_tests::command(&mut peer, id, rotate::COMMAND_TYPE_ITEM_ROTATE, &request)
                        .await?;
                    let payload = disposition
                        .map(rotate::encode_use_result)
                        .transpose()
                        .map_err(oteryn_session::SessionError::WorldObject)?
                        .unwrap_or_default();
                    let frame = wire::encode_command_result(1, id, id, status, &payload)?;
                    oteryn_session::write_frame(&mut peer, &frame).await?;
                    wire_tests::until(&mut app, expected, |world| {
                        wire_tests::has_text(world, expected)
                    })
                    .await?;
                }
                task.abort();
                Ok(())
            })
    })
}

#[cfg(test)]
#[test]
fn native_refusal_typed_rejected_item_move_reaches_inventory()
-> std::result::Result<(), crate::bevy_shell::game_ui::refusal_tests::Error> {
    use super::super::refusal_tests::{Error, play, player_spatial, run, wait_for};
    use oteryn_session::{
        CharacterInventory, CommandStatus, ItemMoveIntent, ItemMoveOutcome,
        test_support::wire::item_view,
    };
    run(|| {
        oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
            let (link, commands, outbox) = crate::play::play_channel();
            let owner = super::tests::host(link).map_err(|error| error.to_string())?;
            let link = &owner.play.as_ref().ok_or("play")?.link;
            let item = super::tests::entry(7, 1).map_err(|error| error.to_string())?;
            let destination = ItemMoveDestination::MainBackpack;
            let inventory = item_view::encode_character_inventory(&CharacterInventory {
                main_backpack: Some(item),
                ..Default::default()
            })
            .map_err(|error| format!("{error:?}"))?;
            let space = player_spatial(true)?;
            let containers = item_view::encode_open_container(&Default::default())
                .map_err(|error| format!("{error:?}"))?;
            let request = item_view::encode_item_move_intent(&ItemMoveIntent {
                source: item.handle,
                destination,
            })
            .map_err(|error| format!("{error:?}"))?;
            let response = item_view::encode_item_move_result(ItemMoveOutcome::Rejected)
                .map_err(|error| format!("{error:?}"))?;
            let peer = play(
                commands,
                outbox,
                &[4, 6],
                Some((2, &space)),
                &[(9, 1, &inventory), (11, 1, &containers)],
                vec![(9, request, CommandStatus::Rejected, response)],
            )
            .await?;
            wait_for(|| link.inventory_panel().inventory.is_some()).await?;
            let source = Slot {
                generation: owner.generation(),
                location: Location::Inventory,
                item: Some(item),
                destination: None,
            };
            let target = Slot {
                item: None,
                destination: Some(destination),
                ..source
            };
            let mut ui = InventoryUi::default();
            begin_slot(source, &owner, &mut ui);
            drop_slot(source, target, &owner, &mut ui, false, false);
            wait_for(|| !link.item_movement().pending).await?;
            let _transport =
                tokio::time::timeout(std::time::Duration::from_secs(5), peer).await???;
            assert_eq!(link.item_movement_status(), "Item move refused");
            assert!(link.inventory_panel().inventory.is_some());
            Ok::<(), Error>(())
        })?
    })
}
