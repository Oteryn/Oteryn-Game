use super::*;
use crate::play::{PlayLink, play_channel};
use oteryn_session::{AppliedDelta, CharacterInventory, SessionEvent};
mod i18b;

#[path = "tests/clicks.rs"]
mod clicks;
#[path = "tests/equipment_sides.rs"]
mod equipment_sides;

type TestResult = Result<(), Box<dyn std::error::Error>>;
pub(super) fn entry(handle: u64, count: u32) -> Result<ItemEntry, Box<dyn std::error::Error>> {
    Ok(ItemEntry {
        appearance_id: 0,
        handle: handle.try_into()?,
        item_definition_ref: 42.try_into()?,
        count: count.try_into()?,
        sub_type: 0,
    })
}
/// The time on the items is shown from the start and asks the server by itself; a test of it turns
/// the option it needs on.
pub(super) fn quiet(mut app: App) -> App {
    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    owner.settings.preferences.expiry_inventory = false;
    owner.settings.preferences.expiry_containers = false;
    app
}
pub(super) fn host(link: PlayLink) -> Result<HostOwner, Box<dyn std::error::Error>> {
    let mut owner = HostOwner::new(None)?;
    let mut view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    link.use_shared_frontend();
    owner.play = Some(super::super::super::owner::ActivePlay { view, link });
    owner.phase = super::super::super::owner::Phase::Playing;
    Ok(owner)
}
fn inventory(outbox: &crate::play::Outbox, items: Vec<ItemEntry>) {
    outbox.push(vec![SessionEvent::Inventory(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: CharacterInventory {
            main_backpack: None,
            entries: items,
            equipment: vec![],
        },
    })]);
}
#[test]
fn native_activate_opens_current_inventory_handle_once_and_rejects_removed_item() -> TestResult {
    let (link, mut commands, outbox) = play_channel();
    let item = entry(7, 3)?;
    inventory(&outbox, vec![item]);
    outbox.push(vec![SessionEvent::ContainerViews(AppliedDelta {
        server_sequence: 2,
        base_revision: 0,
        new_revision: 1,
        value: Default::default(),
    })]);
    let owner = host(link)?;
    let slot = Slot {
        generation: owner.generation(),
        location: Location::Inventory,
        item: Some(item),
        destination: Some(ItemMoveDestination::MainBackpack),
    };
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .insert_non_send(owner)
        .init_resource::<InventoryUi>();
    let button = app
        .world_mut()
        .spawn(Control::Open(slot))
        .observe(activate)
        .id();
    app.world_mut().trigger(Activate { entity: button });
    assert_eq!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::ContainerView(
            oteryn_session::container_tree::ContainerViewIntent::Open {
                handle: item.handle,
                replace_view: None
            }
        )
    );
    app.world_mut().trigger(Activate { entity: button });
    assert!(commands.try_recv().is_err());
    inventory(&outbox, vec![]);
    app.world_mut().trigger(Activate { entity: button });
    assert!(commands.try_recv().is_err());
    Ok(())
}
#[test]
fn pointer_drag_uses_latest_stack_and_stale_session_sends_nothing() -> TestResult {
    let (link, mut commands, outbox) = play_channel();
    let old = entry(8, 30)?;
    inventory(&outbox, vec![old]);
    let owner = host(link)?;
    let slot = Slot {
        generation: owner.generation(),
        location: Location::Inventory,
        item: Some(old),
        destination: None,
    };
    let latest = entry(8, 7)?;
    inventory(&outbox, vec![latest]);
    assert_eq!(slot.drag(&owner).ok_or("drag")?.count, 7);
    let mut stale = slot;
    stale.generation = stale.generation.saturating_add(1);
    assert!(stale.drag(&owner).is_none());
    assert!(commands.try_recv().is_err());
    Ok(())
}
pub(super) fn pointer() -> bevy::picking::events::Pointer {
    bevy::picking::events::Pointer::new(
        bevy::picking::pointer::PointerId::Mouse,
        bevy::picking::pointer::Location {
            target: bevy::camera::NormalizedRenderTarget::None {
                width: 100,
                height: 100,
            },
            position: Vec2::ZERO,
        },
    )
}
#[test]
fn pointer_drop_dispatches_real_move_without_predicting_inventory() -> TestResult {
    use bevy::picking::{
        backend::HitData,
        events::{PointerDragDrop, PointerDragStart},
        pointer::PointerButton,
    };
    let (link, mut commands, outbox) = play_channel();
    let item = entry(8, 7)?;
    inventory(&outbox, vec![item]);
    let owner = host(link)?;
    let generation = owner.generation();
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .insert_non_send(owner)
        .init_resource::<InventoryUi>();
    let source = app
        .world_mut()
        .spawn(Slot {
            generation,
            location: Location::Inventory,
            item: Some(item),
            destination: None,
        })
        .observe(actions::drag_start)
        .id();
    let target = app
        .world_mut()
        .spawn(Slot {
            generation,
            location: Location::Inventory,
            item: None,
            destination: Some(ItemMoveDestination::MainBackpack),
        })
        .observe(actions::drag_drop)
        .id();
    app.world_mut().trigger(PointerDragStart {
        entity: source,
        pointer: pointer(),
        button: PointerButton::Primary,
        hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
    });
    app.world_mut().trigger(PointerDragDrop {
        entity: target,
        pointer: pointer(),
        button: PointerButton::Primary,
        dropped: source,
        hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
    });
    assert_eq!(
        outbox.fixture_item_move(&commands.try_recv()?),
        Some(oteryn_client_runtime::inventory::MoveRequest {
            source: item.handle,
            destination: ItemMoveDestination::MainBackpack,
            count: None
        })
    );
    let owner = app.world().non_send::<HostOwner>();
    assert_eq!(
        owner
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .inventory_panel()
            .rows(),
        vec![item]
    );
    assert!(
        owner
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .item_movement()
            .pending
    );
    Ok(())
}
#[test]
fn live_inventory_delta_updates_visible_cells_without_inventing_items() -> TestResult {
    use bevy::asset::AssetPlugin;
    let (link, _commands, outbox) = play_channel();
    let item = entry(11, 12)?;
    inventory(&outbox, vec![item]);
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        oteryn_client_ui_bevy::GlobalUiPlugin,
    ))
    .init_asset::<Font>()
    .init_asset::<Image>()
    .init_resource::<ButtonInput<KeyCode>>()
    .init_resource::<ButtonInput<MouseButton>>()
    .insert_non_send(host(link)?)
    .add_systems(
        Startup,
        (super::super::super::ui::setup, super::super::setup).chain(),
    );
    app.add_systems(Update, super::super::project);
    install(&mut app);
    app.update();
    let visible: Vec<_> = app
        .world_mut()
        .query::<&super::super::ItemIcon>()
        .iter(app.world())
        .map(|icon| icon.0)
        .collect();
    assert_eq!(visible, vec![item]);
    let (slot_entity, slot) = app
        .world_mut()
        .query::<(Entity, &Slot)>()
        .iter(app.world())
        .find_map(|(entity, slot)| (slot.item == Some(item)).then_some((entity, *slot)))
        .ok_or("visible slot")?;
    app.world_mut().trigger(Activate {
        entity: slot_entity,
    });
    assert_eq!(app.world().resource::<InventoryUi>().selection, Some(slot));
    app.update();
    assert_eq!(
        app.world().get::<Slot>(slot_entity),
        Some(&slot),
        "selection must retain picking identity"
    );
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == "Count: 12")
    );
    let changed = entry(11, 4)?;
    inventory(&outbox, vec![changed]);
    app.update();
    let visible: Vec<_> = app
        .world_mut()
        .query::<&super::super::ItemIcon>()
        .iter(app.world())
        .map(|icon| icon.0)
        .collect();
    assert_eq!(visible, vec![changed]);
    inventory(&outbox, vec![]);
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&super::super::ItemIcon>()
            .iter(app.world())
            .count(),
        0
    );
    Ok(())
}
#[test]
fn inventory_panel_shows_server_capacity_as_tibia_cap() -> TestResult {
    use bevy::asset::AssetPlugin;
    use oteryn_session::inventory_capacity::InventoryCapacity;
    let (link, _commands, outbox) = play_channel();
    inventory(&outbox, vec![entry(11, 1)?]);
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        oteryn_client_ui_bevy::GlobalUiPlugin,
    ))
    .init_asset::<Font>()
    .init_asset::<Image>()
    .init_resource::<ButtonInput<KeyCode>>()
    .init_resource::<ButtonInput<MouseButton>>()
    .insert_non_send(host(link)?)
    .add_systems(
        Startup,
        (super::super::super::ui::setup, super::super::setup).chain(),
    );
    app.add_systems(Update, super::super::project);
    install(&mut app);
    app.update();
    // The Cap box: an 8 px "Cap" caption over the free capacity in oz.
    let texts = |app: &mut App| -> Vec<String> {
        let boxes: Vec<Entity> = app
            .world_mut()
            .query::<(Entity, &Name)>()
            .iter(app.world())
            .filter(|(_, name)| name.as_str() == "Cap")
            .map(|(entity, _)| entity)
            .collect();
        boxes
            .into_iter()
            .flat_map(|entity| {
                app.world()
                    .get::<Children>(entity)
                    .into_iter()
                    .flatten()
                    .filter_map(|child| app.world().get::<Text>(*child))
                    .map(|text| text.0.clone())
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
            .chunks(2)
            .map(|pair| pair.join(": "))
            .collect()
    };
    // A session without capability 508 never receives a capacity: the box shows no value.
    assert_eq!(texts(&mut app), ["Cap: —"]);
    let capacity = |free| {
        vec![SessionEvent::InventoryCapacity(AppliedDelta {
            server_sequence: 2,
            base_revision: 1,
            new_revision: 2,
            value: InventoryCapacity {
                capacity: 60_000,
                free,
            },
        })]
    };
    outbox.push(capacity(58_750));
    app.update();
    // Tenths of an ounce from 100 to 1000, as `onFreeCapacityChange` writes them.
    assert!(texts(&mut app).contains(&"Cap: 587.5".to_owned()));
    outbox.push(capacity(41_299));
    app.update();
    let shown = texts(&mut app);
    assert!(shown.contains(&"Cap: 412.9".to_owned()));
    assert!(!shown.contains(&"Cap: 587.5".to_owned()));
    // The next precision starts just over 99, 999 and 99999 ounces.
    for (free, caption) in [
        (9_900, "Cap: 99"),
        (9_955, "Cap: 99.5"),
        (99_950, "Cap: 999"),
        (9_999_950, "Cap: 99k"),
    ] {
        outbox.push(capacity(free));
        app.update();
        assert!(texts(&mut app).contains(&caption.to_owned()), "{free}");
    }
    Ok(())
}
#[test]
fn split_buttons_dispatch_selected_count_once_and_reject_an_old_prompt() -> TestResult {
    let (link, mut commands, outbox) = play_channel();
    let item = entry(13, 9)?;
    PlayLink::bevy_items_fixture(
        &outbox,
        Some(CharacterInventory {
            main_backpack: None,
            entries: vec![item],
            equipment: vec![],
        }),
        Some(Default::default()),
        true,
        true,
    );
    assert!(link.item_drag_begin(DragItem {
        equipped: false,
        handle: item.handle,
        count: item.count.get()
    }));
    link.item_drag_drop(Some(ItemMoveDestination::MainBackpack));
    let owner = host(link)?;
    let prompt = Prompt {
        generation: owner.generation(),
        item: DragItem {
            equipped: false,
            handle: item.handle,
            count: item.count.get(),
        },
        destination: ItemMoveDestination::MainBackpack,
    };
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .insert_non_send(owner)
        .insert_resource(InventoryUi {
            prompt: Some(prompt),
            split_count: 9,
            ..default()
        });
    let decrease = app
        .world_mut()
        .spawn(Control::Count(prompt, -1))
        .observe(activate)
        .id();
    let mut stale = prompt;
    stale.generation = stale.generation.saturating_add(1);
    let old = app
        .world_mut()
        .spawn(Control::Confirm(stale))
        .observe(activate)
        .id();
    app.world_mut().trigger(Activate { entity: old });
    assert!(commands.try_recv().is_err());
    app.world_mut().trigger(Activate { entity: decrease });
    app.world_mut().trigger(Activate { entity: decrease });
    let confirm = app
        .world_mut()
        .spawn(Control::Confirm(prompt))
        .observe(activate)
        .id();
    app.world_mut().trigger(Activate { entity: confirm });
    assert_eq!(
        outbox.fixture_item_move(&commands.try_recv()?),
        Some(oteryn_client_runtime::inventory::MoveRequest {
            source: item.handle,
            destination: ItemMoveDestination::MainBackpack,
            count: Some(7)
        })
    );
    app.world_mut().trigger(Activate { entity: confirm });
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn modal_fence_context_menu_blocks_background_and_keeps_its_own_open_command() -> TestResult {
    use bevy::asset::AssetPlugin;
    use bevy::ecs::system::RunSystemOnce;
    let (link, mut commands, outbox) = play_channel();
    let item = entry(7, 3)?;
    inventory(&outbox, vec![item]);
    outbox.push(vec![SessionEvent::ContainerViews(AppliedDelta {
        server_sequence: 2,
        base_revision: 0,
        new_revision: 1,
        value: Default::default(),
    })]);
    let owner = host(link)?;
    let slot = Slot {
        generation: owner.generation(),
        location: Location::Inventory,
        item: Some(item),
        destination: Some(ItemMoveDestination::MainBackpack),
    };
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Font>()
        .init_asset::<Image>()
        .insert_non_send(owner)
        .init_resource::<InventoryUi>()
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    app.update();
    let outside = app
        .world_mut()
        .spawn(Control::Open(slot))
        .observe(activate)
        .id();
    app.world_mut()
        .run_system_once(move |mut commands: Commands, skins: Res<Skins>| {
            dialogs::context(
                &mut commands,
                &skins,
                slot,
                Vec2::ZERO,
                super::extras::ItemExtras {
                    kind: super::extras::MenuKind::Container,
                    ..Default::default()
                },
            )
        })
        .map_err(|error| format!("context menu fixture: {error:?}"))?;
    app.world_mut().trigger(Activate { entity: outside });
    assert!(
        commands.try_recv().is_err(),
        "background open escaped the context menu"
    );
    let child = app
        .world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .find_map(|(entity, control)| {
            (entity != outside && matches!(control, Control::Open(_))).then_some(entity)
        })
        .ok_or("context Open")?;
    app.world_mut().trigger(Activate { entity: child });
    assert_eq!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::ContainerView(
            oteryn_session::container_tree::ContainerViewIntent::Open {
                handle: item.handle,
                replace_view: None
            }
        )
    );
    Ok(())
}

#[path = "tests/amount.rs"]
mod amount;
#[path = "tests/batch10_slot_clicks.rs"]
mod batch10_slot_clicks;
#[path = "tests/batch11_stacks.rs"]
mod batch11_stacks;
#[path = "tests/batch11_windows.rs"]
mod batch11_windows;
#[path = "tests/batch12_contents.rs"]
mod batch12_contents;
#[path = "tests/batch12_expiry.rs"]
mod batch12_expiry;
#[path = "tests/batch12_purse.rs"]
mod batch12_purse;
#[path = "tests/batch13_letter.rs"]
mod batch13_letter;
#[path = "tests/batch14_soul_cap.rs"]
mod batch14_soul_cap;
#[path = "tests/batch19_minimised.rs"]
mod batch19_minimised;
#[path = "tests/batch20_expiry.rs"]
mod batch20_expiry;
#[path = "tests/batch25_parcel.rs"]
mod batch25_parcel;
#[path = "tests/batch27_house.rs"]
mod batch27_house;
#[path = "tests/batch29_inbox.rs"]
mod batch29_inbox;
#[path = "tests/batch29_repair.rs"]
mod batch29_repair;
#[path = "tests/batch29_store_inbox.rs"]
mod batch29_store_inbox;
#[path = "tests/batch31_manual_sort.rs"]
mod batch31_manual_sort;
#[path = "tests/batch32_letters.rs"]
mod batch32_letters;
#[path = "tests/batch40_blessing.rs"]
mod batch40_blessing;
#[path = "tests/container_sort_menu.rs"]
mod container_sort_menu;
#[path = "tests/extras.rs"]
mod extras;
#[path = "tests/item_commands.rs"]
mod item_commands;
#[path = "tests/item_menu.rs"]
mod item_menu;
#[path = "tests/pointer_bags.rs"]
mod pointer_bags;
#[path = "tests/pointer_moves.rs"]
mod pointer_moves;

#[test]
fn fallback_backpack_contents_can_be_dragged() -> TestResult {
    let (link, _commands, outbox) = play_channel();
    let item = entry(71, 3)?;
    inventory(&outbox, vec![item]);
    let owner = host(link)?;
    let slot = Slot {
        generation: owner.generation(),
        location: Location::Inventory,
        item: Some(item),
        destination: Some(ItemMoveDestination::MainBackpack),
    };
    assert_eq!(
        slot.drag(&owner)
            .ok_or("contents must be draggable")?
            .handle,
        item.handle
    );
    Ok(())
}

#[test]
fn inventory_widget_has_silhouettes_soul_and_cap_and_minimises() -> TestResult {
    use bevy::asset::AssetPlugin;
    let (link, _commands, outbox) = play_channel();
    inventory(&outbox, vec![entry(11, 1)?]);
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        oteryn_client_ui_bevy::GlobalUiPlugin,
    ))
    .init_asset::<Font>()
    .init_asset::<Image>()
    .init_resource::<ButtonInput<KeyCode>>()
    .init_resource::<ButtonInput<MouseButton>>()
    .init_resource::<super::super::shared::EquipmentWidget>()
    .insert_non_send(host(link)?)
    .add_systems(
        Startup,
        (super::super::super::ui::setup, super::super::setup).chain(),
    );
    install(&mut app);
    app.update();
    let mut roots = app
        .world_mut()
        .query_filtered::<&mut Node, With<super::super::GameRoot>>();
    for mut root in roots.iter_mut(app.world_mut()) {
        root.display = Display::Flex;
    }
    app.update();
    let named = |app: &mut App, wanted: &str| -> Vec<Entity> {
        app.world_mut()
            .query::<(Entity, &Name)>()
            .iter(app.world())
            .filter(|(_, name)| name.as_str() == wanted)
            .map(|(entity, _)| entity)
            .collect()
    };
    let size = |app: &App, entity: Entity| {
        app.world()
            .get::<Node>(entity)
            .map(|node| (node.width, node.height))
    };
    let equipment = *named(&mut app, "Equipment").first().ok_or("equipment")?;
    assert_eq!(size(&app, equipment), Some((px(106.), px(142.))));
    let row = *named(&mut app, "equipment.row").first().ok_or("row")?;
    assert_eq!(
        app.world()
            .get::<Node>(row)
            .ok_or("missing node")?
            .column_gap,
        px(2.)
    );
    let columns = named(&mut app, "equipment.column");
    assert_eq!(columns.len(), 3);
    for column in columns {
        assert_eq!(
            app.world()
                .get::<Node>(column)
                .ok_or("missing node")?
                .row_gap,
            px(2.)
        );
    }
    for caption in ["Soul", "Cap"] {
        let stat = *named(&mut app, caption).first().ok_or("stat box")?;
        assert_eq!(size(&app, stat), Some((px(34.), px(20.))));
    }
    let mut keys: Vec<String> = app
        .world_mut()
        .query::<&super::super::art::ArtSlot>()
        .iter(app.world())
        .map(|slot| slot.key.clone())
        .filter(|key| key.starts_with("slot-") || key.starts_with("inventory-"))
        .collect();
    keys.sort();
    // The test equipment list has no slots; the widget buttons are always there.
    assert!(
        [
            "inventory-blessings",
            "inventory-minimise",
            "inventory-purse"
        ]
        .iter()
        .all(|key| keys.iter().any(|shown| shown == key)),
        "{keys:?}"
    );
    let texts: Vec<String> = app
        .world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|text| text.0.clone())
        .collect();
    assert!(!texts.iter().any(|text| text == "Browse ground"));
    let button = |app: &mut App, wanted: super::view::WidgetButton| {
        app.world_mut()
            .query::<(Entity, &super::view::WidgetButton)>()
            .iter(app.world())
            .find(|(_, button)| **button == wanted)
            .map(|(entity, _)| entity)
            .ok_or("widget button")
    };
    // Minimise and Blessings sit in the top left corner, the store inbox in the top right.
    for (wanted, left, right) in [
        (super::view::WidgetButton::Minimise, px(0.), Val::Auto),
        (super::view::WidgetButton::Blessings, px(14.), Val::Auto),
        (super::view::WidgetButton::Purse, Val::Auto, px(0.)),
    ] {
        let entity = button(&mut app, wanted)?;
        let holder = app.world().get::<ChildOf>(entity).ok_or("holder")?.parent();
        let node = app.world().get::<Node>(holder).ok_or("holder node")?;
        assert_eq!(
            (node.position_type, node.left, node.right, node.top),
            (PositionType::Absolute, left, right, px(0.)),
            "{wanted:?}"
        );
    }
    let blessings = button(&mut app, super::view::WidgetButton::Blessings)?;
    app.world_mut()
        .trigger(bevy::ui_widgets::Activate { entity: blessings });
    assert!(
        app.world()
            .resource::<super::super::shared::EquipmentWidget>()
            .blessings
    );
    let minimise = button(&mut app, super::view::WidgetButton::Minimise)?;
    // The slot row is drawn over the button; it and its columns must let the click through.
    let equipment = *named(&mut app, "Equipment").first().ok_or("equipment")?;
    let world = app.world();
    let row = world
        .get::<Children>(equipment)
        .ok_or("equipment children")?
        .iter()
        .find(|child| {
            world
                .get::<Node>(*child)
                .is_some_and(|node| node.position_type == PositionType::Relative)
        })
        .ok_or("slot row")?;
    let columns = world.get::<Children>(row).ok_or("slot columns")?.iter();
    for over in columns.chain([row]) {
        assert_eq!(world.get::<Pickable>(over), Some(&Pickable::IGNORE));
    }
    app.world_mut()
        .trigger(bevy::ui_widgets::Activate { entity: minimise });
    app.update();
    let equipment = *named(&mut app, "Equipment").first().ok_or("equipment")?;
    assert_eq!(size(&app, equipment), Some((px(46.), px(44.))));
    let stats = *named(&mut app, "soulAndCapacity")
        .first()
        .ok_or("compact stats")?;
    assert_eq!(size(&app, stats), Some((px(30.), px(44.))));
    assert_eq!(
        app.world()
            .get::<Children>(stats)
            .ok_or("stat labels")?
            .len(),
        4
    );
    let blessings = button(&mut app, super::view::WidgetButton::Blessings)?;
    let holder = app
        .world()
        .get::<ChildOf>(blessings)
        .ok_or("compact blessings")?
        .parent();
    assert_eq!(
        app.world().get::<Node>(holder).ok_or("holder")?.top,
        px(45.)
    );
    Ok(())
}

