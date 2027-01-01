//! Managed loot containers.
use super::*;

#[test]
fn manage_containers_reads_and_edits_saved_destinations() -> TestResult {
    use oteryn_client_ui::quick_loot::{DestinationEdit, DestinationKind};
    use oteryn_session::quick_loot::{
        QuickLootDestination, QuickLootDestinations, decode_quick_loot_view_request,
        encode_quick_loot_destinations,
    };
    let (mut app, mut commands, outbox) = fixture(true)?;
    let selected = oteryn_session::GatedCommandResult {
        command_id: 0,
        server_sequence: 0,
        status: CommandStatus::Accepted,
        payload: Vec::new(),
    };
    // Select capability 607 in the same admission state used by the dialog.
    outbox.bevy_quick_loot_destinations_selected();
    open(&mut app)?;
    let read = managed_request(&mut commands)?;
    assert_eq!(read.action, QuickLootAction::ReviewDestinations);
    outbox.bevy_quick_loot_destinations_response(&oteryn_session::GatedCommandResult {
        payload: encode_quick_loot_destinations(&QuickLootDestinations {
            loot: vec![QuickLootDestination {
                category: Some(Category::Gold),
                recipient: Recipient::MainContainer,
                recipient_id: None,
            }],
            obtain: vec![],
            fallback_to_main: true,
        })
        .map_err(|error| format!("{error:?}"))?,
        ..selected.clone()
    });
    app.update();
    assert_eq!(
        panel(&app)?
            .saved_destinations
            .ok_or("saved destinations")?
            .loot[0]
            .category,
        Some(Category::Gold)
    );
    for (edit, expected) in [
        (
            DestinationEdit::Set(DestinationKind::Obtain, Some(Category::Gold), None),
            QuickLootAction::AssignObtain,
        ),
        (
            DestinationEdit::Clear(DestinationKind::Loot, Some(Category::Gold)),
            QuickLootAction::UnassignLoot,
        ),
    ] {
        let button = control(&mut app, Kind::Request(Action::Managed(edit)))?;
        app.world_mut().trigger(Activate { entity: button });
        let PlayCommand::Feature(command) = commands.try_recv()? else {
            return Err("expected managed command".into());
        };
        assert_eq!((command.capability, command.kind), (607, 6376));
        let wire = decode_quick_loot_view_request(&command.payload, |_| None)
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(wire.action, expected);
        assert_eq!(wire.category, Some(Category::Gold));
        outbox.bevy_quick_loot_destinations_response(&selected);
        app.update();
        assert_eq!(
            managed_request(&mut commands)?.action,
            QuickLootAction::ReviewDestinations
        );
        outbox.bevy_quick_loot_destinations_response(&oteryn_session::GatedCommandResult {
            payload: encode_quick_loot_destinations(&QuickLootDestinations {
                loot: vec![],
                obtain: vec![],
                fallback_to_main: true,
            })
            .map_err(|error| format!("{error:?}"))?,
            ..selected.clone()
        });
        app.update();
    }
    Ok(())
}

pub(super) fn managed_request(
    commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
) -> Result<oteryn_client_ui::quick_loot::QuickLootRequest, Box<dyn std::error::Error>> {
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("expected managed command".into());
    };
    assert_eq!((command.capability, command.kind), (607, 6376));
    decode_quick_loot_request(&command.payload).map_err(|error| format!("{error:?}").into())
}

