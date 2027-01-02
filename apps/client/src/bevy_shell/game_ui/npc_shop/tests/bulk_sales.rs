#[test]
fn sell_all_visits_owned_sell_quotes_without_row_selection() -> Result {
    bulk_sale(false, false)
}

#[test]
fn sell_all_skips_an_excluded_first_offer_and_finishes_the_queue() -> Result {
    bulk_sale(true, false)
}

/// The server refuses a type it will not buy (an equipped tiered or imbued item); the other
/// owned types are still sold.
#[test]
fn sell_all_moves_past_a_type_the_server_refuses() -> Result {
    bulk_sale(false, true)
}

fn bulk_sale(exclude_first: bool, reject_first: bool) -> Result {
    let (host, mut commands, outbox) = fixture()?;
    let link = &host.play.as_ref().ok_or("play")?.link;
    if exclude_first {
        use oteryn_client_ui::inspection as wire;
        link.bevy_item_details_selected(true);
        link.item_catalogue_open();
        let PlayCommand::ServerMechanic(query) = commands.try_recv()? else {
            return Err("catalogue query".into());
        };
        assert!(matches!(
            wire::decode_request(&query.payload),
            Ok(wire::Request::CatalogueQuery(_))
        ));
        link.bevy_item_details_response(
            &oteryn_client_runtime::server_mechanic::ServerMechanicResponse {
                command_id: 1,
                server_sequence: 1,
                status: oteryn_session::CommandStatus::Accepted,
                payload: wire::encode_reply(&wire::Reply {
                    status: 1,
                    requests: vec![],
                    catalogue: None,
                    items: vec![wire::InspectedItem {
                        slot: 0,
                        definition_ref: 42,
                        count: 1,
                        tier: 0,
                        name: "Sword".into(),
                        attributes: vec![("Category".into(), "Weapons".into())],
                    }],
                })
                .map_err(|e| format!("{e:?}"))?,
            },
        );
        link.item_catalogue_select(42);
        link.catalogue_loot_preference(42, false, true);
        assert!(link.npc_shop_panel().sale_exclusions.contains(&42));
        link.item_catalogue_set_open(false);
    }
    let mut window = link.npc_shop_panel().live.window;
    window.offers = [42, 43, 44]
        .map(|item| npc_service::NpcOffer {
            item_definition_ref: item,
            count: 1,
            side: NpcTradeSide::Sell,
            unit_price: 7,
        })
        .into();
    let item = |id: u32| -> std::result::Result<_, Box<dyn std::error::Error>> {
        Ok(oteryn_session::ItemEntry {
            appearance_id: 0,
            handle: u64::from(id).try_into()?,
            item_definition_ref: id.try_into()?,
            count: 3.try_into()?,
            sub_type: 0,
        })
    };
    outbox.push(vec![
        SessionEvent::NpcTradeWindow(AppliedDelta {
            server_sequence: 8,
            base_revision: 7,
            new_revision: 8,
            value: window,
        }),
        SessionEvent::Inventory(AppliedDelta {
            server_sequence: 9,
            base_revision: 0,
            new_revision: 1,
            value: oteryn_session::CharacterInventory {
                main_backpack: Some(item(1)?),
                entries: vec![item(42)?, item(43)?, item(44)?],
                equipment: vec![],
            },
        }),
    ]);
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        source::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .init_resource::<InputFocus>()
    .insert_non_send(host)
    .add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    app.update();
    let button = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find_map(|(e, a)| matches!(a.kind, Kind::SellAll).then_some(e))
        .ok_or("sell all")?;
    app.world_mut().trigger(Activate { entity: button });
    if reject_first {
        let PlayCommand::NpcShop(request) = next(&mut commands).ok_or("sell all")? else {
            return Err("sell all".into());
        };
        assert_eq!(request.0.offer_index, 0);
        outbox.bevy_npc_sale_rejected();
        app.update();
    }
    let first = u32::from(exclude_first || reject_first);
    for expected in [first, 2] {
        let PlayCommand::NpcShop(request) = next(&mut commands).ok_or("sell all")? else {
            return Err("sell all".into());
        };
        assert_eq!(request.0.offer_index, expected);
        assert!(next(&mut commands).is_none());
        outbox.bevy_npc_sale_accepted();
        app.update();
        if expected == first {
            assert!(
                next(&mut commands).is_none(),
                "inventory still belongs to the previous sale"
            );
            outbox.push(vec![SessionEvent::Inventory(AppliedDelta {
                server_sequence: 10,
                base_revision: 1,
                new_revision: 2,
                value: oteryn_session::CharacterInventory {
                    main_backpack: Some(item(1)?),
                    entries: vec![item(44)?],
                    equipment: vec![],
                },
            })]);
        }
        app.update();
    }
    assert!(next(&mut commands).is_none());
    Ok(())
}

/// The next command, past the weight lookups that the shop itself makes.
fn next(commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>) -> Option<PlayCommand> {
    std::iter::from_fn(|| commands.try_recv().ok())
        .find(|command| !matches!(command, PlayCommand::Feature(query) if query.kind == 153))
}

/// One type for sale, `stacks` single pieces of it in the backpack.
fn one_type(
    stacks: u64,
) -> std::result::Result<oteryn_session::CharacterInventory, Box<dyn std::error::Error>> {
    let entry = |handle: u64, item: u32| -> std::result::Result<_, Box<dyn std::error::Error>> {
        Ok(oteryn_session::ItemEntry {
            appearance_id: 0,
            handle: handle.try_into()?,
            item_definition_ref: item.try_into()?,
            count: 1.try_into()?,
            sub_type: 0,
        })
    };
    Ok(oteryn_session::CharacterInventory {
        main_backpack: Some(entry(1, 1)?),
        entries: (0..stacks)
            .map(|stack| entry(100 + stack, 42))
            .collect::<std::result::Result<_, _>>()?,
        equipment: vec![],
    })
}

