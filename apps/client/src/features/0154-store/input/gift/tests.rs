use crate::combat_input::PlayCommand;
use crate::play::{
    Outbox,
    feature_0011_world_interaction::protocol::use_receipts::{self, Error, identity},
    mailbox::{lock, logout::WireExchange},
    play_channel,
};
use oteryn_client_runtime::{coin_transfer as gift, raw_feature::FeatureCommand};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{CommandStatus, GatedCommandResult, Session, SessionError};
use std::time::Duration;
use tokio::{io::DuplexStream, runtime::Runtime};

const CAPS: &[u32] = &[4, 6, 21, gift::CAPABILITY];
const FIELDS: [&str; 2] = ["Alice", "25"];
const QUOTE: &str = r#"{"result":"ok","quote":"019a65f0-0000-7000-8000-000000000001","recipient":"Alice","amount":"25","transferable":"100","non_transferable":"20"}"#;

struct GiftWire {
    session: Session<DuplexStream>,
    peer: DuplexStream,
}

impl GiftWire {
    async fn admit(outbox: &Outbox) -> Result<Self, Error> {
        let (client, mut peer) = tokio::io::duplex(64 * 1024);
        let (session, sent) = tokio::join!(
            use_receipts::admit(client, CAPS),
            use_receipts::admit_peer(&mut peer, CAPS)
        );
        sent?;
        let mut session = session?;
        session.set_legacy_logout_gate(lock(&outbox.0).logout_gate());
        Ok(Self { session, peer })
    }

    async fn reply(
        &mut self,
        exchange: &WireExchange,
        status: CommandStatus,
        payload: &[u8],
        first_write: impl FnOnce(),
    ) -> Result<GatedCommandResult, Error> {
        let (result, peer) = tokio::join!(
            self.session.gated_exchange_if(
                exchange.command.capability,
                exchange.command.kind,
                &exchange.command.payload,
                None::<fn() -> Option<()>>,
                &exchange.progress
            ),
            async {
                let body = oteryn_session::read_frame(&mut self.peer).await?;
                let request = wire::decode_wire_envelope(&body)?.client_command(1)?;
                assert_eq!(request.command_type, gift::COMMAND);
                assert_eq!(request.payload, exchange.command.payload);
                assert_eq!(exchange.progress.command_id(), Some(request.command_id));
                first_write();
                let reply = wire::encode_command_result(
                    1,
                    request.command_id + 34,
                    request.command_id,
                    status,
                    payload,
                )?;
                oteryn_session::write_frame(&mut self.peer, &reply).await?;
                Ok::<_, Error>(request.command_id)
            }
        );
        let reply = result?;
        assert_eq!(reply.command_id, peer?);
        Ok(reply)
    }

    async fn send_without_reply(&mut self, exchange: &WireExchange) -> Result<(), Error> {
        tokio::select! {
            body = oteryn_session::read_frame(&mut self.peer) => {
                let body = body?;
                let wire = wire::decode_wire_envelope(&body)?.client_command(1)?;
                assert_eq!(wire.command_type, gift::COMMAND);
                assert_eq!(wire.payload, exchange.command.payload);
                assert_eq!(exchange.progress.command_id(), Some(wire.command_id));
                Ok(())
            }
            result = self.session.gated_exchange_if(
                exchange.command.capability,
                exchange.command.kind,
                &exchange.command.payload,
                None::<fn() -> Option<()>>,
                &exchange.progress,
            ) => Err(format!("Gift write returned before the peer replied: {result:?}").into()),
        }
    }
}

fn reply_payload(json: &str) -> Result<Vec<u8>, Error> {
    gift::encode_reply(json).map_err(|error| format!("{error:?}").into())
}

fn settlement(request: &gift::Request) -> Result<Vec<u8>, Error> {
    let hex = request.operation.map(|byte| format!("{byte:02x}")).concat();
    let operation = format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    );
    reply_payload(
        &serde_json::json!({
            "result": "ok", "operation": operation, "pending": false,
            "receipt": {"receipt": {"amount": "25", "transferable_after": "75",
                "non_transferable_after": "20", "occurred_at": "2026-11-09T00:00:00Z"}}
        })
        .to_string(),
    )
}

