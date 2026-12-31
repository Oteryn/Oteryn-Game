//! The tests here need more than one window; the code they test is in `client-items`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_items::bevy_shell::game_ui::inventory::actions::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_items::bevy_shell::game_ui::inventory::actions::{
    begin_slot, carried_rotate_views, choose, drag_drop, drag_start, drop_slot, select,
};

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
    app.world_mut()
        .trigger(bevy::picking::events::PointerClick {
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
    app.world_mut()
        .trigger(bevy::picking::events::PointerClick {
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
