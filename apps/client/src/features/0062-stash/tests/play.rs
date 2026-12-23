use crate::combat_input::{CombatCommand, CombatReport};
use crate::play::{PlayLink, Stepper, play_channel, run_session};
use oteryn_client_runtime::stash::{StashCommand, StashResponse, stash};
use oteryn_client_ui::stash::{Intent, panel_text};
use oteryn_session::{
    CommandStatus, LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome,
};
use std::time::Duration;
type Error = Box<dyn std::error::Error + Send + Sync>;

#[path = "stow.rs"]
mod stow;

#[derive(Default)]
struct Peer {
    logout_gate: oteryn_session::LogoutGate,
    prices: bool,
    amount_limit: bool,
    reverse_pages: bool,
    emptied_last: bool,
    grow: bool,
    fail_probe: bool,
    open_page: Option<u32>,
    map_marks: bool,
    carried: Option<oteryn_session::ItemEntry>,
    queries: Option<std::sync::Arc<std::sync::Mutex<Vec<stash::StashFilter>>>>,
}
impl Stepper for Peer {
    fn set_logout_gate(&mut self, gate: oteryn_session::LogoutGate) {
        self.logout_gate = gate;
    }

    async fn feature_exchange(
        &mut self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
        _stamp: Option<
            crate::play::feature_0195_weapon_proficiency::protocol::receipt::SubmissionStamp,
        >,
        progress: &oteryn_session::ExchangeProgress,
    ) -> Result<oteryn_session::GatedCommandResult, SessionError> {
        if command.capability != stash::CAPABILITY_STASH_V1 {
            let reply = self.feature(command).await?;
            return crate::play::tests::tests_audit::fixture_feature_exchange(command, progress, reply);
        }
        use crate::play::tests::tests_audit::wire_admission;
        use oteryn_session::test_support::wire;
        let invalid = |_| SessionError::SessionUnusable;
        let (intent, filter) = stash::decode_stash_query(&command.payload).map_err(invalid)?;
        let request =
            StashCommand::filtered(intent, filter).ok_or(SessionError::SessionUnusable)?;
        let (session, mut transport) =
            wire_admission(1, &[6, 21, stash::CAPABILITY_STASH_V1], None)
                .await
                .map_err(|_| SessionError::SessionUnusable)?;
        let mut session = session?;
        session.set_logout_gate(self.logout_gate.clone());
        let (reply, ()) = tokio::try_join!(
            session.gated_exchange_if(
                command.capability,
                command.kind,
                &command.payload,
                None::<fn() -> Option<()>>,
                progress
            ),
            async {
                let outgoing = oteryn_session::read_frame(&mut transport).await?;
                let decoded = wire::decode_wire_envelope(&outgoing)?.client_command(1)?;
                assert_eq!(decoded.command_type, stash::COMMAND_TYPE_STASH_INTENT);
                assert_eq!(decoded.payload, request.payload);
                let (status, payload) = match self.stash(&request).await {
                    Ok(response) => (
                        response.status,
                        stash::encode_stash_reply(&response.reply).map_err(invalid)?,
                    ),
                    Err(SessionError::SessionUnusable) => (CommandStatus::Accepted, vec![0xff]),
                    Err(error) => return Err(error),
                };
                let frame =
                    wire::encode_command_result(1, 41, decoded.command_id, status, &payload)?;
                oteryn_session::write_frame(&mut transport, &frame).await?;
                Ok(())
            },
        )?;
        Ok(reply)
    }

