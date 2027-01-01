use crate::combat_input::{CombatCommand, CombatReport};
use crate::play::{PlayLink, Stepper, play_channel, run_session};
use oteryn_client_runtime::market::{MarketCommand, MarketResponse, market};
use oteryn_client_ui::market::{Intent, panel_text, row_text};
use oteryn_session::{
    CommandStatus, LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome,
};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

type Error = Box<dyn std::error::Error + Send + Sync>;
fn offer_id() -> [u8; 16] {
    let mut id = [9; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}
struct Peer(Arc<Mutex<Vec<market::MarketRequest>>>);
impl Stepper for Peer {
    fn market_selected(&self) -> bool {
        true
    }
    async fn feature(
        &mut self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
    ) -> Result<oteryn_session::GatedCommandResult, SessionError> {
        details::Peer::default().feature(command).await
    }
    async fn market(&mut self, request: &MarketCommand) -> Result<MarketResponse, SessionError> {
        let bytes = market::encode_request(request.0).map_err(|_| SessionError::SessionUnusable)?;
        let decoded = market::decode_request(&bytes).map_err(|_| SessionError::SessionUnusable)?;
        self.0
            .lock()
            .map_err(|_| SessionError::SessionUnusable)?
            .push(decoded);
        let reply = market::MarketReply {
            action: decoded.action,
            code: if decoded.price == 101 { 2 } else { 1 },
            offer: [0; 16],
            rows: vec![market::MarketRow {
                offer: offer_id(),
                definition: decoded.definition,
                side: 2,
                amount: 5,
                price: 100,
                state: 1,
                expires_at_us: None,
                occurred_at_us: None,
                holder_name: None,
                anonymous: false,
            }],
        };
        let wire = market::encode_reply(&reply).map_err(|_| SessionError::SessionUnusable)?;
        Ok(MarketResponse {
            status: CommandStatus::Accepted,
            reply: Some(market::decode_reply(&wire).map_err(|_| SessionError::SessionUnusable)?),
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
async fn ready(link: &PlayLink) -> Result<(), Error> {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let panel = link.market_panel();
            if panel.selected && panel.pending.is_none() && !panel.rows.is_empty() {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await?;
    Ok(())
}
#[test]
fn market_controls_reach_session_and_apply_encoded_reply() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                let (link, incoming, outbox) = play_channel();
                let requests = Arc::new(Mutex::new(Vec::new()));
                let task = tokio::spawn(run_session(Peer(requests.clone()), incoming, outbox));
                while !link.market_panel().selected {
                    tokio::task::yield_now().await;
                }
                assert!(link.market_details("42", "3", "100", true, false));
                link.market_request(Intent::Browse);
                ready(&link).await?;
                assert!(row_text(&link.market_panel().rows[0]).contains("Item 42"));
                assert!(panel_text(&link.market_panel()).contains("Total: 300"));
                assert!(link.market_details("42", "3", "101", false, false));
                link.market_request(Intent::CreateOffer);
                ready(&link).await?;
                assert!(panel_text(&link.market_panel()).contains("insufficient funds"));
                assert!(link.market_details("42", "3", "100", false, false));
                link.market_request(Intent::CreateOffer);
                ready(&link).await?;
                assert!(link.market_details("42", "3", "100", true, false));
                link.market_set_open(true);
                assert!(
                    link.market_query(oteryn_client_ui::market::details::Query::Catalogue {
                        filter: Default::default(),
                        page: 0,
                    })
                );
                tokio::time::timeout(Duration::from_secs(3), async {
                    while link.market_panel().details.pending.is_some() {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                for intent in [
                    Intent::CreateOffer,
                    Intent::OwnOffers,
                    Intent::CancelOffer,
                    Intent::Browse,
                    Intent::AcceptOffer,
                ] {
                    if matches!(intent, Intent::CancelOffer | Intent::AcceptOffer) {
                        link.market_select_offer(0);
                    }
                    link.market_request(intent);
                    ready(&link).await?;
                }
                drop(link);
                task.await?;
                let requests = requests.lock().map_err(|_| "request log poisoned")?;
                assert_eq!(
                    requests.iter().map(|r| r.action).collect::<Vec<_>>(),
                    [2, 5, 5, 2, 6, 2, 3, 7, 3, 2, 8, 2]
                );
                for request in requests.iter().filter(|r| matches!(r.action, 7 | 8)) {
                    assert_eq!(request.offer, offer_id());
                }
                assert_eq!((requests[2].amount, requests[2].price), (3, 100));
                Ok::<(), Error>(())
            })?
        })?
        .join()
        .map_err(|_| "Market UI test thread panicked")?
}

// Native HWND creation is Windows-only; exercise shared panel lifetime and input here.
#[test]
fn depot_market_open_preserves_panels_and_ctrl_m_can_reopen() -> Result<(), Error> {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let (link, mut incoming, _) = play_channel();
    {
        let mut m = crate::play::mailbox::lock(&link.mailbox);
        m.market.selected = true;
        m.depot.open = true;
        m.prey.open = true;
        m.quest.open = true;
    }
    crate::play::feature_0063_market::input::open_from_depot(&link.mailbox, &link.commands);
    assert!(matches!(
        incoming.try_recv()?,
        crate::combat_input::PlayCommand::Market(_)
    ));
    {
        let mut m = crate::play::mailbox::lock(&link.mailbox);
        assert!(m.market.open && m.depot.open && m.prey.open && m.quest.open);
        assert!(!m.market_shutdown && !m.depot_shutdown && !m.prey_shutdown && !m.quest_shutdown);
        m.market.open = false;
        m.market.pending = None;
    }
    assert!(link.market_input(&[NormalizedInputEvent::Key {
        code: KeyCode::new(16)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Control),
        repeat: false,
    }]));
    assert!(matches!(
        incoming.try_recv()?,
        crate::combat_input::PlayCommand::Market(_)
    ));
    let m = crate::play::mailbox::lock(&link.mailbox);
    assert!(m.market.open && m.depot.open && m.prey.open && m.quest.open);
    assert!(!m.market_shutdown && !m.depot_shutdown && !m.prey_shutdown && !m.quest_shutdown);
    Ok(())
}

#[path = "details.rs"]
mod details;

#[test]
fn market_side_filter_preserves_server_offer_identity() -> Result<(), Error> {
    let (link, mut incoming, _) = play_channel();
    {
        let mut m = crate::play::mailbox::lock(&link.mailbox);
        m.market.selected = true;
        m.market.rows = [1, 2]
            .into_iter()
            .map(|side| market::MarketRow {
                offer: {
                    let mut id = offer_id();
                    id[0] = side;
                    id
                },
                definition: 42,
                side,
                amount: 5,
                price: 100,
                state: 1,
                expires_at_us: None,
                occurred_at_us: None,
                holder_name: None,
                anonymous: false,
            })
            .collect();
    }
    assert!(link.market_filter_side(2));
    link.market_select_offer(0);
    link.market_request(Intent::AcceptOffer);
    let crate::combat_input::PlayCommand::Market(command) = incoming.try_recv()? else {
        return Err("missing market command".into());
    };
    assert_eq!(command.0.action, 8);
    assert_eq!(command.0.offer[0], 2);
    assert!(!link.market_filter_side(3));
    Ok(())
}

#[path = "../native.rs"]
mod native_form;

#[test]
fn market_mutations_read_retired_command_after_signed_resume() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            for (intent, action) in [
                (Intent::CreateOffer, 5),
                (Intent::CancelOffer, 7),
                (Intent::AcceptOffer, 8),
            ] {
                market_lost_ack(intent, action, MarketReceiptCase::Legacy)?;
                market_lost_ack(intent, action, MarketReceiptCase::Committed)?;
            }
            market_lost_ack(Intent::CreateOffer, 5, MarketReceiptCase::Expired)
        })?
        .join()
        .map_err(|_| "Market receipt scenario panicked")?
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MarketReceiptCase {
    Legacy,
    Committed,
    Expired,
    Refused(u8),
    LogoutPending,
    HealthyBinding,
}

#[test]
fn signed_market_replay_preserves_live_refusal_shapes() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            for (intent, action) in [
                (Intent::CreateOffer, 5),
                (Intent::CancelOffer, 7),
                (Intent::AcceptOffer, 8),
            ] {
                for code in [6, 12] {
                    market_lost_ack(intent, action, MarketReceiptCase::Refused(code))?;
                }
            }
            Ok(())
        })?
        .join()
        .map_err(|_| "market refusal test panicked")?
}

