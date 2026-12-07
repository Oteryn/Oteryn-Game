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
pub(super) fn click(
    event: On<PointerClick>,
    guard: ModalGuard,
    slots: Query<&Slot>,
    owner: NonSend<HostOwner>,
    scale: Res<UiScale>,
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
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
    let direct = matches!(
        (owner.settings.preferences.controls.scheme, event.button),
        (crate::play::MouseScheme::Classic, PointerButton::Secondary)
            | (crate::play::MouseScheme::LeftSmart, PointerButton::Primary)
    );
    if !direct && event.button == PointerButton::Secondary {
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
fn drop_slot(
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
        .current(owner)
        .and(target.destination)
        .filter(|destination| {
            !matches!(destination, ItemMoveDestination::Ground(_))
                || super::world_drag::world_input_allowed(owner)
        });
    if let Some(item) = source.drag(owner)
        && destination.is_some()
        && play.link.item_drag_begin(item)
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
    use bevy::picking::{backend::HitData, pointer::PointerButton};
    use oteryn_protocol_oteryn::{item_rotate as wire, world_object::UseTarget};
    use oteryn_session::container_tree::{ContainerView, ContainerViews};

    let (link, mut commands, outbox) = crate::play::play_channel();
    let item = ItemEntry {
        appearance_id: 2025,
        ..super::tests::entry(7, 1)?
    };
    crate::play::PlayLink::bevy_items_fixture(
        &outbox,
        Some(Default::default()),
        Some(ContainerViews {
            views: vec![ContainerView {
                view_id: 0,
                container_handle: 10.try_into()?,
                parent_handle: None,
                capacity: 20,
                entries: vec![item],
                browse: None,
            }],
        }),
        true,
        true,
    );
    outbox.bevy_item_rotate_selected();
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