    fn depot_items(&self) -> oteryn_client_runtime::depot::Items {
        oteryn_client_runtime::depot::Items {
            views: self.carried.into_iter().collect(),
            ..Default::default()
        }
    }
    fn stash_selected(&self) -> bool {
        true
    }
    fn feature_selected(&self, id: u32) -> bool {
        use oteryn_session::{analyser_catalogue, market};
        (self.map_marks && id == oteryn_client_ui::personal_map_marks::request().capability)
            || self.prices
                && matches!(
                    id,
                    oteryn_session::analyser_transport::CAPABILITY_ANALYSER_V1
                        | market::CAPABILITY_MARKET_V1
                        | stash::CAPABILITY_STASH_ACTIONS_V1
                        | analyser_catalogue::CAPABILITY_ANALYSER_NPC_PRICES_V1
                )
    }
    async fn feature(
        &mut self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
    ) -> Result<oteryn_session::GatedCommandResult, SessionError> {
        use oteryn_session::{analyser_catalogue as npc, market_details as market};
        let payload = match command.kind {
            stash::COMMAND_TYPE_STASH_ROW_ACTION => {
                let intent = stash::decode_stash_row_intent(&command.payload)
                    .map_err(|_| SessionError::SessionUnusable)?;
                assert_eq!(command.capability, stash::CAPABILITY_STASH_ACTIONS_V1);
                assert_eq!(intent.row, [7; 16]);
                if intent.action != stash::StashRowAction::Inspect {
                    assert_eq!(self.open_page, Some(0));
                    assert!(intent.action.changes_loot_list());
                } else if self.open_page != Some(0) {
                    return Ok(oteryn_session::GatedCommandResult {
                        command_id: 1,
                        server_sequence: 1,
                        status: CommandStatus::Rejected,
                        payload: Vec::new(),
                    });
                }
                stash::encode_stash_row_result(
                    std::num::NonZeroU32::new(42).ok_or(SessionError::SessionUnusable)?,
                )
            }
            npc::COMMAND_TYPE_ANALYSER_NPC_PRICES => {
                self.open_page = None;
                assert_eq!(npc::decode_request(&command.payload), Ok(vec![42]));
                npc::encode_npc_prices(&[(42, Some(15))])
                    .map_err(|_| SessionError::SessionUnusable)?
            }
            market::COMMAND_TYPE_MARKET_DETAILS => {
                assert_eq!(
                    market::decode_query(&command.payload).ok(),
                    Some(market::Query::Statistics { definition: 42 })
                );
                market::encode_reply(&market::Reply::Statistics(market::Statistics {
                    buy: market::PriceSummary::default(),
                    sell: market::PriceSummary::default(),
                    definition: 42,
                    as_of_us: 2_592_000_000_000,
                    since_us: 0,
                    trades: 0,
                    units: 0,
                    minimum: None,
                    maximum: None,
                    average: None,
                }))
                .map_err(|_| SessionError::SessionUnusable)?
            }
            _ if self.map_marks && *command == oteryn_client_ui::personal_map_marks::request() => {
                self.open_page = None;
                oteryn_client_ui::personal_map_marks::PersonalMapMarks(vec![
                    oteryn_client_ui::personal_map_marks::PersonalMapMark {
                        key: "test".into(),
                        x: 100,
                        y: 100,
                        floor: 7,
                        text: "Test mark".into(),
                    },
                ])
                .encode()
                .ok_or(SessionError::SessionUnusable)?
            }
            _ => return Err(SessionError::SessionUnusable),
        };
        Ok(oteryn_session::GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload,
        })
    }
    fn server_mechanic_selected(&self, capability: u32) -> bool {
        self.prices && capability == oteryn_session::quick_loot::CAPABILITY_QUICK_LOOT_V1
    }
    async fn server_mechanic(
        &mut self,
        command: &oteryn_client_runtime::server_mechanic::ServerMechanicCommand,
    ) -> Result<oteryn_client_runtime::server_mechanic::ServerMechanicResponse, SessionError> {
        use oteryn_session::quick_loot::*;
        assert_eq!(command.capability, CAPABILITY_QUICK_LOOT_V1);
        let intent = decode_quick_loot_request(&command.payload)
            .map_err(|_| SessionError::SessionUnusable)?;
        assert_eq!(intent.filter_mode, Some(QuickLootFilterMode::Skip));
        assert!(matches!(
            intent.action,
            QuickLootAction::FilterSelect | QuickLootAction::FilterAdd
        ));
        self.open_page = None;
        Ok(
            oteryn_client_runtime::server_mechanic::ServerMechanicResponse {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload: encode_quick_loot_result(&QuickLootResult { items: Vec::new(), committed_corpse_count: None })
                    .map_err(|_| SessionError::SessionUnusable)?,
            },
        )
    }
    async fn stash(&mut self, command: &StashCommand) -> Result<StashResponse, SessionError> {
        let (intent, filter) = stash::decode_stash_query(&command.payload)
            .map_err(|_| SessionError::SessionUnusable)?;
        if intent.action == stash::StashAction::Browse {
            self.open_page = Some(intent.page);
        } else {
            assert_eq!(self.open_page, Some(intent.page));
        }
        if let Some(queries) = &self.queries
            && let Some(filter) = &filter
        {
            queries
                .lock()
                .map_err(|_| SessionError::SessionUnusable)?
                .push(filter.clone());
        }
        if let Some(filter) = filter
            && !filter.search.is_empty()
        {
            assert_eq!(filter.search, "apple");
            assert_eq!(filter.category, "other");
            assert_eq!(filter.trader, "Sam");
            assert_eq!(intent.page, 0);
        }
        let mut reply = stash::StashReply {
            outcome: stash::StashOutcome::Opened,
            stowed_quantity: 0,
            transaction: None,
            page: intent.page,
            has_more: false,
            rows: vec![stash::StashRow {
                handle: [7; 16],
                definition_key: "item.apple".into(),
                definition_revision: "r1".into(),
                quantity: 12,
                migration_required: false,
                stack_maximum: None,
            }],
        };
        if self.reverse_pages {
            if self.fail_probe && self.emptied_last && intent.action == stash::StashAction::Browse {
                return Err(SessionError::SessionUnusable);
            }
            let last = if self.grow {
                4
            } else if self.emptied_last {
                2
            } else {
                3
            };
            reply.has_more = intent.page < last;
            if intent.page > last {
                reply.rows.clear();
            } else {
                reply.rows[0].handle = [intent.page as u8 + 1; 16];
            }
            if matches!(intent.action, stash::StashAction::Stow(_)) {
                self.grow = true;
                reply.outcome = stash::StashOutcome::Committed;
                reply.transaction = Some([8; 16]);
            }
            if let stash::StashAction::Withdraw { row, .. } = intent.action {
                if intent.page == 3 {
                    assert!(!self.emptied_last, "withdrawal must execute once");
                    assert_eq!(row, [4; 16]);
                    self.emptied_last = true;
                    reply.rows.clear();
                    reply.outcome = stash::StashOutcome::Committed;
                    reply.transaction = Some([9; 16]);
                } else {
                    assert_eq!(intent.page, 2);
                    assert_eq!(row, [3; 16]);
                }
            }
        }
        if self.prices
            && !self.reverse_pages
            && let Some(handle) = intent.action.stow_handle()
        {
            assert_eq!(self.carried.map(|item| item.handle), Some(handle));
            self.open_page = None;
            reply.outcome = stash::StashOutcome::Committed;
            reply.transaction = Some([8; 16]);
            reply.stowed_quantity = 1;
        }
        if self.amount_limit {
            match intent.action {
                stash::StashAction::Browse => reply.rows[0].quantity = 5_000,
                stash::StashAction::Stow(handle) => {
                    assert_eq!(self.carried.map(|item| item.handle), Some(handle));
                    reply.outcome = stash::StashOutcome::AmountLimit;
                }
                stash::StashAction::Withdraw { row, amount } => {
                    assert_eq!((row, amount), ([7; 16], 2_100));
                    reply.outcome = stash::StashOutcome::AmountLimit;
                }
                _ => return Err(SessionError::SessionUnusable),
            }
        }
        let wire = stash::encode_stash_reply(&reply).map_err(|_| SessionError::SessionUnusable)?;
        Ok(StashResponse {
            status: CommandStatus::Accepted,
            reply: stash::decode_stash_reply(&wire).map_err(|_| SessionError::SessionUnusable)?,
        })
    }
    async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
        tokio::time::sleep(duration).await;
        Ok(())
    }
    fn drain(&mut self) -> Vec<SessionEvent> {
        vec![]
    }
    async fn step(&mut self, _: StepDirection) -> Result<StepOutcome, SessionError> {
        Err(SessionError::SessionUnusable)
    }
    async fn combat(&mut self, _: CombatCommand) -> Result<CombatReport, SessionError> {
        Err(SessionError::SessionUnusable)
    }
    async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
        Ok(None)
    }
}
#[test]
fn stash_price_inspection_reopens_page_after_map_marks_refresh() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
                use crate::play::PlayEvent;
                let (link, incoming, outbox) = play_channel();
                let peer = Peer {
                    prices: true,
                    map_marks: true,
                    ..Default::default()
                };
                let task = tokio::spawn(run_session(peer, incoming, outbox));
                let wait_for_marks = || async {
                    tokio::time::timeout(Duration::from_secs(8), async {
                        loop {
                            if let Some(PlayEvent::Pushed(pushed)) = link.poll()
                                && pushed.personal_map_marks.as_ref().is_some_and(
                                    |result| matches!(result, Ok(marks) if !marks.0.is_empty()),
                                )
                            {
                                break;
                            }
                            tokio::time::sleep(Duration::from_millis(10)).await;
                        }
                    })
                    .await
                };
                wait_for_marks().await?;
                link.open_stash();
                ready(&link).await?;
                wait_for_marks().await?;
                assert!(link.stash_request_prices(&link.stash_panel(), [7; 16], false));
                let feedback = tokio::time::timeout(Duration::from_secs(3), async {
                    loop {
                        if let Some(feedback) = link.stash_price_feedback([7; 16]) {
                            break feedback;
                        }
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                assert!(
                    feedback.contains("NPC buyback average: 15 gold"),
                    "{feedback}"
                );
                task.abort();
                Ok(())
            })
        })?
        .join()
        .map_err(|_| "stash price test panicked")??
}

