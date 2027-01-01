use super::*;
fn find(app: &mut App, name: &str) -> Result<Entity, Box<dyn std::error::Error>> {
    app.world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(entity, value)| (value.as_str() == name).then_some(entity))
        .ok_or_else(|| format!("missing {name}").into())
}
fn offer() -> oteryn_client_runtime::market::market::MarketRow {
    let mut id = [7; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    oteryn_client_runtime::market::market::MarketRow {
        offer: id,
        definition: 42,
        side: 2,
        amount: 5,
        price: 100,
        state: 1,
        expires_at_us: None,
        occurred_at_us: None,
        holder_name: None,
        anonymous: true,
    }
}
fn install_book_ui(app: &mut App) {
    app.world_mut().non_send_mut::<HostOwner>().phase = crate::bevy_shell::owner::Phase::Playing;
    app.init_resource::<InputFocus>()
        .insert_resource(Skins {
            buttons: source::ButtonImages {
                up: Handle::default(),
                down: Handle::default(),
            },
            checked: Handle::default(),
            unchecked: Handle::default(),
            frame: Handle::default(),
            inset: Handle::default(),
            font: Handle::default(),
        })
        .add_systems(Update, project);
    app.world_mut().resource_mut::<State>().seen = None;
    app.update();
}
fn book(app: &mut App, commands: &mut CommandsReceiver, outbox: &Outbox) -> TestResult {
    install_book_ui(app);
    let select = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find_map(|(entity, action)| matches!(action.kind, Kind::Item(0)).then_some(entity))
        .ok_or("named catalogue row")?;
    app.world_mut().trigger(Activate { entity: select });
    publish_book(app, commands, outbox, false)
}
fn publish_book(
    app: &mut App,
    commands: &mut CommandsReceiver,
    outbox: &Outbox,
    shortcut: bool,
) -> TestResult {
    let command = feature(commands)?;
    outbox.bevy_market_reply(
        &command,
        &result(&wire::Reply::Book {
            definition: 42,
            page: 0,
            rows: vec![offer()],
            has_next: false,
            statistics: wire::Statistics {
                definition: 42,
                as_of_us: 2592000000000,
                ..default()
            },
        })?,
    );
    if shortcut {
        assert!(
            app.world()
                .non_send::<HostOwner>()
                .play
                .as_ref()
                .ok_or("play")?
                .link
                .market_finish_open_book(true)
        );
    }
    super::super::purchase::install(app);
    app.update();
    Ok(())
}
#[test]
fn sell_offer_actions_fit_in_a_wrapping_row() -> TestResult {
    let (mut app, mut commands, outbox, _) = app()?;
    use crate::bevy_shell::game_ui::pointer_layout;
    pointer_layout::install(&mut app, UVec2::new(800, 720));
    book(&mut app, &mut commands, &outbox)?;
    let buy = find(&mut app, "market.purchase.row")?;
    let actions = app
        .world()
        .get::<ChildOf>(buy)
        .ok_or("action row")?
        .parent();
    assert_eq!(
        app.world().get::<Node>(actions).ok_or("row")?.flex_wrap,
        FlexWrap::Wrap
    );
    assert_eq!(
        app.world().get::<Children>(actions).ok_or("actions")?.len(),
        2
    );
    app.update();
    app.update();
    let center = pointer_layout::center(&app, buy)?;
    let size = app
        .world()
        .get::<ComputedNode>(buy)
        .ok_or("buy layout")?
        .size();
    assert!(size.min_element() > 0.);
    assert!(center.x >= size.x / 2. && center.x + size.x / 2. <= 800.);
    if let Some(clip) = app.world().get::<bevy::ui::CalculatedClip>(buy) {
        let inset = size / 2. - Vec2::splat(0.5);
        assert!(clip.contains_point(center - inset) && clip.contains_point(center + inset));
    }
    pointer_layout::hit(&mut app, center, buy)?;
    Ok(())
}

#[test]
fn native_named_sell_row_quantity_confirmation_submits_original_offer_once() -> TestResult {
    let (mut app, mut commands, outbox, _) = app()?;
    book(&mut app, &mut commands, &outbox)?;
    assert_purchase(&mut app, &mut commands, "Test blade")
}

#[test]
fn normal_market_loads_catalogue_after_an_abandoned_or_refused_shortcut() -> TestResult {
    fn link(app: &App) -> Result<&crate::play::PlayLink, &'static str> {
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .map(|play| &play.link)
            .ok_or("play")
    }

    let empty_catalogue = wire::Reply::Catalogue {
        items: vec![],
        categories: vec![],
        page: 0,
        has_next: false,
    };
    enum BeforeReply {
        CloseBoard,
        OpenMarket,
        Stay,
    }
    for navigation in [
        BeforeReply::CloseBoard,
        BeforeReply::OpenMarket,
        BeforeReply::Stay,
    ] {
        let abandoned = !matches!(navigation, BeforeReply::Stay);
        let (mut app, mut commands, outbox, _) = app_with_catalogue(&empty_catalogue)?;
        link(&app)?.market_set_open(false);
        install_book_ui(&mut app);
        outbox.bevy_task_board_fixture(oteryn_client_ui::task_board::TaskBoardPanel {
            open: true,
            open_weekly: true,
            ..default()
        });
        assert!(link(&app)?.market_open_book(42));
        let shortcut = feature(&mut commands)?;
        if matches!(navigation, BeforeReply::CloseBoard) {
            link(&app)?.task_board_set_open(false);
        }
        if abandoned {
            open(&mut app.world_mut().non_send_mut::<HostOwner>());
            app.update();
            assert!(link(&app)?.market_panel().open);
            assert!(link(&app)?.market_shortcut_waiting());
            assert!(link(&app)?.market_panel().details.pending.is_none());
            assert_eq!(
                link(&app)?.task_board_panel().open,
                matches!(navigation, BeforeReply::OpenMarket)
            );
            assert!(
                commands.try_recv().is_err(),
                "the abandoned query still owns the slot"
            );
        }
        let reply = if abandoned {
            wire::Reply::Book {
                definition: 42,
                page: 0,
                rows: vec![offer()],
                statistics: wire::Statistics {
                    definition: 42,
                    as_of_us: 2_592_000_000_000,
                    ..default()
                },
                has_next: false,
            }
        } else {
            wire::Reply::Refused { code: 11 }
        };
        outbox.bevy_market_reply(&shortcut, &result(&reply)?);
        if !abandoned {
            assert!(
                link(&app)?
                    .task_board_panel()
                    .weekly_market_feedback
                    .is_some()
            );
            link(&app)?.task_board_set_open(false);
            open(&mut app.world_mut().non_send_mut::<HostOwner>());
        }
        assert!(link(&app)?.market_panel().details.feedback.is_none());
        assert!(link(&app)?.market_panel().rows.is_empty());
        app.update();
        let command = feature(&mut commands)?;
        assert_eq!(
            wire::decode_query(&command.payload).map_err(|error| format!("{error:?}"))?,
            MarketQuery::Catalogue {
                filter: Filter::default(),
                page: 0,
            }
        );
        outbox.bevy_market_reply(&command, &result(&empty_catalogue)?);
        app.update();
        app.update();
        assert!(
            commands.try_recv().is_err(),
            "an empty catalogue reply must not loop"
        );
    }
    Ok(())
}

