use crate::play::{Stepper, play_channel, run_session};
use oteryn_client_runtime::market::market_details as wire;
use oteryn_client_ui::market::details::{Filter, Query, Reply, Statistics, Ware};
type Error = Box<dyn std::error::Error + Send + Sync>;
#[derive(Default)]
pub(super) struct Peer {
    accept_reply_action: Option<u8>,
    remainder: Option<oteryn_client_runtime::market::market::MarketRow>,
    refreshed: bool,
}
impl Stepper for Peer {
    fn market_selected(&self) -> bool {
        true
    }
    fn feature_selected(&self, id: u32) -> bool {
        id == 63
    }
    async fn feature(
        &mut self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
    ) -> Result<oteryn_session::GatedCommandResult, oteryn_session::SessionError> {
        assert_eq!(
            (command.capability, command.kind),
            (63, wire::COMMAND_TYPE_MARKET_DETAILS)
        );
        let query = wire::decode_query(&command.payload)
            .map_err(|_| oteryn_session::SessionError::SessionUnusable)?;
        if let Some(row) = &self.remainder {
            assert_eq!(
                query,
                Query::Book {
                    definition: row.definition,
                    page: 0
                }
            );
            self.refreshed = true;
            return Ok(oteryn_session::GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: oteryn_session::CommandStatus::Accepted,
                payload: wire::encode_reply(&Reply::Book {
                    definition: row.definition,
                    page: 0,
                    rows: (row.amount > 0).then(|| row.clone()).into_iter().collect(),
                    statistics: Statistics {
                        definition: row.definition,
                        as_of_us: 2592000000000,
                        ..Default::default()
                    },
                    has_next: false,
                })
                .map_err(|_| oteryn_session::SessionError::SessionUnusable)?,
            });
        }
        let reply = match query {
            Query::Catalogue { page, .. } => Reply::Catalogue {
                items: vec![Ware {
                    definition: 42,
                    name: "Test blade".into(),
                    categories: vec!["Swords".into()],
                    vocations: Some(vec![2]),
                    level: Some(30),
                    forge_class: Some(2),
                    depot_units: 4,
                    appearance: None,
                }],
                categories: vec!["Swords".into()],
                page,
                has_next: false,
            },
            Query::Book { definition, page } => {
                let mut offer = [7; 16];
                offer[6] = 0x70;
                offer[8] = 0x80;
                Reply::Book {
                    definition,
                    page,
                    rows: vec![1, 2]
                        .into_iter()
                        .map(|side| {
                            let mut offer = offer;
                            offer[0] = side;
                            oteryn_client_runtime::market::market::MarketRow {
                                offer,
                                definition,
                                side,
                                amount: 2,
                                price: 90 + u64::from(side) * 10,
                                state: 1,
                                expires_at_us: None,
                                occurred_at_us: None,
                                holder_name: None,
                                anonymous: true,
                            }
                        })
                        .collect(),
                    statistics: Statistics {
                        buy: wire::PriceSummary {
                            trades: 1,
                            units: 2,
                            minimum: Some(100),
                            maximum: Some(100),
                            average: Some(100),
                        },
                        sell: wire::PriceSummary {
                            trades: 1,
                            units: 2,
                            minimum: Some(200),
                            maximum: Some(200),
                            average: Some(200),
                        },
                        definition,
                        as_of_us: 2592000000001,
                        since_us: 1,
                        trades: 2,
                        units: 4,
                        minimum: Some(100),
                        maximum: Some(200),
                        average: Some(150),
                    },
                    has_next: false,
                }
            }
            Query::Statistics { definition } => Reply::Statistics(Statistics {
                buy: wire::PriceSummary {
                    trades: 1,
                    units: 2,
                    minimum: Some(100),
                    maximum: Some(100),
                    average: Some(100),
                },
                sell: wire::PriceSummary {
                    trades: 1,
                    units: 2,
                    minimum: Some(200),
                    maximum: Some(200),
                    average: Some(200),
                },
                definition,
                as_of_us: 2592000000001,
                since_us: 1,
                trades: 2,
                units: 4,
                minimum: Some(100),
                maximum: Some(200),
                average: Some(150),
            }),
        };
        Ok(oteryn_session::GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_session::CommandStatus::Accepted,
            payload: wire::encode_reply(&reply)
                .map_err(|_| oteryn_session::SessionError::SessionUnusable)?,
        })
    }
    async fn market(
        &mut self,
        command: &oteryn_client_runtime::market::MarketCommand,
    ) -> Result<oteryn_client_runtime::market::MarketResponse, oteryn_session::SessionError> {
        let (code, rows) = match (&self.remainder, command.0.action) {
            (Some(_), 8) => (6, Vec::new()),
            (Some(row), 2) => {
                assert_eq!((command.0.definition, command.0.page), (row.definition, 0));
                self.refreshed = true;
                (1, vec![row.clone()])
            }
            _ => (1, Vec::new()),
        };
        Ok(oteryn_client_runtime::market::MarketResponse {
            status: oteryn_session::CommandStatus::Accepted,
            reply: Some(oteryn_client_runtime::market::market::MarketReply {
                action: if code == 6 {
                    self.accept_reply_action.unwrap_or(command.0.action)
                } else {
                    command.0.action
                },
                code,
                offer: [0; 16],
                rows,
            }),
        })
    }
    async fn serve(
        &mut self,
        duration: std::time::Duration,
    ) -> Result<(), oteryn_session::SessionError> {
        tokio::time::sleep(duration).await;
        Ok(())
    }
    fn drain(&mut self) -> Vec<oteryn_session::SessionEvent> {
        Vec::new()
    }
    async fn step(
        &mut self,
        _: oteryn_session::StepDirection,
    ) -> Result<oteryn_session::StepOutcome, oteryn_session::SessionError> {
        Err(oteryn_session::SessionError::SessionUnusable)
    }
    async fn combat(
        &mut self,
        _: crate::combat_input::CombatCommand,
    ) -> Result<crate::combat_input::CombatReport, oteryn_session::SessionError> {
        Err(oteryn_session::SessionError::SessionUnusable)
    }
    async fn logout(
        &mut self,
    ) -> Result<Option<oteryn_session::LogoutResult>, oteryn_session::SessionError> {
        Ok(None)
    }
}
#[test]
fn t124_catalogue_and_completed_prices_reach_the_real_session_caller() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Error> {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                let (link, incoming, outbox) = play_channel();
                let observer = outbox.clone();
                let task = tokio::spawn(run_session(Peer::default(), incoming, outbox));
                tokio::time::timeout(std::time::Duration::from_secs(3), async {
                    while !link.market_panel().selected {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                assert!(link.market_query(Query::Catalogue {
                    filter: Filter {
                        search: "Test".into(),
                        ..Default::default()
                    },
                    page: 0
                }));
                tokio::time::timeout(std::time::Duration::from_secs(3), async {
                    while link.market_panel().details.pending.is_some() {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                assert_eq!(link.market_panel().details.items[0].name, "Test blade");
                assert!(link.market_details("42", "1", "9", true, false));
                assert!(link.market_query(Query::Book {
                    definition: 42,
                    page: 0
                }));
                tokio::time::timeout(std::time::Duration::from_secs(3), async {
                    while link.market_panel().details.pending.is_some() {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                assert!(
                    oteryn_client_ui::market::panel_text(&link.market_panel())
                        .contains("average 150")
                );
                let text = oteryn_client_ui::market::panel_text(&link.market_panel());
                assert!(
                    text.contains(
                        "Buy offers: 1 trades · 2 units · min 100 · max 100 · average 100"
                    )
                );
                assert!(
                    text.contains(
                        "Sell offers: 1 trades · 2 units · min 200 · max 200 · average 200"
                    )
                );
                assert_eq!(link.market_panel().rows.len(), 2);
                observer.logged_out();
                assert!(link.market_panel().details.statistics.is_none());
                drop(link);
                task.await?;
                Ok::<(), Error>(())
            })?
        })?
        .join()
        .map_err(|_| "market caller thread")??;
    Ok(())
}

#[test]
fn successful_trade_refreshes_the_book_projection() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                let (link, mut incoming, outbox) = play_channel();
                outbox.market_initialize(true);
                link.market_set_open(true);
                let mut peer = Peer::default();
                assert!(link.market_query(Query::Catalogue {
                    filter: Filter::default(),
                    page: 0,
                }));
                let crate::combat_input::PlayCommand::Feature(stock) = incoming.try_recv()? else {
                    return Err("stock query".into());
                };
                outbox.market_details_result(&stock, &peer.feature(&stock).await?);
                assert!(link.market_query(Query::Book {
                    definition: 42,
                    page: 3
                }));
                let crate::combat_input::PlayCommand::Feature(query) = incoming.try_recv()? else {
                    return Err("book query".into());
                };
                outbox.market_details_result(&query, &peer.feature(&query).await?);
                assert!(link.market_details("42", "1", "100", true, false));
                link.market_select_offer(0);
                link.market_request(oteryn_client_ui::market::Intent::AcceptOffer);
                let crate::combat_input::PlayCommand::Market(command) = incoming.try_recv()? else {
                    return Err("trade".into());
                };
                outbox.market_execute(&mut peer, &command).await?;
                let panel = link.market_panel();
                assert_eq!(panel.rows.len(), 2);
                assert_eq!(panel.page, 3);
                assert_eq!(panel.details.statistics.as_ref().map(|s| s.trades), Some(2));
                assert!(!panel.details.book_has_next);
                Ok::<(), Error>(())
            })?
        })?
        .join()
        .map_err(|_| "Book refresh test panicked")?
}