#[test]
fn configured_direct_click_opens_the_backpack_without_a_context_menu() -> TestResult {
    use bevy::picking::{backend::HitData, pointer::PointerButton};
    for (scheme, button) in [
        (crate::play::MouseScheme::Classic, PointerButton::Secondary),
        (crate::play::MouseScheme::LeftSmart, PointerButton::Primary),
    ] {
        for main in [true, false] {
            let (link, mut commands, outbox) = play_channel();
            let item = entry(77, 1)?;
            PlayLink::bevy_items_fixture(
                &outbox,
                Some(CharacterInventory {
                    main_backpack: main.then_some(item),
                    entries: vec![item],
                    equipment: vec![],
                }),
                Some(oteryn_session::container_tree::ContainerViews {
                    views: vec![oteryn_session::container_tree::ContainerView {
                        view_id: 0,
                        container_handle: item.handle,
                        parent_handle: None,
                        capacity: 8,
                        entries: vec![],
                        browse: None,
                    }],
                }),
                false,
                true,
            );
            let mut owner = host(link)?;
            owner.settings.preferences.controls.scheme = scheme;
            let slot = Slot {
                generation: owner.generation(),
                location: Location::Inventory,
                item: Some(item),
                destination: None,
            };
            let mut app = App::new();
            app.insert_non_send(owner)
                .init_resource::<InventoryUi>()
                .insert_resource(UiScale(1.));
            let entity = app.world_mut().spawn(slot).observe(slot_click::click).id();
            app.world_mut().trigger(PointerClick {
                entity,
                button,
                pointer: pointer(),
                hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
                duration: std::time::Duration::ZERO,
                count: 1,
            });
            assert!(
                matches!(commands.try_recv()?, crate::combat_input::PlayCommand::ContainerView(oteryn_session::container_tree::ContainerViewIntent::Open {handle,..}) if handle == item.handle)
            );
            assert!(app.world().resource::<InventoryUi>().menu.is_none());
        }
    }
    Ok(())
}