#[test]
fn native_shortcut_book_without_catalogue_item_submits_original_offer_once() -> TestResult {
    let (mut app, mut commands, outbox, _) = app_with_catalogue(&wire::Reply::Catalogue {
        items: vec![],
        categories: vec![],
        page: 0,
        has_next: false,
    })?;
    install_book_ui(&mut app);
    outbox.bevy_task_board_fixture(oteryn_client_ui::task_board::TaskBoardPanel {
        open: true,
        ..default()
    });
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .market_open_book(42)
    );
    publish_book(&mut app, &mut commands, &outbox, true)?;
    assert_purchase(&mut app, &mut commands, "Item 42")
}

fn assert_purchase(app: &mut App, commands: &mut CommandsReceiver, item: &str) -> TestResult {
    let row = find(app, "market.purchase.row")?;
    app.world_mut().trigger(Activate { entity: row });
    app.update();
    let amount = find(app, "market.purchase.quantity")?;
    app.world_mut()
        .entity_mut(amount)
        .insert(EditableText::new("2"));
    let review = find(app, "market.purchase.review")?;
    app.world_mut().trigger(Activate { entity: review });
    app.update();
    let confirmation = find(app, "market.purchase.confirmation")?;
    assert_eq!(
        app.world()
            .get::<Text>(confirmation)
            .ok_or("confirmation text")?
            .0,
        format!("Buy 2 × {item} at 100 gold each (total 200 gold)?")
    );
    assert!(
        commands.try_recv().is_err(),
        "reviewing must not settle a purchase"
    );
    let confirm = find(app, "market.purchase.confirm")?;
    app.world_mut().trigger(Activate { entity: confirm });
    let PlayCommand::Market(command) = commands.try_recv()? else {
        return Err("purchase command missing".into());
    };
    assert_eq!(command.0.action, 8);
    assert_eq!(command.0.offer, offer().offer);
    assert_eq!(command.0.amount, 2);
    assert_eq!(command.0.price, 0);
    assert_eq!(command.0.definition, 0);
    app.world_mut().trigger(Activate { entity: confirm });
    assert!(
        commands.try_recv().is_err(),
        "confirmation must enqueue at most once"
    );
    Ok(())
}