#[cfg(bevy_shell)]
#[test]
fn stash_loot_remove_updates_confirmed_quick_loot_filter() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
                use oteryn_client_ui::quick_loot::{Action, QuickLootFilterMode};
                let (link, incoming, outbox) = play_channel();
                let task = tokio::spawn(run_session(
                    Peer {
                        prices: true,
                        ..Default::default()
                    },
                    incoming,
                    outbox,
                ));
                tokio::time::timeout(Duration::from_secs(3), async {
                    while !stash_admitted(&link) || !link.quick_loot_panel().selected {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                link.open_stash();
                ready(&link).await?;
                for (index, action) in [
                    Action::Select(QuickLootFilterMode::Skip),
                    Action::Add {
                        mode: QuickLootFilterMode::Skip,
                        definition: 42,
                    },
                ]
                .into_iter()
                .enumerate()
                {
                    assert!(link.quick_loot_action(action));
                    tokio::time::timeout(Duration::from_secs(3), async {
                        while link.quick_loot_panel().confirmed.len() <= index {
                            tokio::task::yield_now().await;
                        }
                    })
                    .await?;
                }
                assert!(link.quick_loot_panel().skipped.contains(&42));
                link.stash_row_action(
                    &link.stash_panel(),
                    stash::StashRowIntent {
                        row: [7; 16],
                        action: stash::StashRowAction::LootRemove,
                    },
                );
                ready(&link).await?;
                assert_eq!(
                    link.stash_panel().feedback.as_deref(),
                    Some("Item removed from the quick-loot filter")
                );
                assert!(!link.quick_loot_panel().skipped.contains(&42));
                link.stash_row_action(
                    &link.stash_panel(),
                    stash::StashRowIntent {
                        row: [7; 16],
                        action: stash::StashRowAction::LootAdd,
                    },
                );
                ready(&link).await?;
                assert!(link.quick_loot_panel().skipped.contains(&42));
                assert!(!link.quick_loot_panel().accepted.contains(&42));
                task.abort();
                Ok(())
            })
        })?
        .join()
        .map_err(|_| "stash loot filter test panicked")??
}

