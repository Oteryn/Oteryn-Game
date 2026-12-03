use super::*;

#[test]
fn taskboard_secondary_click_opens_a_confirmed_delivery_market_book()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;
    use bevy::picking::{
        backend::HitData,
        events::{Pointer, PointerClick},
        pointer::{Location, PointerButton, PointerId},
    };
    use oteryn_client_runtime::market::market_details as market;
    use oteryn_session::{CommandStatus, GatedCommandResult};

    let mut value = panel();
    value.open_weekly = true;
    value.daily_bounty_selected = true;
    value.weekly.as_mut().ok_or("weekly")?.weekly.deliveries = [7, 42]
        .map(|item| DeliveryTask {
            item,
            required: 2,
            current: 0,
            delivered: false,
        })
        .into();
    let (mut app, mut commands, outbox) = extra_fixture(value.clone())?;
    outbox.bevy_market_initialize(true);
    let click = |app: &mut App, label: &str, button| -> Result<(), Box<dyn std::error::Error>> {
        let entity = app
            .world_mut()
            .query::<(Entity, &Text)>()
            .iter(app.world())
            .find_map(|(entity, text)| text.0.starts_with(label).then_some(entity))
            .ok_or("Task Board row")?;
        app.world_mut().trigger(PointerClick {
            entity,
            pointer: Pointer::new(
                PointerId::Mouse,
                Location {
                    target: bevy::camera::NormalizedRenderTarget::None {
                        width: 100,
                        height: 100,
                    },
                    position: Vec2::ZERO,
                },
            ),
            button,
            hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
            duration: std::time::Duration::ZERO,
            count: 1,
        });
        Ok(())
    };
    let market_panel = |app: &App| -> Result<_, Box<dyn std::error::Error>> {
        Ok(app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .market_panel())
    };

    click(&mut app, "Item 42:", PointerButton::Primary)?;
    click(&mut app, "Kill XP:", PointerButton::Secondary)?;
    assert!(commands.try_recv().is_err());

    let book = market::Reply::Book {
        definition: 42,
        page: 0,
        rows: vec![oteryn_client_runtime::market::market::MarketRow {
            offer: [1, 1, 1, 1, 1, 1, 0x70, 1, 0x80, 1, 1, 1, 1, 1, 1, 1],
            definition: 42,
            side: 2,
            amount: 3,
            price: 99,
            state: 1,
            anonymous: false,
        }],
        statistics: market::Statistics {
            definition: 42,
            as_of_us: 2_592_000_000_000,
            ..default()
        },
        has_next: false,
    };
    outbox.bevy_stash_initialize(true);
    enum Navigation {
        Stay,
        Stash,
        VisitStash,
        ReopenBoard,
        LeaveWeekly,
    }
    for (definition, reply, navigation, expected_open, feedback) in [
        (
            7,
            market::Reply::Refused { code: 11 },
            Navigation::Stay,
            false,
            Some("Market refused: no depot locker"),
        ),
        (
            7,
            market::Reply::Refused { code: 14 },
            Navigation::Stay,
            false,
            Some("Market refused: item is not marketable"),
        ),
        (42, book.clone(), Navigation::Stash, false, None),
        (42, book.clone(), Navigation::VisitStash, false, None),
        (42, book.clone(), Navigation::ReopenBoard, false, None),
        (42, book.clone(), Navigation::LeaveWeekly, false, None),
        (42, book, Navigation::Stay, true, None),
    ] {
        click(
            &mut app,
            &format!("Item {definition}:"),
            PointerButton::Secondary,
        )?;
        let PlayCommand::Feature(command) = commands.try_recv()? else {
            return Err("expected a Market projection request".into());
        };
        assert_eq!(
            command.capability,
            oteryn_session::market::CAPABILITY_MARKET_V1
        );
        assert_eq!(command.kind, market::COMMAND_TYPE_MARKET_DETAILS);
        assert_eq!(
            market::decode_query(&command.payload).map_err(|error| format!("{error:?}"))?,
            market::Query::Book {
                definition,
                page: 0
            },
        );
        let before = market_panel(&app)?;
        assert!(!before.open);
        let link = &app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link;
        match navigation {
            Navigation::Stay => {}
            Navigation::Stash | Navigation::VisitStash => {
                let already_pending = link.stash_panel().pending;
                link.open_stash();
                if !already_pending {
                    assert!(matches!(commands.try_recv()?, PlayCommand::Stash(_)));
                }
                if matches!(navigation, Navigation::VisitStash) {
                    link.stash_close();
                }
            }
            Navigation::ReopenBoard => {
                link.task_board_set_open(false);
                app.update();
                let link = &app
                    .world()
                    .non_send::<HostOwner>()
                    .play
                    .as_ref()
                    .ok_or("play")?
                    .link;
                link.open_task_board_tab(true);
                assert!(matches!(commands.try_recv()?, PlayCommand::Feature(_)));
                outbox.bevy_task_board_fixture(value.clone());
                app.update();
            }
            Navigation::LeaveWeekly => {
                extra_click(&mut app, |kind| matches!(kind, Kind::Tab(Tab::Bounty)))?;
                extra_click(&mut app, |kind| matches!(kind, Kind::Tab(Tab::Weekly)))?;
            }
        }
        if matches!(
            navigation,
            Navigation::VisitStash | Navigation::ReopenBoard | Navigation::LeaveWeekly
        ) {
            click(&mut app, "Item 42:", PointerButton::Secondary)?;
            assert!(
                commands.try_recv().is_err(),
                "the abandoned request is still in flight"
            );
        }
        outbox.bevy_market_reply(
            &command,
            &GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload: market::encode_reply(&reply).map_err(|error| format!("{error:?}"))?,
            },
        );
        let after = market_panel(&app)?;
        assert_eq!(after.open, expected_open);
        if !matches!(navigation, Navigation::Stay) {
            assert_eq!(after.definition, before.definition);
            assert_eq!(after.rows, before.rows);
            assert!(after.details.pending.is_none());
        }
        if matches!(navigation, Navigation::Stash) {
            let link = &app
                .world()
                .non_send::<HostOwner>()
                .play
                .as_ref()
                .ok_or("play")?
                .link;
            assert!(link.stash_panel().open);
            link.stash_close();
        }
        app.update();
        let texts = app
            .world_mut()
            .query::<&Text>()
            .iter(app.world())
            .map(|text| text.0.as_str())
            .collect::<Vec<_>>();
        for message in [
            "Market refused: no depot locker",
            "Market refused: item is not marketable",
        ] {
            assert_eq!(texts.contains(&message), feedback == Some(message));
        }
    }
    let market = market_panel(&app)?;
    assert_eq!(market.definition, 42);
    assert_eq!(market.rows.len(), 1);
    assert_eq!(market.rows[0].definition, 42);
    assert_eq!(market.view, oteryn_client_ui::market::MarketView::Browse);
    assert!(
        market.details.items.is_empty(),
        "opening works with a cold Market catalogue"
    );

    value.daily_bounty_selected = false;
    outbox.bevy_task_board_fixture(value);
    app.update();
    click(&mut app, "Item 42:", PointerButton::Secondary)?;
    assert!(
        commands.try_recv().is_err(),
        "legacy donor IDs cannot open Market books"
    );
    Ok(())
}