fn gift_runtime() -> Result<Runtime, std::io::Error> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
}

pub(crate) struct GiftTestDriver {
    runtime: Runtime,
    wire: GiftWire,
    outbox: Outbox,
    exchange: Option<WireExchange>,
}

impl Outbox {
    pub(crate) fn gift_test_driver(&self) -> Result<GiftTestDriver, Box<dyn std::error::Error>> {
        let runtime = gift_runtime()?;
        let wire = runtime
            .block_on(GiftWire::admit(self))
            .map_err(|error| error as Box<dyn std::error::Error>)?;
        Ok(GiftTestDriver {
            runtime,
            wire,
            outbox: self.clone(),
            exchange: None,
        })
    }
}

impl GiftTestDriver {
    pub(crate) fn command(
        &mut self,
        commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    ) -> Result<FeatureCommand, Box<dyn std::error::Error>> {
        assert!(self.exchange.is_none());
        let exchange = self
            .outbox
            .take_fifo_feature(commands.try_recv()?)
            .ok_or("missing registered Gift command")?;
        let command = exchange.command.clone();
        self.exchange = Some(exchange);
        Ok(command)
    }

    pub(crate) fn reply(
        &mut self,
        status: CommandStatus,
        payload: Vec<u8>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let exchange = self.exchange.take().ok_or("missing sent Gift command")?;
        let reply = self
            .runtime
            .block_on(self.wire.reply(&exchange, status, &payload, || {}))
            .map_err(|error| error as Box<dyn std::error::Error>)?;
        self.outbox.hold_exchange_reply(exchange.id, Ok(reply))?;
        assert!(!self.outbox.publish_exchange_reply(exchange.id));
        Ok(())
    }
}

#[test]
fn coin_gift_session_loop_applies_only_the_platform_receipt() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(128 << 20)
        .spawn(|| {
            gift_runtime()?.block_on(async {
                tokio::time::timeout(Duration::from_secs(5), async {
                    let (link, incoming, outbox) = play_channel();
                    let GiftWire { session, mut peer } = GiftWire::admit(&outbox).await?;
                    let task = tokio::spawn(crate::play::run_session(session, incoming, outbox));
                    while !link.store_panel().selected {
                        tokio::task::yield_now().await;
                    }
                    for (action, command_id) in [(0, 7), (1, 8)] {
                        assert!(link.coin_gift_control(action, FIELDS.map(str::to_owned)));
                        let body = oteryn_session::read_frame(&mut peer).await?;
                        let cmd = wire::decode_wire_envelope(&body)?.client_command(1)?;
                        assert_eq!(
                            (cmd.command_type, cmd.command_id),
                            (gift::COMMAND, command_id)
                        );
                        let request =
                            gift::decode(cmd.payload).map_err(|error| format!("{error:?}"))?;
                        assert_eq!(
                            (request.action, request.recipient.as_str(), request.amount),
                            (if action == 0 { 1 } else { 2 }, FIELDS[0], 25)
                        );
                        let response = if action == 0 {
                            reply_payload(QUOTE)?
                        } else {
                            settlement(&request)?
                        };
                        let frame = wire::encode_command_result(
                            1,
                            command_id + 34,
                            command_id,
                            CommandStatus::Accepted,
                            &response,
                        )?;
                        oteryn_session::write_frame(&mut peer, &frame).await?;
                        while link.store_panel().gift.pending.is_some() {
                            tokio::task::yield_now().await;
                        }
                        if action == 0 {
                            assert!(link.store_panel().gift.receipt.is_empty());
                        }
                    }
                    let p = link.store_panel();
                    assert!(p.gift.confirmed.is_none());
                    assert!(p.gift.receipt.contains("Balance after: 95"));
                    assert!(p.gift.receipt.contains("Gift receipt:"));
                    drop(link);
                    task.await?;
                    Ok::<_, Error>(())
                })
                .await?
            })
        })?
        .join()
        .map_err(|_| "gift session thread")?
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    A0,
    A1,
    A2,
    F,
    E,
    H1,
    H0,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Read,
    Mutation,
}