#[test]
fn left_smart_inventory_click_looks_at_a_blocking_item() -> TestResult {
    use bevy::picking::{backend::HitData, pointer::PointerButton};
    use oteryn_client_assets::{
        AppearanceIndex, AssetStore, Catalog,
        world::{MANIFEST_PATH, MANIFEST_SHA256},
    };
    use oteryn_client_ui::world_interaction::menu::Action;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let store = AssetStore::open_pinned(
        &root.join("content/assets/files"),
        &root.join(MANIFEST_PATH),
        MANIFEST_SHA256,
    )?;
    let appearances = AppearanceIndex::load(&store, &Catalog::load(&store)?)?;
    let id = appearances
        .iter()
        .find(|a| a.unpassable && !a.container && !a.multi_use && !a.usable)
        .ok_or("blocking appearance")?
        .id;
    let item = ItemEntry {
        appearance_id: id.try_into()?,
        ..entry(77, 1)?
    };
    let (link, mut commands, outbox) = play_channel();
    PlayLink::bevy_items_fixture(
        &outbox,
        Some(CharacterInventory {
            entries: vec![item],
            ..Default::default()
        }),
        None,
        false,
        true,
    );
    let mut owner = host(link)?;
    owner.settings.preferences.controls.scheme = crate::play::MouseScheme::LeftSmart;
    let view = &mut owner.play.as_mut().ok_or("play")?.view;
    view.prime_icon_assets(root);
    view.prepare_item_icons(std::iter::once(&item))?;
    assert_eq!(
        view.scene().smart_item_action(item.appearance_id),
        Some(Action::Look)
    );
    let slot = Slot {
        generation: owner.generation(),
        location: Location::Inventory,
        item: Some(item),
        destination: None,
    };
    let mut app = App::new();
    app.insert_non_send(owner)
        .init_resource::<InventoryUi>()
        .insert_resource(UiScale(1.));
    let entity = app.world_mut().spawn(slot).observe(slot_click::click).id();
    app.world_mut().trigger(PointerClick {
        entity,
        button: PointerButton::Primary,
        pointer: pointer(),
        hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
        duration: std::time::Duration::ZERO,
        count: 1,
    });
    assert!(
        matches!(commands.try_recv()?,crate::combat_input::PlayCommand::WorldContext(cmd) if cmd.action==Action::Look)
    );
    Ok(())
}