#[test]
fn signed_market_receipt_runs_after_logout_fences_an_issued_write() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| market_lost_ack(Intent::CreateOffer, 5, MarketReceiptCase::LogoutPending))?
        .join()
        .map_err(|_| "market logout test panicked")?
}

#[test]
fn signed_market_receipt_retries_while_binding_is_healthy() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| market_lost_ack(Intent::CreateOffer, 5, MarketReceiptCase::HealthyBinding))?
        .join()
        .map_err(|_| "healthy binding test panicked")?
}

fn market_lost_ack(intent: Intent, action: u8, case: MarketReceiptCase) -> Result<(), Error> {
    use crate::native_entry::test_support::Stack;
    use std::sync::atomic::Ordering;
    let (sent, received) = std::sync::mpsc::channel();
    let written = Arc::new(tokio::sync::Notify::new());
    let close = Arc::new(tokio::sync::Notify::new());
    let peer_written = written.clone();
    let peer_close = close.clone();
    let stack = Stack::start_with_game_script(Box::new(move |stream, index, first| {
        let sent = sent.clone();
        let written = peer_written.clone();
        let close = peer_close.clone();
        Box::pin(async move {
            let outcome = market_receipt_peer(stream, index, first, action, case, (written, close))
                .await
                .map_err(|error| error.to_string());
            let _ = sent.send(outcome);
        })
    }))
    .map_err(|error| error.to_string())?;
    let client = crate::ClientBootstrap::new()?.with_native_login(stack.config());
    let admitted = client.request_gameplay_entry()?;
    let (_, link) = client.start_play(admitted)?;
    let runtime = oteryn_client_runtime::ClientRuntime::new()?;
    runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(3), async {
            while !link.market_panel().selected {
                tokio::task::yield_now().await;
            }
            assert!(link.market_details("42", "1", "100", false, false));
            if action != 5 {
                link.market_request(if action == 7 {
                    Intent::OwnOffers
                } else {
                    Intent::Browse
                });
                ready(&link).await?;
                link.market_select_offer(0);
            }
            link.market_request(intent);
            if case == MarketReceiptCase::LogoutPending {
                written.notified().await;
                link.request_logout();
                close.notify_one();
            }
            loop {
                if matches!(link.poll(), Some(crate::play::PlayEvent::Ended(_))) {
                    break;
                }
                tokio::task::yield_now().await;
            }
            Ok::<_, Error>(())
        })
        .await?
    })??;
    received.recv_timeout(Duration::from_secs(1))??;
    assert_eq!(
        stack.admissions.load(Ordering::SeqCst),
        match case {
            MarketReceiptCase::Legacy => 1,
            MarketReceiptCase::HealthyBinding => 3,
            _ => 2,
        },
        "signed Market recovery should open exactly one replacement connection"
    );
    if case != MarketReceiptCase::Legacy {
        received.recv_timeout(Duration::from_secs(1))??;
        if case == MarketReceiptCase::HealthyBinding {
            received.recv_timeout(Duration::from_secs(1))??;
        }
        let expected = match case {
            MarketReceiptCase::Expired => {
                "Check your Market offers and history before trying again. The change may have completed."
            }
            MarketReceiptCase::Refused(6) => "Market refused: offer is no longer available",
            MarketReceiptCase::Refused(12) => "Market refused: Premium required",
            _ => "The server confirmed the market request",
        };
        assert_eq!(link.chat_panel().feedback.as_deref(), Some(expected));
        #[cfg(bevy_shell)]
        assert!(link.terminal_outcomes().contains(expected));
    } else {
        assert!(link.chat_panel().feedback.is_none());
    }
    client.shutdown();
    stack.finish();
    Ok(())
}