#[test]
fn market_browse_shows_specific_refusal() -> Result<(), Error> {
    let (link, mut commands, outbox) = play_channel();
    outbox.market_initialize(true);
    assert!(link.market_query(Query::Book {
        definition: 42,
        page: 0,
    }));
    let crate::combat_input::PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("expected market browse command".into());
    };
    outbox.market_details_result(
        &command,
        &oteryn_session::GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_session::CommandStatus::Accepted,
            payload: wire::encode_reply(&Reply::Refused { code: 11 })
                .map_err(|error| format!("{error:?}"))?,
        },
    );
    let panel = link.market_panel();
    assert!(panel.details.pending.is_none());
    assert_eq!(
        panel.details.feedback,
        Some("Market refused: no depot locker")
    );
    Ok(())
}

#[cfg(bevy_shell)]
impl crate::play::Outbox {
    pub fn bevy_execute_market_trade(
        &self,
        command: &oteryn_client_runtime::market::MarketCommand,
    ) -> Result<(), Error> {
        let runtime = oteryn_client_runtime::ClientRuntime::new()?;
        runtime.block_on(self.market_execute(&mut Peer::default(), command))??;
        Ok(())
    }
}

#[cfg(bevy_shell)]
impl crate::play::Outbox {
    pub fn bevy_execute_refused_market_trade(
        &self,
        command: &oteryn_client_runtime::market::MarketCommand,
        remainder: oteryn_client_runtime::market::market::MarketRow,
    ) -> Result<bool, Error> {
        let mut peer = Peer {
            remainder: Some(remainder),
            ..Default::default()
        };
        let runtime = oteryn_client_runtime::ClientRuntime::new()?;
        runtime.block_on(self.market_execute(&mut peer, command))??;
        Ok(peer.refreshed)
    }
}