fn ready(amount: &str) -> Result<Fixture, Box<dyn std::error::Error>> {
    let (mut app, mut commands, outbox, _) = app()?;
    book(&mut app, &mut commands, &outbox)?;
    let row = find(&mut app, "market.purchase.row")?;
    app.world_mut().trigger(Activate { entity: row });
    app.update();
    let field = find(&mut app, "market.purchase.quantity")?;
    app.world_mut()
        .entity_mut(field)
        .insert(EditableText::new(amount));
    let review = find(&mut app, "market.purchase.review")?;
    app.world_mut().trigger(Activate { entity: review });
    app.update();
    let confirm = find(&mut app, "market.purchase.confirm")?;
    Ok((app, commands, outbox, confirm))
}
fn panel(app: &App) -> Result<MarketPanel, Box<dyn std::error::Error>> {
    Ok(app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .market_panel())
}
fn replace_book(
    app: &App,
    commands: &mut CommandsReceiver,
    outbox: &Outbox,
    rows: Vec<oteryn_client_runtime::market::market::MarketRow>,
) -> TestResult {
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    assert!(link.market_query(MarketQuery::Book {
        definition: 42,
        page: 0
    }));
    let command = feature(commands)?;
    outbox.bevy_market_reply(
        &command,
        &result(&wire::Reply::Book {
            definition: 42,
            page: 0,
            rows,
            has_next: false,
            statistics: wire::Statistics {
                definition: 42,
                as_of_us: 2592000000000,
                ..default()
            },
        })?,
    );
    Ok(())
}
#[test]
fn a_funds_reply_keeps_the_purchase_confirmation() -> TestResult {
    use oteryn_client_runtime::npc_shop::resources;
    let (mut app, mut commands, outbox, _) = ready("2")?;
    outbox.bevy_market_resources_selected();
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .market_request_funds()
    );
    feature(&mut commands)?;
    app.update();
    outbox.market_funds_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: resources::encode_reply(&resources::ResourceBalances::default()),
    });
    app.update();
    app.update();
    let confirm = find(&mut app, "market.purchase.confirm")?;
    app.world_mut().trigger(Activate { entity: confirm });
    let PlayCommand::Market(command) = commands.try_recv()? else {
        return Err("purchase command missing".into());
    };
    assert_eq!(
        (command.0.action, command.0.offer, command.0.amount),
        (8, offer().offer, 2)
    );
    Ok(())
}
#[test]
fn consent_rejects_removed_replaced_repriced_reduced_or_changed_side_books() -> TestResult {
    for change in [
        "removed",
        "identity",
        "price",
        "remaining",
        "side",
        "selected item",
    ] {
        let (mut app, mut commands, outbox, confirm) = ready("2")?;
        if change == "selected item" {
            assert!(
                app.world()
                    .non_send::<HostOwner>()
                    .play
                    .as_ref()
                    .ok_or("play")?
                    .link
                    .market_details("43", "1", "100", true, false)
            );
        } else {
            let mut row = offer();
            match change {
                "identity" => row.offer[0] = 9,
                "price" => row.price = 101,
                "remaining" => row.amount = 4,
                "side" => row.side = 1,
                _ => {}
            }
            replace_book(
                &app,
                &mut commands,
                &outbox,
                if change == "removed" {
                    vec![]
                } else {
                    vec![row]
                },
            )?;
        }
        let before = panel(&app)?;
        app.world_mut().trigger(Activate { entity: confirm });
        assert!(
            commands.try_recv().is_err(),
            "{change}: old consent must not settle"
        );
        assert_eq!(
            panel(&app)?,
            before,
            "{change}: refusal must not mutate retained data"
        );
    }
    Ok(())
}