#[test]
fn manage_containers_distributes_from_a_carried_source_and_reports_result() -> TestResult {
    use oteryn_client_runtime::container_tree::{ContainerView, ContainerViews};
    use oteryn_session::{
        CharacterInventory, GatedCommandResult, ItemEntry,
        item_movement::{EquipmentSlot, EquippedItem},
        quick_loot::{
            QuickLootDestination, QuickLootDestinations, decode_quick_loot_view_request,
            encode_quick_loot_destinations,
        },
    };

    let (mut app, mut commands, outbox) = fixture(true)?;
    outbox.bevy_quick_loot_destinations_selected();
    let backpack = ItemEntry {
        handle: 10.try_into()?,
        item_definition_ref: 42.try_into()?,
        appearance_id: 0,
        count: 1.try_into()?,
        sub_type: 0,
    };
    let inner = 11.try_into()?;
    let equipped = ItemEntry {
        handle: 13.try_into()?,
        ..backpack
    };
    crate::play::PlayLink::bevy_items_fixture(
        &outbox,
        Some(CharacterInventory {
            main_backpack: Some(backpack),
            equipment: vec![EquippedItem {
                slot: EquipmentSlot::RightHand,
                item: equipped,
            }],
            ..default()
        }),
        Some(ContainerViews {
            views: vec![
                ContainerView {
                    view_id: 0,
                    container_handle: inner,
                    parent_handle: Some(backpack.handle),
                    capacity: 8,
                    entries: vec![],
                    browse: None,
                },
                ContainerView {
                    view_id: 1,
                    container_handle: 12.try_into()?,
                    parent_handle: None,
                    capacity: 8,
                    entries: vec![],
                    browse: None,
                },
                ContainerView {
                    view_id: 2,
                    container_handle: equipped.handle,
                    parent_handle: None,
                    capacity: 8,
                    entries: vec![],
                    browse: None,
                },
            ],
        }),
        true,
        true,
    );
    open(&mut app)?;
    assert_eq!(
        managed_request(&mut commands)?.action,
        QuickLootAction::ReviewDestinations
    );
    let mut recipient_id = [9; 16];
    recipient_id[6] = 0x70;
    recipient_id[8] = 0x80;
    let saved = QuickLootDestinations {
        loot: vec![
            QuickLootDestination {
                category: None,
                recipient: Recipient::Container,
                recipient_id: Some(recipient_id),
            },
            QuickLootDestination {
                category: Some(Category::Gold),
                recipient: Recipient::MainContainer,
                recipient_id: None,
            },
        ],
        obtain: vec![],
        fallback_to_main: false,
    };
    let reply = GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: encode_quick_loot_destinations(&saved).map_err(|error| format!("{error:?}"))?,
    };
    outbox.bevy_quick_loot_destinations_response(&reply);
    app.update();

    let open_main = control(&mut app, Kind::OpenDestination(Some(Category::Gold)))?;
    app.world_mut().trigger(Activate { entity: open_main });
    assert_eq!(
        commands.try_recv()?,
        PlayCommand::ContainerView(oteryn_session::container_tree::ContainerViewIntent::Open {
            handle: backpack.handle,
            replace_view: None
        })
    );

    let fallback = button_with_caption(&mut app, "Use main container as fallback")?;
    assert!(!ticked(&app, fallback)?);
    let hint = app
        .world()
        .get::<crate::bevy_shell::game_ui::parts::HoverText>(fallback)
        .ok_or("the explanation")?;
    assert!(hint.0.starts_with("Tick this check box"), "{}", hint.0);
    app.world_mut().trigger(Activate { entity: fallback });
    let update = managed_request(&mut commands)?;
    assert_eq!(update.action, QuickLootAction::AssignLoot);
    assert_eq!(update.category, None);
    assert_eq!(update.recipient, Some(Recipient::Container));
    assert_eq!(update.recipient_id, Some(recipient_id));
    assert!(update.fallback_to_main);
    outbox.bevy_quick_loot_destinations_response(&GatedCommandResult {
        payload: vec![],
        ..reply.clone()
    });
    app.update();
    assert_eq!(
        managed_request(&mut commands)?.action,
        QuickLootAction::ReviewDestinations
    );
    let saved = QuickLootDestinations {
        fallback_to_main: true,
        ..saved
    };
    outbox.bevy_quick_loot_destinations_response(&GatedCommandResult {
        payload: encode_quick_loot_destinations(&saved).map_err(|error| format!("{error:?}"))?,
        ..reply
    });
    app.update();
    let fallback = button_with_caption(&mut app, "Use main container as fallback")?;
    assert!(ticked(&app, fallback)?);

    let pick_source = button_with_caption(&mut app, "Distribute items")?;
    app.world_mut().trigger(Activate {
        entity: pick_source,
    });
    app.update();
    button_with_caption(&mut app, "Container")?;
    // A bag whose name the session knows is listed by it.
    outbox.bevy_item_named(42, "red bag");
    app.world_mut().trigger(Activate {
        entity: pick_source,
    });
    app.update();
    let listed: Vec<_> = app
        .world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|text| text.0.clone())
        .filter(|text| text == "red bag" || text == "Container")
        .collect();
    // The backpack, the bag in the hand and the open bag without a name; not the one on the floor.
    assert_eq!(listed.iter().filter(|text| *text == "red bag").count(), 2);
    assert_eq!(listed.len(), 3);
    let source = button_with_caption(&mut app, "Container")?;
    app.world_mut().trigger(Activate { entity: source });
    app.world_mut().trigger(Activate { entity: source });
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("expected distribution command".into());
    };
    assert_eq!((command.capability, command.kind), (607, 6377));
    let uuid = [9; 16];
    let wire = decode_quick_loot_view_request(&command.payload, |handle| {
        (handle == inner).then_some(uuid)
    })
    .map_err(|error| format!("{error:?}"))?;
    assert_eq!(
        (wire.action, wire.corpse),
        (QuickLootAction::Distribute, Some(uuid))
    );
    assert!(commands.try_recv().is_err());

    outbox.bevy_quick_loot_managed_response(
        6377,
        &GatedCommandResult {
            payload: encode_quick_loot_result(&QuickLootResult {
                items: vec![
                    QuickLootItemResult {
                        item: [1; 16],
                        accepted: true,
                    },
                    QuickLootItemResult {
                        item: [2; 16],
                        accepted: false,
                    },
                ],
                committed_corpse_count: None,
            })
            .map_err(|error| format!("{error:?}"))?,
            ..reply
        },
    );
    app.update();
    assert!(panel(&app)?.pending.is_none());
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == "Distributed 1 of 2 items")
    );
    Ok(())
}