#[test]
fn market_inspection_browse_waits_for_the_book_slot() -> Result<(), Error> {
    use crate::{combat_input::PlayCommand, play::mailbox::lock};
    use oteryn_client_ui::inspection::InspectedItem;

    let (link, mut commands, outbox) = play_channel();
    outbox.market_initialize(true);
    link.market_set_open(true);
    {
        let mut mailbox = lock(&link.mailbox);
        let inspection = &mut mailbox.discovery.inspection;
        inspection.selected = true;
        inspection.catalogue_definition = "43".into();
        inspection.catalogue.insert(
            43,
            InspectedItem {
                slot: 0,
                definition_ref: 43,
                count: 1,
                tier: 0,
                name: "Blade".into(),
                attributes: vec![],
            },
        );
    }
    assert!(link.market_query(Query::Book {
        definition: 42,
        page: 0
    }));
    let PlayCommand::Feature(book) = commands.try_recv()? else {
        return Err("book query".into());
    };
    link.item_catalogue_request(9);
    assert!(
        commands.is_empty(),
        "inspection must wait for the current book read"
    );
    let runtime = oteryn_client_runtime::ClientRuntime::new()?;
    outbox.market_details_result(&book, &runtime.block_on(Peer::default().feature(&book))??);
    assert_eq!(link.market_panel().definition, 42);

    link.item_catalogue_request(9);
    let PlayCommand::Market(command) = commands.try_recv()? else {
        return Err("inspection market query".into());
    };
    assert_eq!((command.0.action, command.0.definition), (2, 43));
    assert!(link.market_panel().details.statistics.is_none());
    runtime.block_on(outbox.market_execute(&mut Peer::default(), &command))??;
    assert_eq!(link.market_panel().definition, 43);
    Ok(())
}

#[test]
fn market_legacy_code_six_refreshes_the_live_book() -> Result<(), Error> {
    legacy_code_six_refreshes_book(8)
}

#[test]
fn market_action_zero_code_six_refreshes_the_live_book() -> Result<(), Error> {
    legacy_code_six_refreshes_book(0)
}

