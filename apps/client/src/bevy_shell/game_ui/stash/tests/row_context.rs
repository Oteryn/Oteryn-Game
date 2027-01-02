use super::*;

pub(super) fn check_actions() -> TestResult {
    use bevy::picking::{
        events::{Pointer, PointerClick},
        pointer::{Location, PointerButton, PointerId},
    };
    use stash::StashRowAction::{LootAdd, LootRemove, Market};
    for (caption, action, cached_market) in [
        ("Show in Market", Market, false),
        ("Show in Market", Market, true),
        ("Add to Loot List", LootAdd, false),
        ("Remove from Loot List", LootRemove, false),
    ] {
        let (mut app, mut commands, outbox) = fixture_with_market(action == Market)?;
        outbox.bevy_stash_actions_selected();
        outbox.bevy_market_initialize(true);
        outbox.bevy_quick_loot_selected(true);
        app.update();
        while commands.try_recv().is_ok() {}
        if cached_market {
            use oteryn_session::market_details::{self as wire, Filter, Query, Reply, Ware};
            let owner = app.world().non_send::<HostOwner>();
            let play = owner.play.as_ref().ok_or("play")?;
            play.link.market_set_open(true);
            let book = |definition| Reply::Book {
                definition,
                page: 0,
                rows: Vec::new(),
                has_next: false,
                statistics: wire::Statistics {
                    definition,
                    as_of_us: 2_592_000_000_000,
                    ..Default::default()
                },
            };
            for (query, reply) in [
                (
                    Query::Catalogue {
                        filter: Filter::default(),
                        page: 0,
                    },
                    Reply::Catalogue {
                        items: [(41, "Berry"), (42, "Apple")]
                            .into_iter()
                            .map(|(definition, name)| Ware {
                                definition,
                                name: name.into(),
                                categories: Vec::new(),
                                vocations: None,
                                level: None,
                                forge_class: None,
                                depot_units: 1,
                                appearance: None,
                            })
                            .collect(),
                        categories: Vec::new(),
                        page: 0,
                        has_next: false,
                    },
                ),
                (
                    Query::Book {
                        definition: 41,
                        page: 0,
                    },
                    book(41),
                ),
            ] {
                assert!(play.link.market_query(query));
                let PlayCommand::Feature(command) = commands
                    .try_recv()
                    .map_err(|error| format!("seed Market details query: {error}"))?
                else {
                    return Err("expected a Market details query".into());
                };
                outbox.bevy_market_reply(
                    &command,
                    &oteryn_session::GatedCommandResult {
                        command_id: 1,
                        status: CommandStatus::Accepted,
                        server_sequence: 1,
                        payload: wire::encode_reply(&reply)
                            .map_err(|error| format!("{error:?}"))?,
                    },
                );
            }
            assert_eq!(play.link.market_panel().definition, 41);
            play.link.market_set_open(false);
            if !play.link.stash_panel().open {
                play.link.open_stash();
            }
            assert!(
                outbox
                    .stash_fixture_request(
                        commands
                            .try_recv()
                            .map_err(|error| format!("reopen Stash: {error}"))?
                    )
                    .is_some()
            );
            outbox.bevy_stash_result(&reply());
            app.update();
        }
        let entity = app
            .world_mut()
            .query::<(Entity, &Row)>()
            .iter(app.world())
            .find_map(|(entity, row)| (row.0 == [7; 16]).then_some(entity))
            .ok_or("apple row missing")?;
        app.world_mut().trigger(PointerClick {
            entity,
            pointer: Pointer::new(
                PointerId::Mouse,
                Location {
                    target: bevy::camera::NormalizedRenderTarget::None {
                        width: 620,
                        height: 400,
                    },
                    position: Vec2::ZERO,
                },
            ),
            button: PointerButton::Secondary,
            hit: bevy::picking::backend::HitData::new(Entity::PLACEHOLDER, 0., None, None),
            duration: std::time::Duration::ZERO,
            count: 1,
        });
        app.update();
        click_label(&mut app, caption)?;
        let PlayCommand::Feature(command) = commands
            .try_recv()
            .map_err(|error| format!("{caption} row action: {error}"))?
        else {
            return Err("expected a stash row command".into());
        };
        assert_eq!(command.capability, stash::CAPABILITY_STASH_ACTIONS_V1);
        assert_eq!(command.kind, stash::COMMAND_TYPE_STASH_ROW_ACTION);
        assert_eq!(
            stash::decode_stash_row_intent(&command.payload)
                .map_err(|error| format!("{error:?}"))?,
            stash::StashRowIntent {
                row: [7; 16],
                action
            },
        );
        let definition = std::num::NonZeroU32::new(42).ok_or("definition")?;
        outbox.bevy_stash_row_reply(
            &command,
            &oteryn_session::GatedCommandResult {
                command_id: 40,
                status: CommandStatus::Accepted,
                server_sequence: 1,
                payload: stash::encode_stash_row_result(definition),
            },
        );
        app.update();
        if action == Market {
            let PlayCommand::Feature(book) = commands
                .try_recv()
                .map_err(|error| format!("item Market query: {error}"))?
            else {
                return Err("expected an item-specific Market query".into());
            };
            use oteryn_session::market_details::{self, Query};
            assert_eq!(book.kind, market_details::COMMAND_TYPE_MARKET_DETAILS);
            assert_eq!(
                market_details::decode_query(&book.payload)
                    .map_err(|error| format!("{error:?}"))?,
                Query::Book {
                    definition: definition.get(),
                    page: 0
                },
            );
            let mut offer = [1; 16];
            offer[6] = 0x70;
            offer[8] = 0x80;
            if cached_market {
                app.update();
            }
            outbox.bevy_market_reply(
                &book,
                &oteryn_session::GatedCommandResult {
                    command_id: 41,
                    status: CommandStatus::Accepted,
                    server_sequence: 2,
                    payload: market_details::encode_reply(&market_details::Reply::Book {
                        definition: definition.get(),
                        page: 0,
                        rows: vec![oteryn_session::market::MarketRow {
                            offer,
                            definition: definition.get(),
                            side: 2,
                            amount: 5,
                            price: 100,
                            state: 1,
                            expires_at_us: None,
                            occurred_at_us: None,
                            holder_name: None,
                            anonymous: true,
                        }],
                        has_next: false,
                        statistics: market_details::Statistics {
                            definition: definition.get(),
                            as_of_us: 2_592_000_000_000,
                            ..default()
                        },
                    })
                    .map_err(|error| format!("{error:?}"))?,
                },
            );
            let owner = app.world().non_send::<HostOwner>();
            let play = owner.play.as_ref().ok_or("play")?;
            let market = play.link.market_panel();
            assert!(market.open);
            assert_eq!(market.details.items.is_empty(), !cached_market);
            if !cached_market {
                assert_eq!(
                    oteryn_client_ui::market::details::shortcut_book(&market),
                    Some(definition.get())
                );
            }
            assert_eq!(market.rows[0].offer, offer);
            app.update();
            // Draws the first row of the list, as `parts` does once the window has its layout.
            let list = app
                .world_mut()
                .query::<(Entity, &Name)>()
                .iter(app.world())
                .find_map(|(entity, name)| {
                    (name.as_str() == "market.offers.sell").then_some(entity)
                })
                .ok_or("sell offers")?;
            let cell = app.world_mut().spawn(Node::default()).id();
            app.world_mut()
                .trigger(crate::bevy_shell::game_ui::parts::FillCell {
                    list,
                    index: 0,
                    cell,
                });
            app.world_mut().flush();
            let labels: Vec<_> = app
                .world_mut()
                .query::<&Text>()
                .iter(app.world())
                .map(|text| text.0.as_str())
                .collect();
            assert!(
                labels.contains(&"Sell Offers:"),
                "cached Market: {cached_market}"
            );
            assert!(labels.contains(&"500"), "cached Market: {cached_market}");
            let PlayCommand::Feature(catalogue) = commands
                .try_recv()
                .map_err(|error| format!("Market catalogue query: {error}"))?
            else {
                return Err("expected Market catalogue query".into());
            };
            assert_eq!(catalogue.kind, market_details::COMMAND_TYPE_MARKET_DETAILS);
            assert!(matches!(
                market_details::decode_query(&catalogue.payload),
                Ok(Query::Catalogue { .. })
            ));
        }
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}
