use super::*;

#[test]
fn a_click_that_moved_on_its_own_slot_neither_moves_nor_prompts() -> TestResult {
    use bevy::picking::{
        backend::HitData,
        events::{PointerDragDrop, PointerDragStart},
        pointer::PointerButton,
    };
    for counted in [false, true] {
        let (link, mut commands, outbox) = play_channel();
        let item = entry(8, 7)?;
        PlayLink::bevy_items_fixture(
            &outbox,
            Some(CharacterInventory {
                main_backpack: None,
                entries: vec![item],
                equipment: vec![],
            }),
            Some(Default::default()),
            counted,
            true,
        );
        let owner = host(link)?;
        let generation = owner.generation();
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_non_send(owner)
            .init_resource::<InventoryUi>();
        let slot = app
            .world_mut()
            .spawn(Slot {
                generation,
                location: Location::Inventory,
                item: Some(item),
                destination: Some(ItemMoveDestination::MainBackpack),
            })
            .observe(actions::drag_start)
            .observe(actions::drag_drop)
            .id();
        app.world_mut().trigger(PointerDragStart {
            entity: slot,
            pointer: pointer(),
            button: PointerButton::Primary,
            hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
        });
        app.world_mut().trigger(PointerDragDrop {
            entity: slot,
            pointer: pointer(),
            button: PointerButton::Primary,
            dropped: slot,
            hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
        });
        assert!(commands.try_recv().is_err(), "counted {counted}");
        let movement = app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .item_movement();
        assert!(movement.prompt.is_none() && movement.dragged.is_none() && !movement.pending);
    }
    Ok(())
}

#[test]
fn classic_controls_open_the_item_menu_with_ctrl_and_either_button() -> TestResult {
    use bevy::picking::{backend::HitData, pointer::PointerButton};
    for button in [PointerButton::Secondary, PointerButton::Primary] {
        let (link, mut commands, outbox) = play_channel();
        let item = entry(77, 1)?;
        inventory(&outbox, vec![item]);
        let mut owner = host(link)?;
        owner.settings.preferences.controls.scheme = crate::play::MouseScheme::Classic;
        let slot = Slot {
            generation: owner.generation(),
            location: Location::Inventory,
            item: Some(item),
            destination: None,
        };
        let mut keys = ButtonInput::<KeyCode>::default();
        keys.press(KeyCode::ControlLeft);
        let mut app = App::new();
        app.insert_non_send(owner)
            .init_resource::<InventoryUi>()
            .insert_resource(keys)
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
        assert_eq!(
            app.world()
                .resource::<InventoryUi>()
                .menu
                .map(|menu| menu.0),
            Some(slot),
            "{button:?}"
        );
        assert!(commands.try_recv().is_err(), "Ctrl opens the menu, not use");
    }
    Ok(())
}