fn legacy_code_six_refreshes_book(accept_reply_action: u8) -> Result<(), Error> {
    use crate::combat_input::PlayCommand;
    use oteryn_client_runtime::market::{
        MarketResponse,
        market::{MarketReply, MarketRow},
    };
    use oteryn_client_ui::market::Intent;
    use oteryn_session::CommandStatus;

    let (link, mut commands, outbox) = play_channel();
    outbox.market_initialize(true);
    assert!(link.market_details("42", "5", "100", false, false));
    link.open_market();
    let PlayCommand::Market(browse) = commands.try_recv()? else {
        return Err("legacy Browse".into());
    };
    assert_eq!((browse.0.action, browse.0.definition), (2, 42));
    let mut offer = [7; 16];
    offer[6] = 0x70;
    offer[8] = 0x80;
    let row = MarketRow {
        offer,
        definition: 42,
        side: 2,
        amount: 5,
        price: 100,
        state: 1,
        expires_at_us: None,
        occurred_at_us: None,
        holder_name: None,
        anonymous: false,
    };
    outbox.market_result(&MarketResponse {
        status: CommandStatus::Accepted,
        reply: Some(MarketReply {
            action: 2,
            code: 1,
            offer: [0; 16],
            rows: vec![row.clone()],
        }),
    });
    link.market_select_offer(0);
    link.market_request(Intent::AcceptOffer);
    let PlayCommand::Market(accept) = commands.try_recv()? else {
        return Err("legacy Accept".into());
    };
    assert_eq!((accept.0.action, accept.0.amount), (8, 5));
    assert!(
        !link.market_details("43", "1", "100", false, false),
        "legacy editing must keep the pending Accept's book"
    );
    let remainder = MarketRow { amount: 1, ..row };
    let mut peer = Peer {
        accept_reply_action: Some(accept_reply_action),
        remainder: Some(remainder.clone()),
        ..Default::default()
    };
    let runtime = oteryn_client_runtime::ClientRuntime::new()?;
    runtime.block_on(outbox.market_execute(&mut peer, &accept))??;
    assert!(
        peer.refreshed,
        "code 6 must refresh a book loaded through legacy Browse"
    );
    let panel = link.market_panel();
    assert_eq!(panel.rows, vec![remainder]);
    assert!(panel.selected_offer.is_none());
    assert_eq!(panel.amount, 1);
    Ok(())
}

/// The key shows the book again from its first page, not only the page read last.
#[test]
fn a_reopened_book_is_read_from_its_first_page() -> Result<(), Error> {
    use crate::combat_input::PlayCommand;
    let (link, mut commands, outbox) = play_channel();
    outbox.market_initialize(true);
    {
        let mut mailbox = crate::play::mailbox::lock(&outbox.0);
        mailbox.market.definition = 42;
        mailbox.market.page = 1;
        mailbox.market.details.statistics = Some(Statistics {
            definition: 42,
            ..Default::default()
        });
    }
    link.open_market();
    let PlayCommand::Feature(read) = commands.try_recv()? else {
        return Err("book read".into());
    };
    assert_eq!(
        wire::decode_query(&read.payload).map_err(|error| format!("{error:?}"))?,
        Query::Book {
            definition: 42,
            page: 0
        }
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}

/// One refused description is not the end of it: the window opened again asks again.
#[cfg(bevy_shell)]
#[test]
fn a_refused_item_description_is_asked_for_in_the_next_window() -> Result<(), Error> {
    use crate::combat_input::PlayCommand;
    use oteryn_client_ui::inspection;
    use oteryn_session::CommandStatus;
    let (link, mut commands, outbox) = play_channel();
    outbox.market_initialize(true);
    crate::play::mailbox::lock(&outbox.0)
        .discovery
        .inspection
        .selected = true;
    let description = inspection::encode_reply(&inspection::Reply {
        status: 1,
        requests: vec![],
        catalogue: None,
        items: vec![inspection::InspectedItem {
            slot: 0,
            definition_ref: 42,
            count: 1,
            tier: 0,
            name: "Test blade".into(),
            attributes: vec![("Attack".into(), "12".into())],
        }],
    })
    .map_err(|error| format!("{error:?}"))?;
    for (status, payload) in [
        (CommandStatus::Rejected, vec![]),
        (CommandStatus::DuplicateReplay, description),
    ] {
        link.market_set_open(true);
        link.market_describe(42);
        let PlayCommand::Feature(read) = commands.try_recv()? else {
            return Err("description read".into());
        };
        outbox.trade_inspection_result(
            &read,
            &oteryn_session::GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status,
                payload,
            },
        );
        // Within one window it is asked for once.
        link.market_describe(42);
        assert!(commands.try_recv().is_err());
        link.market_set_open(false);
    }
    link.market_set_open(true);
    let panel = link.market_panel();
    let item = panel.described.get(&42).ok_or("description")?;
    assert_eq!(item.name, "Test blade");
    Ok(())
}
