use super::{
    tests::{TestResult, fixture, slot},
    *,
};
use crate::play::play_channel;

#[test]
fn action_slot_artwork_uses_inventory_appearance_and_stack_count() -> TestResult {
    use crate::bevy_shell::game_ui::projection::ItemArtwork;
    use crate::play::{BarAction, ItemUseMode, PlayLink};

    let (mut app, _) = fixture()?;
    let (link, _, outbox) = play_channel();
    let item = oteryn_session::ItemEntry {
        appearance_id: 17,
        handle: 7.try_into()?,
        item_definition_ref: 42.try_into()?,
        count: 3.try_into()?,
        sub_type: 7,
    };
    PlayLink::bevy_items_fixture(
        &outbox,
        Some(oteryn_session::CharacterInventory {
            main_backpack: None,
            entries: vec![item],
            equipment: Vec::new(),
        }),
        Some(Default::default()),
        true,
        true,
    );
    assert!(link.assign_bar_action(
        0,
        BarAction::Use {
            definition: item.item_definition_ref,
            sub_type: Some(item.sub_type),
            mode: ItemUseMode::Use,
        }
    ));
    outbox.bevy_hotkey_equip_items(vec![item.item_definition_ref.get()]);
    assert!(link.assign_bar_action(
        1,
        BarAction::Equip {
            definition: item.item_definition_ref,
            upgrade_tier: 0,
        }
    ));
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner.settings.sync_bar_actions(&link);
        owner.play.as_mut().ok_or("play")?.link = link;
    }
    app.update();
    for index in [0, 1] {
        let entity = slot(&mut app, index)?;
        let artwork = app
            .world_mut()
            .query::<(&ChildOf, &ItemArtwork)>()
            .iter(app.world())
            .find_map(|(parent, artwork)| (parent.parent() == entity).then_some(artwork))
            .ok_or("item artwork missing from action slot")?;
        assert_eq!(
            artwork.key,
            (item.appearance_id, item.count.get(), item.sub_type)
        );
        assert!(artwork.show_count);
    }
    Ok(())
}

#[test]
fn action_slot_spell_art_waits_for_a_loaded_in_bounds_cell() -> TestResult {
    use bevy::render::render_resource::Extent3d;
    use oteryn_session::spell_catalog::{SpellCatalogEntry, encode_catalog};

    let (mut app, _) = fixture()?;
    let (link, _, outbox) = play_channel();
    let spell = SpellCatalogEntry {
        cast_index: 71,
        name: "Fierce Berserk".into(),
        words: "exori gran".into(),
        level: 90,
        mana: 340,
        mana_percent: false,
        soul: 0,
        learned: true,
        available: true,
        cooldown_groups: vec![1],
        rune_item: None,
        needs_direction: None,
        target_or_direction: None,
    };
    let light_healing = SpellCatalogEntry {
        cast_index: 2,
        name: "Light Healing".into(),
        words: "exura".into(),
        ..spell.clone()
    };
    let blank_rune = SpellCatalogEntry {
        cast_index: 3,
        name: "Blank Rune".into(),
        words: "adori blank".into(),
        ..spell.clone()
    };
    let catalog = encode_catalog(&[light_healing, blank_rune, spell.clone()])
        .map_err(|error| format!("{error:?}"))?;
    crate::play::feature_0287_actor_spell_catalog::protocol::bevy_catalog_fixture(
        &outbox, catalog,
    )?;
    for (slot, name, words) in [
        (0, "Blank Rune", "adori blank"),
        (1, spell.name.as_str(), spell.words.as_str()),
        (2, spell.name.as_str(), "wrong incantation"),
        (3, "Light Healing", "exura"),
        (4, "Berserk", "exori"),
    ] {
        assert!(link.assign_bar_action(
            slot,
            crate::play::BarAction::Spell {
                name: name.into(),
                words: words.into(),
                aim: Default::default(),
            },
        ));
    }
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner.settings.sync_bar_actions(&link);
        owner.play.as_mut().ok_or("play")?.link = link;
    }
    app.update();
    let sheet = app
        .world()
        .resource::<AssetServer>()
        .get_handle::<Image>("images/game/spells/spell-icons-32x32.png")
        .ok_or("projection did not request the spell sheet")?;
    let mut images = app.world_mut().query::<(&SlotIcon, &ImageNode)>();
    let mut captions = app.world_mut().query::<(&SlotCaption, &Text)>();
    let mut assert_slot = |world: &World, slot: usize, rect: Option<Rect>| {
        let caption = captions.iter(world).find(|(caption, _)| caption.0 == slot);
        assert_eq!(
            caption.map(|(_, text)| text.0.is_empty()),
            Some(rect.is_some()),
            "slot {slot} caption"
        );
        let image = images.iter(world).find(|(icon, _)| icon.0 == slot);
        assert_eq!(
            image.map(|(_, image)| image.rect.map(|rect| (rect, image.image.id()))),
            Some(rect.map(|rect| (rect, sheet.id()))),
            "slot {slot} artwork"
        );
    };
    assert!(!app.world().resource::<Assets<Image>>().contains(sheet.id()));
    assert_slot(app.world(), 1, None);

    let cell = Rect::new(21. * 32., 0., 22. * 32., 32.);
    for (width, height, expected) in [(703, 32, None), (704, 31, None), (704, 32, Some(cell))] {
        let mut image = Image::default();
        image.resize(Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        });
        app.world_mut()
            .resource_mut::<Assets<Image>>()
            .insert(sheet.id(), image)?;
        app.update();
        assert_slot(app.world(), 1, expected);
    }
    assert_slot(app.world(), 0, None);
    assert_slot(app.world(), 2, None);
    assert_slot(app.world(), 3, Some(Rect::new(5. * 32., 0., 6. * 32., 32.)));
    assert_slot(app.world(), 4, None);
    app.world_mut()
        .resource_mut::<Assets<Image>>()
        .remove(sheet.id());
    app.update();
    assert_slot(app.world(), 1, None);
    Ok(())
}