fn stash_admitted(link: &PlayLink) -> bool {
    let mailbox = crate::play::mailbox::lock(&link.mailbox);
    mailbox.stash.selected && !mailbox.scope_initialize
}

async fn ready(link: &PlayLink) -> Result<(), Error> {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let panel = link.stash_panel();
            if panel.selected && !panel.pending && !panel.rows.is_empty() {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await?;
    Ok(())
}

#[test]
// DEFECT L13-296: expected Stash and market remain disabled outside depot access and ignore stale availability; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn special_container_delayed_enable_observably_reenables_stash_outside_depot_observed_defect_l13_296()
 {
    // audit row L13-296
    let (link, _, outbox) = play_channel();
    outbox.stash_initialize(false);
    assert!(!link.stash_panel().selected);
    // A delayed older availability frame is applied through the real stash session reducer.
    outbox.stash_initialize(true);
    // DEFECT: availability has no revision/sequence fence, so the stale enable wins.
    assert!(link.stash_panel().selected);
}
#[test]
fn stash_panel_request_uses_codec_and_applies_encoded_reply() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                let (link, incoming, outbox) = play_channel();
                let source = oteryn_session::ItemEntry {
                    handle: 1u64.try_into()?,
                    item_definition_ref: 42.try_into()?,
                    count: 1.try_into()?,
                    appearance_id: 0,
                    sub_type: 0,
                };
                let peer = Peer { prices: true, carried: Some(source), ..Default::default() };
                let task = tokio::spawn(run_session(peer, incoming, outbox));
                tokio::time::timeout(Duration::from_secs(3), async {
                    while !stash_admitted(&link) {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                link.open_stash();
                ready(&link).await?;
                let rows = link.stash_panel();
                let mut stale = rows.clone();
                stale.rows[0].handle = [99; 16];
                assert!(!link.stash_request_prices(&stale, [7; 16], false));
                assert!(link.stash_request_prices(&rows, [7; 16], false));
                assert!(!link.stash_panel().pending, "inspection does not block withdrawals");
                tokio::time::timeout(Duration::from_secs(3), async {
                    while link.stash_price_feedback([7; 16]).is_none() {
                        tokio::task::yield_now().await;
                    }
                }).await?;
                assert_eq!(link.stash_price_feedback([7; 16]).as_deref(), Some("item.apple\nNPC buyback average: 15 gold\n30-day market average: no completed trades"));
                assert_eq!(link.stash_price_feedback([8; 16]), None);
                assert!(panel_text(&link.stash_panel()).contains("item.apple"));
                #[cfg(bevy_shell)]
                {
                    let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
                    mailbox.discovery.loot.selected = true;
                }
                #[cfg(bevy_shell)]
                {
                    link.stash_row_action(&link.stash_panel(), stash::StashRowIntent {
                        row: [7; 16],
                        action: stash::StashRowAction::LootAdd,
                    });
                    ready(&link).await?;
                    assert_eq!(link.stash_panel().feedback.as_deref(), Some("Item added to the quick-loot filter"));
                }
                for intent in [
                    Intent::StowQuantity { handle: source.handle, amount: 1 },
                    Intent::StowMatching(source.handle),
                    Intent::StowContents(source.handle),
                ] {
                    link.stash_request(intent);
                    ready(&link).await?;
                    assert_eq!(link.stash_panel().feedback.as_deref(), Some("Stowed 1 object."));
                }
                link.stash_filter("apple".into(), "other".into(), "Sam".into());
                ready(&link).await?;
                assert_eq!(link.stash_panel().trader, "Sam");
                assert!(link.stash_panel().server_filtered);
                drop(link);
                task.await?;
                Ok::<(), Error>(())
            })?
        })?
        .join()
        .map_err(|_| "Stash UI test thread panicked")?
}