async fn gift_logout_case(row: Row, kind: Kind) -> Result<(), Error> {
    use crate::play::mailbox::logout::ExchangeSlot;
    let (link, mut commands, outbox) = play_channel();
    let mut peer = GiftWire::admit(&outbox).await?;
    outbox.store_initialize(true, false);
    if kind == Kind::Mutation {
        // Start confirmation from an already-reviewed draft.
        lock(&outbox.0).store.gift.quote = Some(gift::Request {
            action: 1,
            recipient: FIELDS[0].into(),
            amount: 25,
            quote: identity(1),
            ..Default::default()
        });
    }

    let action = usize::from(kind == Kind::Mutation);
    assert!(link.coin_gift_control(action, FIELDS.map(str::to_owned)));
    assert!(
        outbox.owns_exchange_slot(ExchangeSlot::Gift),
        "Gift {row:?}/{kind:?} must reserve the registry slot before dispatch"
    );
    let marker = commands.try_recv()?;
    assert!(matches!(marker, PlayCommand::RegisteredExchange { .. }));
    assert!(commands.try_recv().is_err());
    assert!(outbox.next_exchange().is_none());
    let exchange = outbox
        .take_fifo_feature(marker)
        .ok_or("registered Gift attempt")?;
    let request = gift::decode(&exchange.command.payload).map_err(|error| format!("{error:?}"))?;
    assert_eq!(request.action, if kind == Kind::Read { 1 } else { 2 });
    assert_eq!(link.store_panel().gift.pending.as_ref(), Some(&request));
    assert!(exchange.progress.command_id().is_none());

    if row == Row::A0 {
        link.request_logout();
        let result = peer
            .session
            .gated_exchange_if(
                gift::CAPABILITY,
                gift::COMMAND,
                &exchange.command.payload,
                None::<fn() -> Option<()>>,
                &exchange.progress,
            )
            .await;
        assert!(matches!(
            result,
            Err(SessionError::LogoutInterrupted { sent: false })
        ));
        assert!(exchange.progress.command_id().is_none());
        assert!(outbox.next_exchange().is_none());
        assert_eq!(
            link.store_panel().gift.pending.is_some(),
            kind == Kind::Read
        );
        assert!(link.store_panel().gift.confirmed.is_none());
        return Ok(());
    }

    let needs_lookup = row == Row::H0 && kind == Kind::Mutation;
    if needs_lookup {
        peer.send_without_reply(&exchange).await?;
    } else {
        let payload = if kind == Kind::Read {
            reply_payload(QUOTE)?
        } else {
            settlement(&request)?
        };
        let reply = peer
            .reply(&exchange, CommandStatus::Accepted, &payload, || {
                if row == Row::A1 {
                    link.request_logout();
                    assert_eq!(link.store_panel().gift.pending.as_ref(), Some(&request));
                    assert!(link.store_panel().gift.receipt.is_empty());
                }
            })
            .await?;
        outbox.hold_exchange_reply(exchange.id, Ok(reply))?;
    }
    if matches!(row, Row::A2 | Row::F | Row::E | Row::H1) {
        link.request_logout();
    }

    if matches!(row, Row::A1 | Row::A2) {
        assert!(!outbox.publish_exchange_reply(exchange.id));
        let panel = link.store_panel();
        assert_eq!(panel.gift.pending.as_ref(), Some(&request));
        assert!(panel.gift.receipt.is_empty());
        assert_eq!(panel.gift.confirmed.is_some(), kind == Kind::Mutation);
        assert!(panel.gift_reviewed.is_none());
        return Ok(());
    }

    match row {
        Row::F => outbox.logout_refused(None),
        Row::E => outbox.accepted_logout_request(),
        Row::H1 | Row::H0 => {
            let destination = identity(7);
            assert_eq!(outbox.logout_pending(), row == Row::H1);
            {
                let mut mailbox = lock(&outbox.0);
                assert!(mailbox.commit_exchange_handoff(Some(destination)));
                mailbox.reset_scope_state();
            }
            assert!(outbox.next_exchange().is_none());
            link.scope_presented(destination);
            assert!(outbox.next_exchange().is_none());
            outbox.store_initialize(true, false);
            outbox.scope_initialized();
            if needs_lookup {
                let lookup = outbox
                    .next_exchange()
                    .ok_or("transferred Gift receipt attempt")?;
                assert_ne!(lookup.id, exchange.id);
                let receipt =
                    gift::decode(&lookup.command.payload).map_err(|error| format!("{error:?}"))?;
                assert_eq!(receipt.action, 3);
                assert_eq!(receipt.operation, request.operation);
                let panel = link.store_panel();
                assert_eq!(panel.gift.pending, Some(receipt));
                assert_eq!(panel.gift.confirmed.as_ref(), Some(&request));
                let mut destination_peer = GiftWire::admit(&outbox).await?;
                let reply = destination_peer
                    .reply(
                        &lookup,
                        CommandStatus::Accepted,
                        &settlement(&request)?,
                        || {},
                    )
                    .await?;
                outbox.hold_exchange_reply(lookup.id, Ok(reply))?;
                assert!(!outbox.publish_exchange_reply(lookup.id));
            }
        }
        _ => return Err("unexpected Gift retirement row".into()),
    }

    let panel = link.store_panel();
    assert!(panel.gift.pending.is_none());
    assert!(panel.gift.confirmed.is_none());
    assert!(outbox.next_exchange().is_none());
    assert_eq!(outbox.logout_pending(), row == Row::E);
    if kind == Kind::Mutation {
        assert_eq!(panel.gift.last_operation, Some(request.operation));
        assert!(panel.gift.receipt.contains("Balance after: 95"));
    } else {
        assert!(panel.gift.receipt.is_empty());
        assert_eq!(panel.gift.quote.is_some(), row == Row::F);
        assert_eq!(panel.gift_reviewed.is_some(), row == Row::F);
    }
    Ok(())
}

