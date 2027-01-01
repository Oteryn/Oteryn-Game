use super::*;

#[test]
fn proficiency_search_edits_filter_rows_without_changing_identity() -> Result {
    let (mut app, _commands, _) = app()?;
    let mut fields = app.world_mut().query::<&mut bevy::text::EditableText>();
    fields
        .single_mut(app.world_mut())?
        .editor_mut()
        .set_text("AxE");
    // The field reports the text in the first frame at the latest, the list follows in the next.
    app.update();
    app.update();
    assert_eq!(app.world().resource::<State>().order, [1]);
    Ok(())
}

#[test]
fn reset_clears_the_selected_level_at_once() -> Result {
    let (mut app, mut commands, outbox) = app()?;
    click(&mut app, |kind| matches!(kind, Kind::Weapon(0)))?;
    app.update();
    click(&mut app, |kind| matches!(kind, Kind::Reset))?;
    let sent = command(&outbox, &mut commands)?;
    let selection = SelectPerkRequest::decode(&sent.payload).ok_or("perk request")?;
    assert_eq!(
        (selection.definition.get(), selection.level, selection.perk),
        (258, 0, None)
    );
    Ok(())
}

#[test]
fn equipped_weapon_hud_opens_live_track_and_flags_an_unspent_perk() -> Result {
    use oteryn_client_runtime::equipment::{
        CharacterInventory, EquipmentSlot, EquippedItem, ItemEntry,
    };
    let (mut app, _commands, outbox) = app()?;
    let bar = app.world_mut().spawn_empty().id();
    app.insert_resource(crate::bevy_shell::game_ui::StatusBar(bar));
    app.world_mut().resource_scope(|world, skin: Mut<Skins>| {
        crate::bevy_shell::ui::toolbar::grid::spawn(&mut world.commands(), &skin, bar);
    });
    app.world_mut().flush();
    let mut page = catalogue(200);
    page.entries[0].levels[1].selected = None;
    // Publish a fresh catalogue over the live owner.
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    link.weapon_proficiency_request(Intent::Catalogue);
    publish(&outbox, &page)?;
    crate::play::PlayLink::bevy_items_fixture(
        &outbox,
        Some(CharacterInventory {
            equipment: vec![EquippedItem {
                slot: EquipmentSlot::RightHand,
                item: ItemEntry {
                    appearance_id: 0,
                    handle: 5.try_into()?,
                    item_definition_ref: 258.try_into()?,
                    count: 1.try_into()?,
                    sub_type: 0,
                },
            }],
            ..Default::default()
        }),
        None,
        false,
        true,
    );
    app.update();
    click(&mut app, |kind| matches!(kind, Kind::Close))?;
    app.update();
    let entity = app
        .world_mut()
        .query::<(Entity, &Text)>()
        .iter(app.world())
        .find_map(|(e, t)| (t.0 == "Sword · 200 / 400 XP (50%)").then_some(e))
        .ok_or("equipped progress")?;
    let mut badges = app
        .world_mut()
        .query_filtered::<&Node, With<crate::bevy_shell::ui::toolbar::grid::UnusedPerk>>();
    assert_eq!(badges.single(app.world())?.display, Display::Flex);
    // The bar itself has the sign too: the held sword has a reached level without a perk.
    let mut signs = app
        .world_mut()
        .query_filtered::<&Node, With<track::FreePerk>>();
    assert_eq!(signs.single(app.world())?.display, Display::Flex);
    assert!(
        app.world_mut()
            .query::<(&Name, &Node)>()
            .iter(app.world())
            .any(
                |(name, node)| name.as_str() == "Progress to next weapon level"
                    && node.width == percent(0.)
            )
    );
    let button = app
        .world()
        .get::<ChildOf>(entity)
        .ok_or("HUD track")?
        .parent();
    let hint = app
        .world()
        .get::<crate::bevy_shell::game_ui::parts::HoverText>(button)
        .ok_or("the hint of the bar")?;
    assert_eq!(
        hint.0,
        "Proficiency progress: 0 / 100\n100 XP to the next level"
    );
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .weapon_proficiency_request(Intent::Browse);
    app.world_mut().trigger(Activate { entity: button });
    let panel = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .weapon_proficiency_panel();
    assert!(panel.open);
    assert_eq!(panel.weapon, 258);
    app.update();
    click(&mut app, |kind| matches!(kind, Kind::Close))?;
    crate::play::PlayLink::bevy_items_fixture(
        &outbox,
        Some(CharacterInventory::default()),
        None,
        false,
        true,
    );
    app.update();
    assert_eq!(badges.single(app.world())?.display, Display::Flex);
    Ok(())
}