#[test]
fn stash_stow_and_withdraw_amount_limits_show_distinct_guidance() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
                let (link, incoming, outbox) = play_channel();
                let source = oteryn_session::ItemEntry {
                    handle: 1u64.try_into()?,
                    item_definition_ref: 42.try_into()?,
                    count: 1.try_into()?,
                    appearance_id: 0,
                    sub_type: 0,
                };
                let peer = Peer {
                    amount_limit: true,
                    carried: Some(source),
                    ..Default::default()
                };
                let task = tokio::spawn(run_session(peer, incoming, outbox));
                tokio::time::timeout(Duration::from_secs(3), async {
                    while !stash_admitted(&link) {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                link.open_stash();
                ready(&link).await?;
                for (intent, expected) in [
                    (Intent::Stow(source.handle), "The requested amount exceeds the stash limit."),
                    (Intent::Withdraw { row: 0, amount: 2_100 }, "You can only withdraw up to 20 stacks at a time from the stash."),
                ] {
                    link.stash_request(intent);
                    ready(&link).await?;
                    assert_eq!(link.stash_panel().feedback.as_deref(), Some(expected));
                    assert_eq!(link.world_context_feedback(), None);
                }
                // The item menu stows without the window: the same text appears on screen.
                link.stash_close();
                link.stash_request(Intent::Stow(source.handle));
                ready(&link).await?;
                assert!(!link.stash_panel().open);
                assert_eq!(
                    link.world_context_feedback().as_deref(),
                    Some("The requested amount exceeds the stash limit.")
                );
                drop(link);
                task.await?;
                Ok(())
            })
        })?
        .join()
        .map_err(|_| "Stash amount limit test panicked")??
}