async fn market_receipt_peer(
    mut stream: tokio_rustls::server::TlsStream<tokio::net::TcpStream>,
    index: usize,
    first: Vec<u8>,
    action: u8,
    case: MarketReceiptCase,
    (written, close): (Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>),
) -> Result<(), Error> {
    use oteryn_protocol_oteryn as wire;
    use oteryn_session::{read_frame, write_frame};
    use tokio::io::AsyncWriteExt;

    let ordinal = if action == 5 { 1 } else { 2 };
    if case == MarketReceiptCase::HealthyBinding && index == 1 {
        let envelope = wire::decode_wire_envelope(&first)?;
        let resume = envelope.client_resume()?;
        assert_eq!(
            resume.reconnect_material,
            b"fixture original reconnect proof"
        );
        write_frame(
            &mut stream,
            &wire::encode_protocol_error(
                wire::FoundationProtocolError::ReconnectHealthyBindingPresent,
                0,
            )?,
        )
        .await?;
        stream.shutdown().await?;
        return Ok(());
    }
    let generation = crate::native_entry::test_support::receipt_join(
        &mut stream,
        if index == 2 && case == MarketReceiptCase::HealthyBinding {
            1
        } else {
            index
        },
        &first,
        &[63],
        case != MarketReceiptCase::Legacy,
        ordinal,
    )
    .await?;
    if index == 0 && action != 5 {
        let frame = read_frame(&mut stream).await?;
        let query = wire::decode_wire_envelope(&frame)?.client_command(generation)?;
        let query_action = if action == 7 { 3 } else { 2 };
        assert_eq!(
            market::decode_request(query.payload)
                .map_err(|error| format!("{error:?}"))?
                .action,
            query_action
        );
        let reply = market::encode_reply(&market::MarketReply {
            action: query_action,
            code: 1,
            offer: [0; 16],
            rows: vec![market::MarketRow {
                offer: offer_id(),
                definition: 42,
                side: 2,
                amount: 3,
                price: 100,
                state: 1,
                expires_at_us: None,
                occurred_at_us: None,
                holder_name: None,
                anonymous: false,
            }],
        })
        .map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut stream,
            &wire::encode_command_result(
                generation,
                1,
                query.command_id,
                CommandStatus::Accepted,
                &reply,
            )?,
        )
        .await?;
    }
    let frame = read_frame(&mut stream).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(generation)?;
    assert_eq!(
        (command.command_type, command.command_id),
        (market::COMMAND_TYPE_MARKET, ordinal)
    );
    if index == 0 {
        assert_eq!(
            market::decode_request(command.payload)
                .map_err(|error| format!("{error:?}"))?
                .action,
            action
        );
        if case == MarketReceiptCase::LogoutPending {
            written.notify_one();
            close.notified().await;
        }
    } else {
        assert!(
            command.payload.is_empty(),
            "receipt lookup must carry no mutation"
        );
        let (status, reply) = match case {
            MarketReceiptCase::Expired => (CommandStatus::DuplicateOutcomeExpired, Vec::new()),
            _ => {
                let (action, code, offer) = match case {
                    MarketReceiptCase::Refused(code) => (0, code, [0; 16]),
                    _ => (action, 1, offer_id()),
                };
                let reply = market::encode_reply(&market::MarketReply {
                    action,
                    code,
                    offer,
                    rows: Vec::new(),
                })
                .map_err(|error| format!("{error:?}"))?;
                (CommandStatus::DuplicateReplay, reply)
            }
        };
        write_frame(
            &mut stream,
            &wire::encode_command_result(generation, ordinal + 1, ordinal, status, &reply)?,
        )
        .await?;
    }
    stream.shutdown().await?;
    Ok(())
}