#[test]
// DEFECT L12-194: expected the reconciled book to release a lost purchase receipt without blocking personal pages.
fn recovered_partial_fill_agrees_across_book_own_offers_and_history_observed_defect_l12_194()
-> TestResult {
    // audit row L12-194
    use oteryn_client_runtime::market::{MarketResponse, market};
    use oteryn_client_ui::market::{Intent, MarketView};
    let (mut app, mut commands, outbox, confirm) = ready("2")?;
    app.world_mut().trigger(Activate { entity: confirm });
    let PlayCommand::Market(purchase) = commands.try_recv()? else {
        return Err("purchase command".into());
    };
    assert_eq!(purchase.0.action, 8);
    assert_eq!(purchase.0.amount, 2);
    assert_eq!(purchase.0.offer, offer().offer);
    let mut reduced = offer();
    reduced.amount = 3;
    replace_book(&app, &mut commands, &outbox, vec![reduced.clone()])?;
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    let panel = link.market_panel();
    assert_eq!(
        panel
            .rows
            .iter()
            .map(|row| (row.offer, row.amount))
            .collect::<Vec<_>>(),
        [(reduced.offer, 3)]
    );
    assert_eq!(panel.pending.as_ref(), Some(&purchase));
    for intent in [Intent::OwnOffers, Intent::History] {
        link.market_request(intent);
        assert!(commands.try_recv().is_err());
        assert_eq!(link.market_panel().pending.as_ref(), Some(&purchase));
    }

    let (mut reconnected, mut reconnect_commands, reconnect_outbox, _) = super::app()?;
    book(&mut reconnected, &mut reconnect_commands, &reconnect_outbox)?;
    replace_book(
        &reconnected,
        &mut reconnect_commands,
        &reconnect_outbox,
        vec![reduced.clone()],
    )?;
    let reconnect_link = &reconnected
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("reconnected play")?
        .link;
    assert_eq!(
        reconnect_link.market_panel().rows,
        std::slice::from_ref(&reduced)
    );
    assert!(reconnect_link.market_panel().pending.is_none());
    let fill = market::MarketRow {
        amount: 2,
        ..reduced
    };
    for (intent, action, view, rows) in [
        (Intent::OwnOffers, 3, MarketView::Own, vec![]),
        (Intent::History, 4, MarketView::History, vec![fill]),
    ] {
        reconnect_link.market_request(intent);
        let PlayCommand::Market(query) = reconnect_commands.try_recv()? else {
            return Err("personal market query".into());
        };
        assert_eq!(query.0.action, action);
        let reply = market::MarketReply {
            action,
            code: 1,
            offer: [0; 16],
            rows,
        };
        let payload = market::encode_reply(&reply).map_err(|error| format!("{error:?}"))?;
        reconnect_outbox.bevy_market_response(&MarketResponse {
            status: oteryn_session::CommandStatus::Accepted,
            reply: Some(market::decode_reply(&payload).map_err(|error| format!("{error:?}"))?),
        });
        let panel = reconnect_link.market_panel();
        assert_eq!(panel.view, view);
        assert_eq!(panel.rows, reply.rows);
        assert!(panel.pending.is_none());
    }
    assert!(reconnect_commands.try_recv().is_err());
    Ok(())
}
#[test]
fn consent_rejects_pending_queries_stale_generation_disconnect_and_modal_replacement() -> TestResult
{
    for change in [
        "details pending",
        "market pending",
        "generation",
        "closed channel",
        "disconnected",
        "modal",
    ] {
        let (mut app, mut commands, _, confirm) = ready("2")?;
        match change {
            "details pending" => {
                assert!(
                    app.world()
                        .non_send::<HostOwner>()
                        .play
                        .as_ref()
                        .ok_or("play")?
                        .link
                        .market_query(MarketQuery::Statistics { definition: 42 })
                );
                let _ = feature(&mut commands)?;
            }
            "market pending" => {
                app.world()
                    .non_send::<HostOwner>()
                    .play
                    .as_ref()
                    .ok_or("play")?
                    .link
                    .market_request(oteryn_client_ui::market::Intent::OwnOffers);
                assert!(
                    matches!(commands.try_recv()?,PlayCommand::Market(command) if command.0.action==3)
                );
            }
            "generation" => {
                app.world_mut()
                    .resource_mut::<State>()
                    .key
                    .as_mut()
                    .ok_or("market key")?
                    .generation += 1
            }
            "closed channel" => {
                commands.close();
            }
            "disconnected" => app.world_mut().non_send_mut::<HostOwner>().close(),
            "modal" => {
                app.world_mut()
                    .spawn((GameModal, GlobalZIndex(999), Node::default()));
            }
            _ => {}
        }
        let before = app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .map(|play| play.link.market_panel());
        app.world_mut().trigger(Activate { entity: confirm });
        assert!(
            commands.try_recv().is_err(),
            "{change}: stale confirmation must not send"
        );
        assert_eq!(
            app.world()
                .non_send::<HostOwner>()
                .play
                .as_ref()
                .map(|play| play.link.market_panel()),
            before,
            "{change}: no optimistic state"
        );
    }
    Ok(())
}
#[test]
fn quantity_rejects_zero_above_remaining_negative_and_overflow_without_settlement() -> TestResult {
    for amount in [
        "0",
        "6",
        "64001",
        "-1",
        "4294967296",
        "18446744073709551616",
        "not a number",
    ] {
        let (mut app, mut commands, outbox, _) = app()?;
        book(&mut app, &mut commands, &outbox)?;
        let row = find(&mut app, "market.purchase.row")?;
        app.world_mut().trigger(Activate { entity: row });
        app.update();
        let field = find(&mut app, "market.purchase.quantity")?;
        app.world_mut()
            .entity_mut(field)
            .insert(EditableText::new(amount));
        let review = find(&mut app, "market.purchase.review")?;
        app.world_mut().trigger(Activate { entity: review });
        app.update();
        assert!(
            find(&mut app, "market.purchase.confirm").is_err(),
            "{amount}: invalid amount must not reach consent"
        );
        assert!(find(&mut app, "market.purchase.feedback").is_ok());
        assert!(commands.try_recv().is_err());
        assert!(panel(&app)?.pending.is_none());
    }
    Ok(())
}
#[test]
fn quantity_waits_for_pending_paste_and_destructive_edit_and_uses_the_resolved_value() -> TestResult
{
    use std::sync::{Arc, Mutex};
    for mode in ["paste", "edit", "detached"] {
        let (mut app, mut commands, outbox, _) = app()?;
        book(&mut app, &mut commands, &outbox)?;
        let row = find(&mut app, "market.purchase.row")?;
        app.world_mut().trigger(Activate { entity: row });
        app.update();
        let field = find(&mut app, "market.purchase.quantity")?;
        {
            let mut text = app
                .world_mut()
                .get_mut::<EditableText>(field)
                .ok_or("quantity")?;
            if mode == "edit" {
                text.queue_edit(bevy::text::TextEdit::Insert("3".into()));
            } else {
                text.pending_paste = Some(bevy::clipboard::ClipboardRead::Pending(Arc::new(
                    Mutex::new(None),
                )));
            }
        }
        let review = find(&mut app, "market.purchase.review")?;
        app.world_mut().trigger(Activate { entity: review });
        app.update();
        assert!(find(&mut app, "market.purchase.confirm").is_err());
        assert!(commands.try_recv().is_err());
        if mode == "detached" {
            app.world_mut().despawn(field);
            app.update();
            assert!(find(&mut app, "market.purchase.confirm").is_err());
            assert!(commands.try_recv().is_err());
        } else {
            app.world_mut()
                .entity_mut(field)
                .insert(EditableText::new("3"));
            app.update();
            app.update();
            let confirm = find(&mut app, "market.purchase.confirm")?;
            app.world_mut().trigger(Activate { entity: confirm });
            assert!(
                matches!(commands.try_recv()?,PlayCommand::Market(command) if command.0.action==8 && command.0.amount==3)
            );
            assert!(commands.try_recv().is_err());
        }
    }
    Ok(())
}
#[test]
fn accepted_and_refused_settlement_replies_release_pending_and_display_actual_feedback()
-> TestResult {
    use oteryn_client_runtime::market::{MarketResponse, market::MarketReply};
    for (code, feedback) in [
        (1, "The server confirmed the market request"),
        (2, "Market refused: insufficient funds"),
    ] {
        let (mut app, mut commands, outbox, confirm) = ready("2")?;
        let before = panel(&app)?;
        app.world_mut().trigger(Activate { entity: confirm });
        assert!(matches!(commands.try_recv()?,PlayCommand::Market(command) if command.0.action==8));
        assert_eq!(
            panel(&app)?.rows,
            before.rows,
            "submission must not predict an offer fill"
        );
        assert!(panel(&app)?.pending.is_some());
        outbox.bevy_market_response(&MarketResponse {
            status: CommandStatus::Accepted,
            reply: Some(MarketReply {
                action: 8,
                code,
                offer: offer().offer,
                rows: vec![],
            }),
        });
        assert!(panel(&app)?.pending.is_none());
        assert_eq!(
            panel(&app)?.rows,
            before.rows,
            "settlement receipt is not a book delta"
        );
        assert_eq!(panel(&app)?.feedback, Some(feedback));
        app.update();
        assert!(
            app.world_mut()
                .query::<&Text>()
                .iter(app.world())
                .any(|text| text.0 == feedback)
        );
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}

#[test]
fn atomic_market_purchase_rejects_server_modal_published_after_the_ui_snapshot() -> TestResult {
    let (app, mut commands, _, _) = ready("2")?;
    let expected = panel(&app)?;
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    assert!(!link.server_modal_active());
    // The real driver publishes after the UI read, before the helper's owner lock.
    let modal = link.bevy_server_modal_fixture();
    assert!(link.server_modal_active());
    assert!(
        !link.market_buy_bound(&expected, &offer(), 2),
        "the atomic owner must recheck the current server modal"
    );
    assert!(commands.try_recv().is_err());
    assert_eq!(
        link.market_panel(),
        expected,
        "blocked consent must have no retained side effects"
    );
    drop(modal);
    Ok(())
}

#[test]
fn market_rebuild_restores_current_offset() -> TestResult {
    use crate::bevy_shell::game_ui::install::{RememberScroll, install_scroll_memory};
    let (mut app, mut commands, outbox, _) = app()?;
    install_scroll_memory(&mut app);
    super::super::offers::install(&mut app);
    book(&mut app, &mut commands, &outbox)?;
    let mut areas = app
        .world_mut()
        .query::<(&RememberScroll, &mut ScrollPosition)>();
    for (key, mut position) in areas.iter_mut(app.world_mut()) {
        position.y = 13. * (key.1 + 1) as f32;
    }
    let select = find(&mut app, "market.offer.select.0")?;
    app.world_mut().trigger(Activate { entity: select });
    app.update();
    assert!(app.world().get_entity(select).is_err());
    for (key, position) in areas.iter(app.world()) {
        assert_eq!(position.y, 13. * (key.1 + 1) as f32);
    }
    Ok(())
}