#[test]
fn stash_market_round_trip_keeps_context() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                let (link, incoming, outbox) = play_channel();
                let queries = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
                let task = tokio::spawn(run_session(
                    Peer {
                        queries: Some(queries.clone()),
                        ..Default::default()
                    },
                    incoming,
                    outbox,
                ));
                tokio::time::timeout(Duration::from_secs(3), async {
                    while !stash_admitted(&link) {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                link.market_set_open(true);
                link.market_set_open(false);
                assert!(!link.stash_panel().open);
                use oteryn_input_actions::{
                    ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent,
                };
                assert!(link.stash_input(&[NormalizedInputEvent::Key {
                    code: KeyCode::new(22)?,
                    state: ButtonState::Pressed,
                    modifiers: Modifiers::one(Modifier::Control),
                    repeat: false,
                }]));
                ready(&link).await?;
                link.stash_filter("apple".into(), "other".into(), "Sam".into());
                ready(&link).await?;
                link.stash_sort();
                ready(&link).await?;
                link.stash_close();
                link.open_stash();
                ready(&link).await?;
                assert_eq!(link.stash_panel().query, "apple");
                link.market_set_open(true);
                assert!(!link.stash_panel().open, "Market must replace Stash");
                link.market_set_open(false);
                assert!(
                    link.stash_panel().open,
                    "closing Market must return to Stash"
                );
                ready(&link).await?;
                let panel = link.stash_panel();
                assert_eq!(panel.sort, oteryn_client_ui::stash::Sort::Stock);
                assert!(!link.market_stashback());
                assert_eq!(
                    (&*panel.query, &*panel.category, &*panel.trader),
                    ("apple", "other", "Sam")
                );
                {
                    let observed = queries.lock().map_err(|_| "query log poisoned")?;
                    assert_eq!(observed.len(), 5);
                    let returned = observed.last().ok_or("stashback query")?;
                    assert_eq!(
                        (&*returned.search, &*returned.category, &*returned.trader),
                        ("apple", "other", "Sam")
                    );
                    assert!(returned.stock_order);
                }
                drop(link);
                task.await?;
                Ok::<(), Error>(())
            })?
        })?
        .join()
        .map_err(|_| "Stash round trip thread panicked")?
}

#[test]
fn stash_session_end_preserves_preferences_and_clears_the_open_panel() {
    let (link, _, _) = play_channel();
    let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
    mailbox.stash.sort = oteryn_client_ui::stash::Sort::Stock;
    mailbox.stash.query = "apple".into();
    mailbox.stash.reverse = true;
    mailbox.stash.return_from_market = true;
    mailbox.stash_end();
    assert_eq!(mailbox.stash.sort, oteryn_client_ui::stash::Sort::Stock);
    assert_eq!(mailbox.stash.query, "apple");
    assert!(mailbox.stash.reverse);
    assert!(!mailbox.stash.open);
    assert!(!mailbox.stash.return_from_market);
}

#[test]
fn legacy_stash_preferences_keep_the_saved_stock_order() -> Result<(), Error> {
    use crate::play::ReferencePreferences;

    let mut previous = serde_json::to_value(ReferencePreferences::default())?;
    let fields = previous.as_object_mut().ok_or("preferences object")?;
    fields.remove("stash_filters");
    fields.insert("stash_stock_order".into(), true.into());
    let restored: ReferencePreferences = serde_json::from_value(previous)?;
    assert!(restored.stash_stock_order);
    assert_eq!(
        restored.stash_filters,
        crate::play::StashFilterPreferences::default()
    );
    Ok(())
}

#[test]
fn saved_stash_filters_follow_the_wire_text_limits() {
    use crate::play::ReferencePreferences;

    let mut preferences = ReferencePreferences::default();
    for search in ["é".repeat(64), "é".repeat(65), "hello\nworld".into()] {
        preferences.stash_filters.search.clone_from(&search);
        let wire_filter = stash::StashFilter {
            search,
            ..Default::default()
        };
        let wire_accepts = stash::encode_stash_query(
            stash::StashIntent {
                page: 0,
                action: stash::StashAction::Browse,
            },
            Some(&wire_filter),
        )
        .is_ok();
        assert_eq!(preferences.validate().is_ok(), wire_accepts);
    }
}