include!("quick_loot_tests.rs");

#[test]
fn reconnect_container_snapshot_replaces_stale_tree_without_duplicate_items() -> TestResult {
    // audit row L12-184
    let (link, _commands, outbox) = play_channel();
    let item = entry(77, 1)?;
    crate::play::PlayLink::bevy_items_fixture(
        &outbox,
        Some(CharacterInventory {
            main_backpack: Some(item),
            entries: vec![item],
            equipment: vec![],
        }),
        Some(Default::default()),
        false,
        true,
    );
    // The dropped mutation is superseded by the re-entry snapshot, which places the handle once.
    crate::play::PlayLink::bevy_items_fixture(
        &outbox,
        Some(CharacterInventory {
            main_backpack: Some(item),
            entries: vec![],
            equipment: vec![],
        }),
        Some(Default::default()),
        false,
        true,
    );
    let inventory = link
        .inventory_panel()
        .inventory
        .ok_or("inventory snapshot")?;
    assert_eq!(
        inventory
            .entries
            .iter()
            .filter(|entry| entry.handle == item.handle)
            .count()
            + usize::from(
                inventory
                    .main_backpack
                    .is_some_and(|entry| entry.handle == item.handle)
            ),
        1
    );
    Ok(())
}

mod tooltip_cases;