#[test]
fn weapon_filters_use_inspected_requirements_and_keep_catalogue_identity() -> Result {
    use oteryn_client_ui::inspection::{InspectedItem, Reply, Request, encode_reply};
    let (mut app, _commands, outbox) = app()?;
    outbox.bevy_hud_skills_fixture()?;
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    link.bevy_item_details_selected(true);
    use oteryn_client_runtime::cyclopedia_character::{GeneralStats, TabExtension, TabView};
    outbox.bevy_cyclopedia_initialize(true, true, false);
    link.cyclopedia_character_request(oteryn_client_ui::cyclopedia_character::Intent::Tab);
    outbox.bevy_cyclopedia_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: TabView::GeneralStats(GeneralStats::default())
            .encode_extended(&TabExtension {
                vocation_id: Some(3),
                deaths: None,
            })
            .map_err(|e| format!("{e:?}"))?,
    });
    for (definition, kind, level) in [(258, "sword, two-handed", "25"), (259, "axe", "45")] {
        assert!(link.inspect(Request::Catalogue(definition)));
        link.bevy_item_details_response(&GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: encode_reply(&Reply {
                status: 1,
                requests: vec![],
                catalogue: None,
                items: vec![InspectedItem {
                    slot: 0,
                    definition_ref: definition,
                    count: 1,
                    tier: 0,
                    name: kind.into(),
                    attributes: vec![
                        ("Weapon Type".into(), kind.into()),
                        ("Required Level".into(), level.into()),
                    ],
                }],
            })
            .map_err(|_| "encode")?,
        });
    }
    use filters::Change;
    let toggle = |app: &mut App, change: Change| -> Result {
        click(app, |kind| kind == Kind::Filter(change))?;
        app.update();
        Ok(())
    };
    let rows = |app: &App| app.world().resource::<State>().order.clone();
    toggle(&mut app, Change::Vocation)?;
    assert!(
        rows(&app).is_empty(),
        "OTClient lists swords and axes for knights only"
    );
    toggle(&mut app, Change::Vocation)?;
    toggle(&mut app, Change::Level)?;
    assert_eq!(rows(&app), [0]);
    toggle(&mut app, Change::OneHand)?;
    assert!(rows(&app).is_empty());
    toggle(&mut app, Change::TwoHands)?;
    assert_eq!(rows(&app), [0]);
    assert!(!chosen(&mut app, |kind| kind == Kind::Filter(Change::OneHand)));
    assert!(chosen(&mut app, |kind| kind == Kind::Filter(Change::TwoHands)));
    toggle(&mut app, Change::TwoHands)?;
    toggle(&mut app, Change::Level)?;
    assert_eq!(rows(&app), [0, 1]);
    Ok(())
}

#[test]
fn review_summary_row_requires_inspecting_the_weapon() -> Result {
    use oteryn_client_ui::inspection::{InspectedItem, Reply, Request, catalogue, encode_reply};
    let (mut app, _commands, _outbox) = app()?;
    let owner = app.world().non_send::<HostOwner>();
    let link = owner
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .bevy_item_details_link();
    link.bevy_item_details_selected(true);
    let page = catalogue::PageQuery::new(0, "", "").map_err(|_| "query")?;
    assert!(link.inspect(Request::CataloguePage(page)));
    link.bevy_item_details_response(&GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: encode_reply(&Reply {
            status: 1,
            requests: vec![],
            items: vec![InspectedItem {
                slot: 0,
                definition_ref: 258,
                count: 1,
                tier: 0,
                name: "Sword".into(),
                attributes: vec![("Category".into(), "Weapons".into())],
            }],
            catalogue: Some(catalogue::Page {
                next: None,
                categories: vec![],
            }),
        })
        .map_err(|_| "reply")?,
    });
    let swords = filters::CATEGORIES
        .iter()
        .position(|(_, word)| *word == "sword")
        .ok_or("the swords")?;
    let world = app.world_mut();
    let source = world
        .query_filtered::<Entity, With<parts::Combo>>()
        .single(world)?;
    world.trigger(ValueChange {
        source,
        value: swords,
        is_final: true,
    });
    app.update();
    assert_eq!(
        link.inspection_panel().last_request,
        Some(Request::Catalogue(258))
    );
    assert!(app.world().resource::<State>().filters.rows.is_empty());
    link.bevy_item_details_response(&GatedCommandResult {
        command_id: 2,
        server_sequence: 2,
        status: CommandStatus::Accepted,
        payload: encode_reply(&Reply {
            status: 1,
            requests: vec![],
            catalogue: None,
            items: vec![InspectedItem {
                slot: 0,
                definition_ref: 258,
                count: 1,
                tier: 0,
                name: "Sword".into(),
                attributes: vec![("Weapon Type".into(), "sword".into())],
            }],
        })
        .map_err(|_| "reply")?,
    });
    app.update();
    assert_eq!(app.world().resource::<State>().filters.rows, [0]);
    // Refusing the next row leaves the first confirmed row intact. Retry the
    // same row without another user action after the shared request settles.
    let refusal = GatedCommandResult {
        command_id: 3,
        server_sequence: 3,
        status: CommandStatus::Rejected,
        payload: vec![],
    };
    link.bevy_item_details_response(&refusal);
    app.update();
    assert!(!link.inspection_panel().pending);
    app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
        std::time::Duration::from_secs(11),
    ));
    app.update();
    let inspected = link.inspection_panel();
    assert!(inspected.pending);
    assert_eq!(inspected.last_request, Some(Request::Catalogue(259)));
    Ok(())
}