#[test]
fn stash_preferences_are_saved_and_restored_in_a_new_session() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                use crate::play::SettingsState;
                let fixture = tempfile::tempdir()?;
                let path = fixture.path().join("oteryn-stash.json");
                let mut settings = SettingsState::new(Some(path.clone()));
                let (link, incoming, outbox) = play_channel();
                settings.sync_stash_preferences(&link);
                let task = tokio::spawn(run_session(Peer::default(), incoming, outbox));
                tokio::time::timeout(Duration::from_secs(3), async {
                    while !stash_admitted(&link) {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                link.stash_filter("apple".into(), "other".into(), "Sam".into());
                ready(&link).await?;
                link.stash_sort();
                ready(&link).await?;
                link.stash_reverse();
                ready(&link).await?;
                settings.sync_stash_preferences(&link);
                assert!(settings.preferences.stash_stock_order);
                drop(link);
                task.await?;

                let mut restored = SettingsState::new(Some(path.clone()));
                let (link, incoming, outbox) = play_channel();
                restored.sync_stash_preferences(&link);
                let panel = link.stash_panel();
                assert_eq!(
                    (&*panel.query, &*panel.category, &*panel.trader),
                    ("apple", "other", "Sam")
                );
                assert!(panel.reverse);
                assert_eq!(
                    link.stash_panel().sort,
                    oteryn_client_ui::stash::Sort::Stock
                );
                let queries = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
                let task = tokio::spawn(run_session(
                    Peer {
                        queries: Some(queries.clone()),
                        ..Default::default()
                    },
                    incoming,
                    outbox,
                ));
                tokio::time::timeout(Duration::from_secs(3), async {
                    while !stash_admitted(&link) {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                link.open_stash();
                ready(&link).await?;
                {
                    let observed = queries.lock().map_err(|_| "query log poisoned")?;
                    let first = observed.first().ok_or("restored stash query")?;
                    assert_eq!(
                        (&*first.search, &*first.category, &*first.trader),
                        ("apple", "other", "Sam")
                    );
                    assert!(first.stock_order);
                }
                link.stash_sort();
                ready(&link).await?;
                restored.sync_stash_preferences(&link);
                assert!(
                    !SettingsState::new(Some(path.clone()))
                        .preferences
                        .stash_stock_order
                );
                drop(link);
                task.await?;
                std::fs::remove_file(path)?;
                Ok::<(), Error>(())
            })?
        })?
        .join()
        .map_err(|_| "Stash preferences thread panicked")?
}

#[test]
fn reverse_stash_pages_start_at_last_and_keep_withdraw_handle() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                let (link, incoming, outbox) = play_channel();
                let task = tokio::spawn(run_session(
                    Peer {
                        reverse_pages: true,
                        ..Default::default()
                    },
                    incoming,
                    outbox,
                ));
                tokio::time::timeout(Duration::from_secs(3), async {
                    while !stash_admitted(&link) {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                link.stash_reverse();
                ready(&link).await?;
                let page = link.stash_panel();
                assert_eq!(page.page, 0);
                assert!(page.has_more);
                assert_eq!(page.rows[0].handle, [4; 16]);
                link.stash_request(Intent::Next);
                ready(&link).await?;
                let page = link.stash_panel();
                assert_eq!(page.page, 1);
                assert_eq!(page.rows[0].handle, [3; 16]);
                link.stash_request(Intent::Withdraw { row: 0, amount: 1 });
                ready(&link).await?;
                link.stash_request(Intent::Previous);
                ready(&link).await?;
                link.stash_request(Intent::Withdraw { row: 0, amount: 12 });
                ready(&link).await?;
                let refreshed = link.stash_panel();
                assert_eq!(refreshed.page, 0);
                assert_eq!(refreshed.rows[0].handle, [3; 16]);
                // The editor limits characters, while the protocol limits UTF-8 bytes.
                link.stash_filter("é".repeat(65), String::new(), String::new());
                let rejected = link.stash_panel();
                assert_eq!(rejected.reverse, refreshed.reverse);
                assert_eq!(rejected.last_server_page, refreshed.last_server_page);
                assert_eq!(rejected.sort, refreshed.sort);
                assert_eq!(rejected.preferences_edit, refreshed.preferences_edit);
                assert_eq!(rejected.query, refreshed.query);
                assert!(rejected.feedback.is_some());
                assert_eq!(rejected.rows, refreshed.rows);
                assert!(!rejected.pending);
                drop(link);
                task.await?;
                Ok::<(), Error>(())
            })?
        })?
        .join()
        .map_err(|_| "reverse stash session panicked")?
}