#[test]
fn saved_bag_open_uses_the_selected_column_and_category() -> TestResult {
    use oteryn_client_ui::quick_loot::DestinationKind;
    use oteryn_session::quick_loot::{
        QuickLootDestination, QuickLootDestinations, encode_quick_loot_destinations,
    };
    for kind in [DestinationKind::Loot, DestinationKind::Obtain] {
        let (mut app, mut commands, outbox) = fixture(true)?;
        outbox.bevy_quick_loot_destinations_selected();
        crate::play::PlayLink::bevy_items_fixture(
            &outbox,
            Some(Default::default()),
            Some(Default::default()),
            true,
            true,
        );
        open(&mut app)?;
        assert_eq!(
            managed_request(&mut commands)?.action,
            QuickLootAction::ReviewDestinations
        );
        let bag = |id| QuickLootDestination {
            category: Some(Category::Gold),
            recipient: Recipient::Container,
            recipient_id: Some([id; 16]),
        };
        let saved = QuickLootDestinations {
            loot: vec![bag(42)],
            obtain: vec![bag(43)],
            fallback_to_main: false,
        };
        outbox.bevy_quick_loot_destinations_response(&oteryn_session::GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: encode_quick_loot_destinations(&saved)
                .map_err(|error| format!("{error:?}"))?,
        });
        app.update();
        let entity = control(&mut app, Kind::OpenBag(kind, Some(Category::Gold)))?;
        app.world_mut().trigger(Activate { entity });
        assert_eq!(
            commands.try_recv()?,
            PlayCommand::ContainerView(
                oteryn_session::container_tree::ContainerViewIntent::OpenDestination {
                    obtain: kind == DestinationKind::Obtain,
                    category: Category::Gold as u8,
                },
            )
        );
    }
    Ok(())
}

/// Whether the check in the button has its mark.
fn ticked(app: &App, button: Entity) -> Result<bool, Box<dyn std::error::Error>> {
    let skins = app.world().resource::<crate::bevy_shell::ui::Skins>();
    app.world()
        .get::<Children>(button)
        .into_iter()
        .flatten()
        .find_map(|child| app.world().get::<ImageNode>(*child))
        .map(|image| image.image == skins.checked)
        .ok_or_else(|| "the check".into())
}

#[test]
fn a_category_shows_the_picture_of_the_bag_that_the_player_chose() -> TestResult {
    use oteryn_client_ui::quick_loot::{DestinationEdit, DestinationKind};
    use oteryn_session::{
        CharacterInventory, GatedCommandResult, ItemEntry,
        quick_loot::{QuickLootDestination, QuickLootDestinations, encode_quick_loot_destinations},
    };
    let (mut app, mut commands, outbox) = fixture(true)?;
    outbox.bevy_quick_loot_destinations_selected();
    let backpack = ItemEntry {
        handle: 10.try_into()?,
        item_definition_ref: 42.try_into()?,
        appearance_id: 2854,
        count: 1.try_into()?,
        sub_type: 0,
    };
    let bag = ItemEntry {
        handle: 11.try_into()?,
        appearance_id: 2853,
        ..backpack
    };
    crate::play::PlayLink::bevy_items_fixture(
        &outbox,
        Some(CharacterInventory {
            main_backpack: Some(backpack),
            entries: vec![bag],
            ..default()
        }),
        None,
        true,
        true,
    );
    let mut id = [9; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    let answer = |app: &mut App,
                  commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
                  gold: Option<[u8; 16]>|
     -> TestResult {
        assert_eq!(
            managed_request(commands)?.action,
            QuickLootAction::ReviewDestinations
        );
        let saved = QuickLootDestinations {
            loot: vec![QuickLootDestination {
                category: Some(Category::Gold),
                recipient: if gold.is_some() {
                    Recipient::Container
                } else {
                    Recipient::MainContainer
                },
                recipient_id: gold,
            }],
            obtain: vec![],
            fallback_to_main: false,
        };
        outbox.bevy_quick_loot_destinations_response(&GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: encode_quick_loot_destinations(&saved)
                .map_err(|error| format!("{error:?}"))?,
        });
        app.update();
        Ok(())
    };
    open(&mut app)?;
    answer(&mut app, &mut commands, None)?;
    assert_eq!(pictures(&mut app), [2854]);
    let expected = panel(&app)?;
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .quick_loot_dispatch_bound(
                &expected,
                Kind::Request(Action::Managed(DestinationEdit::Set(
                    DestinationKind::Loot,
                    Some(Category::Gold),
                    Some(bag.handle),
                ))),
            )
    );
    let _ = commands.try_recv()?;
    outbox.bevy_quick_loot_destinations_response(&GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: vec![],
    });
    app.update();
    answer(&mut app, &mut commands, Some(id))?;
    assert_eq!(pictures(&mut app), [2853]);
    Ok(())
}

/// The pictures in the list of the categories.
fn pictures(app: &mut App) -> Vec<u16> {
    let world = app.world_mut();
    let list = world
        .query::<(Entity, &Name)>()
        .iter(world)
        .find_map(|(entity, name)| (name.as_str() == "quick_loot.destinations").then_some(entity));
    list.map_or_else(Vec::new, |list| item_facts::pictures_in(app, list))
}
