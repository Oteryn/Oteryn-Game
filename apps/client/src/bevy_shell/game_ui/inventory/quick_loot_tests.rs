type QuickLootMenu = (
    App,
    tokio::sync::mpsc::UnboundedReceiver<crate::combat_input::PlayCommand>,
    ItemEntry,
);

fn open_quick_loot_item_menu(corpse: bool) -> Result<QuickLootMenu, Box<dyn std::error::Error>> {
    use bevy::asset::AssetPlugin;
    use bevy::picking::{backend::HitData, pointer::PointerButton};
    use oteryn_session::container_tree::{ContainerView, ContainerViews};
    let (link, commands, outbox) = play_channel();
    let item = entry(7, 3)?;
    let sibling = entry(8, 3)?;
    let container = entry(9, 1)?;
    PlayLink::bevy_items_fixture(
        &outbox,
        Some(CharacterInventory {
            main_backpack: Some(container),
            ..Default::default()
        }),
        Some(ContainerViews {
            views: vec![ContainerView {
                view_id: 0,
                container_handle: container.handle,
                parent_handle: None,
                capacity: 8,
                entries: if corpse { vec![] } else { vec![item, sibling] },
                browse: None,
            }],
        }),
        false,
        true,
    );
    if corpse {
        outbox.push(vec![SessionEvent::OpenContainer(AppliedDelta {
            server_sequence: 1,
            base_revision: 0,
            new_revision: 1,
            value: oteryn_session::OpenContainer {
                container_handle: Some(entry(10, 1)?.handle),
                entries: vec![item, sibling],
            },
        })]);
    }
    outbox.bevy_quick_loot_selected(true);
    let mut owner = host(link)?;
    owner.settings.preferences.controls.scheme = crate::play::MouseScheme::LeftSmart;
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
    .insert_non_send(owner)
    .add_systems(
        Startup,
        (super::super::super::ui::setup, super::super::setup).chain(),
    )
    .add_systems(Update, super::super::project);
    install(&mut app);
    app.update();

    let entity = app
        .world_mut()
        .query::<(Entity, &Slot)>()
        .iter(app.world())
        .find_map(|(entity, slot)| (slot.item == Some(item)).then_some(entity))
        .ok_or("visible item slot")?;
    app.world_mut().trigger(PointerClick {
        entity,
        button: PointerButton::Secondary,
        pointer: pointer(),
        hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
        duration: std::time::Duration::ZERO,
        count: 1,
    });
    app.update();
    Ok((app, commands, item))
}

#[test]
fn carried_container_menu_omits_quick_loot() -> TestResult {
    let (mut app, _, _) = open_quick_loot_item_menu(false)?;
    let mut labels = app.world_mut().query::<&Text>();
    assert!(labels.iter(app.world()).any(|label| label.0 == "Look"));
    assert!(!labels.iter(app.world()).any(|label| label.0 == "Quick Loot"));
    Ok(())
}

#[test]
fn corpse_quick_loot_context_encodes_the_clicked_item_handle() -> TestResult {
    use oteryn_session::quick_loot::{
        CAPABILITY_QUICK_LOOT_V1, COMMAND_TYPE_QUICK_LOOT, QuickLootAction,
        decode_quick_loot_view_request,
    };

    let (mut app, mut commands, item) = open_quick_loot_item_menu(true)?;
    let action = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(label, parent)| (label.0 == "Quick Loot").then_some(parent.parent()))
        .ok_or("Quick Loot context action")?;
    assert!(commands.try_recv().is_err());
    app.world_mut().trigger(Activate { entity: action });

    let crate::combat_input::PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
        return Err("expected a Quick Loot command".into());
    };
    assert_eq!(command.capability, CAPABILITY_QUICK_LOOT_V1);
    assert_eq!(command.command_type, COMMAND_TYPE_QUICK_LOOT);
    let child = [42; 16];
    let request = decode_quick_loot_view_request(&command.payload, |handle| {
        (handle == item.handle).then_some(child)
    })
    .map_err(|error| format!("{error:?}"))?;
    assert_eq!(request.action, QuickLootAction::Click);
    assert_eq!(request.corpse, Some(child));
    assert!(commands.try_recv().is_err());
    Ok(())
}