macro_rules! gift_logout_cases {
    ($($name:ident: $row:ident, $kind:ident;)*) => {$(
        #[test]
        fn $name() -> Result<(), Error> {
            std::thread::Builder::new()
                .stack_size(64 << 20)
                .spawn(|| gift_runtime()?.block_on(async {
                    tokio::time::timeout(
                        Duration::from_secs(5),
                        gift_logout_case(Row::$row, Kind::$kind),
                    ).await?
                }))?
                .join()
                .map_err(|_| "Gift logout test panicked")?
        }
    )*};
}

gift_logout_cases! {
    gift_a0_read_parks_unsent_review: A0, Read;
    gift_a0_mutation_releases_unsent_confirmation: A0, Mutation;
    gift_a1_read_holds_reply_after_first_write: A1, Read;
    gift_a1_mutation_holds_receipt_after_first_write: A1, Mutation;
    gift_a2_read_holds_decoded_quote: A2, Read;
    gift_a2_mutation_holds_decoded_receipt: A2, Mutation;
    gift_f_read_applies_held_quote: F, Read;
    gift_f_mutation_settles_held_receipt: F, Mutation;
    gift_e_read_discards_held_quote: E, Read;
    gift_e_mutation_settles_held_receipt: E, Mutation;
    gift_h1_read_discards_source_quote: H1, Read;
    gift_h1_mutation_carries_settled_receipt: H1, Mutation;
    gift_h0_read_discards_source_quote: H0, Read;
    gift_h0_mutation_transfers_receipt_lookup: H0, Mutation;
}