/// The Sword with both levels saved and what its first slot holds.
fn shaped_sword(slot: Option<bool>) -> std::result::Result<Fixture, Box<dyn std::error::Error>> {
    let (mut app, mut commands, outbox) = app()?;
    outbox.bevy_proficiency_state_initialize();
    app.update();
    click(&mut app, |kind| matches!(kind, Kind::Refresh))?;
    assert_eq!(command(&outbox, &mut commands)?.kind, 660);
    let mut page = catalogue(400);
    page.entries[0].levels[1].selected = Some(0);
    publish(&outbox, &page)?;
    app.update();
    // The reading of the slots follows the catalogue by itself or with the choice of the weapon.
    click(&mut app, |kind| matches!(kind, Kind::Weapon(0)))?;
    app.update();
    assert_eq!(command(&outbox, &mut commands)?.kind, 732);
    reply(&outbox, 2, first_slot(9, slot)?);
    app.update();
    Ok((app, commands, outbox))
}

#[test]
fn no_perk_is_lost_when_a_slot_shapes_one_of_the_levels() -> Result {
    let (mut app, mut commands, _) = shaped_sword(Some(false))?;
    let refusal = "A slot shapes level 1. Clear the slot before you change this perk.";
    assert!(!says(&mut app, refusal));
    click(&mut app, |kind| matches!(kind, Kind::Reset))?;
    app.update();
    assert!(says(&mut app, refusal));
    assert!(commands.try_recv().is_err(), "a part of the reset was sent");
    click(&mut app, |kind| matches!(kind, Kind::Perk(0, 1)))?;
    click(&mut app, |kind| matches!(kind, Kind::Apply))?;
    app.update();
    assert!(says(&mut app, refusal));
    assert!(commands.try_recv().is_err(), "a refused perk was sent");
    Ok(())
}

#[test]
fn an_occupied_slot_offers_only_what_the_server_accepts() -> Result {
    let enabled = |app: &mut App, wanted: Kind| {
        control(app, |kind| kind == wanted).is_some_and(|entity| {
            app.world()
                .get::<bevy::ui::InteractionDisabled>(entity)
                .is_none()
        })
    };
    for offered in [false, true] {
        let (mut app, _commands, _) = shaped_sword(Some(offered))?;
        show_shaping(&mut app)?;
        for step in [Intent::RankUp, Intent::OrbRank, Intent::ReshapeOffer] {
            assert_eq!(enabled(&mut app, Kind::Shape(step)), !offered, "{step:?}");
        }
        for level in 0..2 {
            assert!(!enabled(&mut app, Kind::Modify(level)), "slot 1 is taken");
        }
        assert!(says(
            &mut app,
            "Choose the empty slot to shape another level."
        ));
        click(&mut app, |kind| matches!(kind, Kind::Slot(2)))?;
        app.update();
        assert!(!enabled(&mut app, Kind::Modify(0)), "slot 1 shapes level 1");
        assert!(enabled(&mut app, Kind::Modify(1)));
    }
    Ok(())
}

#[test]
fn a_refused_read_of_the_slots_is_told_and_repeated_with_refresh() -> Result {
    let waiting = "Shaping: waiting for the committed slot state";
    let refused = "The server sent no shaping for this weapon. Refresh asks again.";
    let (mut app, mut commands, outbox) = app()?;
    outbox.bevy_proficiency_state_initialize();
    app.update();
    click(&mut app, |kind| matches!(kind, Kind::Weapon(0)))?;
    assert_eq!(command(&outbox, &mut commands)?.kind, 732);
    app.update();
    show_shaping(&mut app)?;
    assert!(says(&mut app, waiting));
    outbox.bevy_proficiency_result(&GatedCommandResult {
        command_id: 2,
        status: CommandStatus::Rejected,
        server_sequence: 2,
        payload: vec![],
    });
    app.update();
    assert!(says(&mut app, refused) && !says(&mut app, waiting));
    click(&mut app, |kind| matches!(kind, Kind::Refresh))?;
    assert_eq!(command(&outbox, &mut commands)?.kind, 660);
    publish(&outbox, &catalogue(150))?;
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    link.weapon_proficiency_tick(std::time::Instant::now());
    assert_eq!(command(&outbox, &mut commands)?.kind, 732);
    reply(&outbox, 3, first_slot(9, None)?);
    app.update();
    assert!(says(&mut app, "Empty"));
    Ok(())
}