async fn dispatch_registered_stash(
    incoming: &mut tokio::sync::mpsc::UnboundedReceiver<crate::combat_input::PlayCommand>,
    outbox: &crate::play::Outbox,
    peer: &mut Peer,
) -> Result<StashResponse, Error> {
    use crate::combat_input::PlayCommand;
    let PlayCommand::RegisteredExchange { epoch, serial } = incoming.try_recv()? else {
        return Err("stash did not queue an exchange marker".into());
    };
    let mut attempt = outbox
        .take_ordered_exchange(epoch, serial)
        .ok_or("stash marker did not dispatch")?;
    loop {
        let reply = crate::play::session_loop::registered_exchange(peer, &attempt).await;
        outbox.hold_registered_reply(attempt.id, reply)?;
        outbox.stash_publish(peer);
        let (ended, next) = outbox.publish_exchange_reply_and_next(attempt.id);
        assert!(!ended);
        let Some(next) = next else { break };
        attempt = next;
    }
    Ok(crate::play::mailbox::lock(&outbox.0)
        .stash_fixture_response
        .take()
        .ok_or("stash did not settle a response")?)
}

#[tokio::test]
async fn reversed_mutation_rediscovers_end_on_a_nonzero_page() -> Result<(), Error> {
    let (link, mut incoming, outbox) = play_channel();
    let item = oteryn_session::ItemEntry {
        handle: 1u64.try_into()?,
        item_definition_ref: 42.try_into()?,
        count: 1.try_into()?,
        appearance_id: 0,
        sub_type: 0,
    };
    {
        let mut m = crate::play::mailbox::lock(&outbox.0);
        m.stash.selected = true;
        m.stash.reverse = true;
        m.stash.page = 1;
        m.stash.last_server_page = Some(3);
        m.stash.carried = vec![item];
    }
    let mut peer = Peer {
        logout_gate: crate::play::mailbox::lock(&outbox.0).logout_gate(),
        reverse_pages: true,
        carried: Some(item),
        ..Default::default()
    };
    link.stash_request(Intent::Stow(item.handle));
    let response = dispatch_registered_stash(&mut incoming, &outbox, &mut peer).await?;
    assert_eq!(response.reply.transaction, Some([8; 16]));
    assert_eq!(link.stash_panel().last_server_page, Some(4));
    assert_eq!(response.reply.page, 1);
    assert_eq!(response.reply.rows[0].handle, [4; 16]);
    Ok(())
}

#[tokio::test]
async fn reversed_withdrawal_preserves_receipt_on_failed_page_probe() -> Result<(), Error> {
    let (link, mut incoming, outbox) = play_channel();
    {
        let mut m = crate::play::mailbox::lock(&outbox.0);
        m.stash.selected = true;
        m.stash.reverse = true;
        m.stash.last_server_page = Some(3);
        m.stash.rows = vec![stash::StashRow {
            handle: [4; 16],
            definition_key: "item.apple".into(),
            definition_revision: "r1".into(),
            quantity: 12,
            migration_required: false,
            stack_maximum: None,
        }];
    }
    let mut peer = Peer {
        logout_gate: crate::play::mailbox::lock(&outbox.0).logout_gate(),
        reverse_pages: true,
        fail_probe: true,
        ..Default::default()
    };
    link.stash_request(Intent::Withdraw { row: 0, amount: 12 });
    let response = dispatch_registered_stash(&mut incoming, &outbox, &mut peer).await?;
    assert_eq!(response.reply.outcome, stash::StashOutcome::Committed);
    assert_eq!(response.reply.transaction, Some([9; 16]));
    assert_eq!(link.stash_panel().last_server_page, Some(3));
    assert!(!link.stash_panel().pending);

    peer.fail_probe = false;
    link.stash_request(Intent::Refresh);
    let refresh = dispatch_registered_stash(&mut incoming, &outbox, &mut peer).await?;
    assert_eq!(refresh.reply.outcome, stash::StashOutcome::Opened);
    assert_eq!(link.stash_panel().last_server_page, Some(2));
    Ok(())
}