/// The server takes twenty stacks a time; the player pressed for all of them.
#[test]
fn sell_all_asks_again_until_every_stack_of_a_type_is_sold() -> Result {
    let (host, mut commands, outbox) = fixture()?;
    let mut window = host
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .npc_shop_panel()
        .live
        .window;
    window.offers = vec![npc_service::NpcOffer {
        item_definition_ref: 42,
        count: 1,
        side: NpcTradeSide::Sell,
        unit_price: 7,
    }];
    let carried = |sequence, base, stacks| -> std::result::Result<_, Box<dyn std::error::Error>> {
        Ok(SessionEvent::Inventory(AppliedDelta {
            server_sequence: sequence,
            base_revision: base,
            new_revision: base + 1,
            value: one_type(stacks)?,
        }))
    };
    outbox.push(vec![
        SessionEvent::NpcTradeWindow(AppliedDelta {
            server_sequence: 8,
            base_revision: 7,
            new_revision: 8,
            value: window,
        }),
        carried(9, 0, 21)?,
    ]);
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        source::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .init_resource::<InputFocus>()
    .insert_non_send(host)
    .add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    app.update();
    let button = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find_map(|(e, a)| matches!(a.kind, Kind::SellAll).then_some(e))
        .ok_or("sell all")?;
    app.world_mut().trigger(Activate { entity: button });
    for (sold, sequence, base, left) in [(20, 10, 1, 1), (1, 11, 2, 0)] {
        assert!(matches!(
            next(&mut commands),
            Some(PlayCommand::NpcShop(request)) if request.0.offer_index == 0
        ));
        outbox.bevy_npc_units_sold(sold);
        app.update();
        assert!(
            next(&mut commands).is_none(),
            "the new count is still awaited"
        );
        outbox.push(vec![carried(sequence, base, left)?]);
        app.update();
        app.update();
    }
    assert!(next(&mut commands).is_none());
    Ok(())
}

/// The server sells out of a bag the player has not opened, whose stacks the client cannot see.
#[test]
fn sell_all_asks_again_for_the_stacks_in_a_closed_bag() -> Result {
    const BAG_LOOK: u16 = 77;
    let (mut host, mut commands, outbox) = fixture()?;
    let play = host.play.as_mut().ok_or("play")?;
    play.view.fixture_container(BAG_LOOK);
    let mut window = play.link.npc_shop_panel().live.window;
    window.offers = vec![npc_service::NpcOffer {
        item_definition_ref: 42,
        count: 1,
        side: NpcTradeSide::Sell,
        unit_price: 7,
    }];
    let carried = |sequence, base, stacks| -> std::result::Result<_, Box<dyn std::error::Error>> {
        let mut value = one_type(stacks)?;
        value.entries.push(oteryn_session::ItemEntry {
            appearance_id: BAG_LOOK,
            handle: 50_u64.try_into()?,
            item_definition_ref: 2_u32.try_into()?,
            count: 1.try_into()?,
            sub_type: 0,
        });
        Ok(SessionEvent::Inventory(AppliedDelta {
            server_sequence: sequence,
            base_revision: base,
            new_revision: base + 1,
            value,
        }))
    };
    outbox.push(vec![
        SessionEvent::NpcTradeWindow(AppliedDelta {
            server_sequence: 8,
            base_revision: 7,
            new_revision: 8,
            value: window,
        }),
        carried(9, 0, 20)?,
    ]);
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        source::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .init_resource::<InputFocus>()
    .insert_non_send(host)
    .add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    app.update();
    let button = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find_map(|(e, a)| matches!(a.kind, Kind::SellAll).then_some(e))
        .ok_or("sell all")?;
    app.world_mut().trigger(Activate { entity: button });
    assert!(matches!(next(&mut commands), Some(PlayCommand::NpcShop(_))));
    outbox.bevy_npc_units_sold(20);
    outbox.push(vec![carried(10, 1, 0)?]);
    app.update();
    app.update();
    // No stack is in sight any more, but the closed bag may hold some.
    assert!(matches!(
        next(&mut commands),
        Some(PlayCommand::NpcShop(request)) if request.0.offer_index == 0
    ));
    // It held none: the player still reads what was sold, and that it was all.
    outbox.bevy_npc_sale_rejected();
    app.update();
    app.update();
    assert!(next(&mut commands).is_none());
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == "Sold 20 units for 140 gold No more was sold.")
    );
    Ok(())
}

#[test]
fn closed_bags_are_included_in_bulk_sales() -> Result {
    let (host, _commands, _outbox) = fixture()?;
    let mut panel = host.play.as_ref().ok_or("play")?.link.npc_shop_panel();
    let offer = panel
        .live
        .window
        .offers
        .first_mut()
        .ok_or("missing offer")?;
    offer.side = NpcTradeSide::Sell;
    offer.count = 1;
    panel.live.options.only_owned = true;
    assert_eq!(sales::eligible(&panel).count(), 0);
    panel.live.window.details = vec![npc_service::NpcQuoteDetails {
        name: "sword".into(),
        packed: None,
        maximum_quantity: 20,
        nested_sell_units: 3,
    }];
    let quote = sales::eligible(&panel)
        .next()
        .ok_or("missing nested stock")?;
    assert_eq!(panel.live.quote_sale_owned(quote), 3);
    assert_eq!(
        panel.live.filtered_quotes(Some(NpcTradeSide::Sell), ""),
        [quote]
    );
    panel.sale_exclusions.insert(42);
    assert_eq!(sales::eligible(&panel).count(), 0);
    Ok(())
}
