use super::*;
use crate::{
    combat_input::{CombatCommand, CombatReport},
    play::{PlayLink, PlayView, Stepper, play_channel, run_session},
};
use oteryn_client_runtime::server_mechanic::ServerMechanicCommand;
use oteryn_protocol_oteryn::{
    Direction, MessageType, coin_market, coin_transfer, decode_command_result,
    decode_wire_envelope, encode_command_result,
};
use oteryn_renderer::TileCoord;
use oteryn_session::{
    CommandStatus, GatedCommandResult, LogoutResult, SessionError, SessionEvent, StepDirection,
    StepOutcome,
};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    sync::{mpsc, oneshot, watch},
    task::JoinHandle,
    time::timeout,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const LIMIT: Duration = Duration::from_secs(5);
const BUY_CASES: [(u64, u64, &str); 4] = [
    (100, 62, "g25-primary-buy.bin"),
    (20, 20, "g25-floor-buy.bin"),
    (42, 26, "g25-above-floor-buy.bin"),
    (4_000_000, 2_500_000, "g25-cap-buy.bin"),
];

#[derive(serde::Deserialize)]
struct Offer {
    operation: [u8; 16],
    offer: String,
    expires: i64,
}

fn reply(captures: &Path, name: &str) -> TestResult<GatedCommandResult> {
    let bytes = std::fs::read(captures.join(name))
        .map_err(|error| format!("reading captured frame {name}: {error}"))?;
    decode_reply(&bytes)
}

fn decode_reply(bytes: &[u8]) -> TestResult<GatedCommandResult> {
    let frame = decode_wire_envelope(bytes)?;
    frame.validate(Direction::ServerToClient, true)?;
    assert_eq!(frame.message_type(), MessageType::CommandResult);
    let response = decode_command_result(frame.payload())?;
    assert_eq!(response.status, CommandStatus::Accepted);
    assert!(response.command_id > 0 && frame.server_sequence() > 0);
    Ok(GatedCommandResult {
        command_id: response.command_id,
        status: response.status,
        server_sequence: frame.server_sequence(),
        payload: response.payload.to_vec(),
    })
}

struct Exchange {
    request: ServerMechanicCommand,
    reply: oneshot::Sender<GatedCommandResult>,
}

// Supply captured wire replies at the transport seam. The shipped loop dispatches every result.
struct CaptureTransport {
    requests: mpsc::UnboundedSender<Exchange>,
    idle: watch::Sender<()>,
}

impl Stepper for CaptureTransport {
    fn market_selected(&self) -> bool {
        true
    }
    fn server_mechanic_selected(&self, capability: u32) -> bool {
        capability == coin_transfer::CAPABILITY
    }
    async fn server_mechanic(
        &mut self,
        request: &ServerMechanicCommand,
    ) -> Result<GatedCommandResult, SessionError> {
        let (reply, received) = oneshot::channel();
        self.requests
            .send(Exchange {
                request: request.clone(),
                reply,
            })
            .map_err(|_| SessionError::SessionUnusable)?;
        received.await.map_err(|_| SessionError::SessionUnusable)
    }
    async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
        self.idle.send_replace(());
        tokio::time::sleep(duration).await;
        Ok(())
    }
    fn drain(&mut self) -> Vec<SessionEvent> {
        Vec::new()
    }
    async fn step(&mut self, _: StepDirection) -> Result<StepOutcome, SessionError> {
        Err(SessionError::SessionUnusable)
    }
    async fn combat(&mut self, _: CombatCommand) -> Result<CombatReport, SessionError> {
        Err(SessionError::SessionUnusable)
    }
    async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
        Err(SessionError::SessionUnusable)
    }
}

struct Replay {
    app: App,
    requests: mpsc::UnboundedReceiver<Exchange>,
    idle: watch::Receiver<()>,
    task: JoinHandle<()>,
}

impl Replay {
    async fn start() -> TestResult<Self> {
        let (link, commands, outbox) = play_channel();
        let (transport, requests) = mpsc::unbounded_channel();
        let (idle_signal, idle) = watch::channel(());
        let task = tokio::spawn(run_session(
            CaptureTransport {
                requests: transport,
                idle: idle_signal,
            },
            commands,
            outbox,
        ));
        timeout(LIMIT, async {
            while !link.market_panel().selected {
                tokio::task::yield_now().await;
            }
        })
        .await?;
        let mut owner = HostOwner::new(None).map_err(|error| error.to_string())?;
        owner.phase = Phase::Playing;
        owner.play = Some(crate::bevy_shell::owner::ActivePlay {
            view: PlayView::new(TileCoord::new(100, 100), 7, &[])
                .map_err(|error| error.to_string())?,
            link,
        });
        let mut app = App::new();
        app.insert_non_send(owner)
            .init_resource::<InputFocus>()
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
            });
        install(&mut app);
        Ok(Self {
            app,
            requests,
            idle,
            task,
        })
    }

    fn link(&self) -> TestResult<&PlayLink> {
        let owner = self.app.world().non_send::<HostOwner>();
        Ok(&owner.play.as_ref().ok_or("missing active play")?.link)
    }

    fn named(&mut self, name: &str) -> TestResult<Entity> {
        self.app
            .world_mut()
            .query::<(Entity, &Name)>()
            .iter(self.app.world())
            .find_map(|(entity, candidate)| (candidate.as_str() == name).then_some(entity))
            .ok_or_else(|| format!("missing widget {name}").into())
    }

    fn click(&mut self, action: usize) -> TestResult {
        let entity = self.named(&format!("coin_market.action.{action}"))?;
        self.app.world_mut().trigger(Activate { entity });
        self.app.update();
        Ok(())
    }

    fn text(&mut self) -> TestResult<String> {
        self.app.update();
        let label = self.named("coin_market.server")?;
        Ok(self
            .app
            .world()
            .get::<Text>(label)
            .ok_or("market text")?
            .0
            .clone())
    }

    async fn request(&mut self, capability: u32, command: u32) -> TestResult<Exchange> {
        let exchange = timeout(LIMIT, self.requests.recv())
            .await?
            .ok_or("session stopped before sending the expected command")?;
        assert_eq!(
            (exchange.request.capability, exchange.request.command_type),
            (capability, command)
        );
        assert!(self.requests.is_empty());
        Ok(exchange)
    }

    async fn market_request(&mut self) -> TestResult<Exchange> {
        self.request(coin_market::CAPABILITY, coin_market::COMMAND)
            .await
    }

    async fn market_reply(
        &mut self,
        exchange: Exchange,
        expected: &coin_market::Request,
        reply: GatedCommandResult,
    ) -> TestResult {
        assert_eq!(
            exchange.request.payload,
            coin_market::encode(expected).map_err(|_| "invalid expected market request")?
        );
        exchange
            .reply
            .send(reply)
            .map_err(|_| "session dropped market reply")?;
        let link = self.link()?;
        timeout(LIMIT, async {
            while link.market_panel().coins.pending.is_some() {
                tokio::task::yield_now().await;
            }
        })
        .await?;
        Ok(())
    }

    async fn open_book(&mut self, reply: GatedCommandResult) -> TestResult {
        assert!(self.link()?.coin_market_open_bound());
        let exchange = self.market_request().await?;
        self.market_reply(exchange, &coin_market::Request::default(), reply)
            .await
    }

    async fn finish(self) -> TestResult {
        let Self {
            app,
            mut requests,
            mut idle,
            task,
        } = self;
        // Closing the owner cancels the session. Check that it reaches the idle branch first.
        idle.mark_unchanged();
        timeout(LIMIT, async {
            tokio::select! {
                observed = idle.changed() => observed.map_err(|_| "session stopped before going idle"),
                _ = requests.recv() => Err("unexpected queued command or closed replay transport"),
            }
        })
        .await??;
        assert!(requests.is_empty());
        drop(app);
        timeout(LIMIT, task).await??;
        Ok(())
    }
}

fn uuid_text(id: [u8; 16]) -> String {
    let hex = id
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

fn bind_buy_reply(
    mut reply: GatedCommandResult,
    captured: [u8; 16],
    generated: [u8; 16],
    price: u64,
) -> TestResult<GatedCommandResult> {
    let payload = coin_market::decode_reply(&reply.payload).map_err(|_| "invalid buy reply")?;
    let mut value: Value = serde_json::from_str(&payload)?;
    assert_eq!(value["operation"], uuid_text(captured));
    assert_eq!(value["result"], "ok");
    assert_eq!(value["kind"], "buy");
    assert_eq!(value["amount"], 25);
    assert_eq!(value["price"], price);
    assert_eq!(value["pending"], false);
    // Correlate the captured reply's operation echo with this execution's fresh request.
    value["operation"] = uuid_text(generated).into();
    reply.payload =
        coin_market::encode_reply(&value.to_string()).map_err(|_| "invalid buy reply")?;
    Ok(reply)
}

fn check_buy_review(buyer: &mut Replay, price: u64, total: u64, fee: u64) -> TestResult {
    for (index, value) in ["25".to_owned(), price.to_string()].into_iter().enumerate() {
        let field = buyer.named(&format!("coin_market.field.{index}"))?;
        buyer
            .app
            .world_mut()
            .entity_mut(field)
            .insert(EditableText::new(value));
    }
    buyer.click(3)?;
    let rendered = buyer.text()?;
    assert!(
        rendered.contains(&format!("total {total} gold, fee {fee} gold;")),
        "{rendered}"
    );
    assert!(buyer.link()?.market_panel().coins.pending.is_none());
    Ok(())
}

async fn check_buys(buyer: &mut Replay, captures: &Path, offers: &[Offer; 4]) -> TestResult {
    check_buy_review(buyer, 40, 1_000, 25)?;
    check_buy_review(buyer, 4_800_000, 120_000_000, 2_500_000)?;
    let mut generated = BTreeSet::new();
    for (offer, (price, fee, reply_file)) in offers.iter().zip(BUY_CASES) {
        check_buy_review(buyer, price, 25 * price, fee)?;
        let before = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
        buyer.click(6)?;
        let exchange = buyer.market_request().await?;
        let request =
            coin_market::decode(&exchange.request.payload).map_err(|_| "invalid buy request")?;
        let operation = request.operation;
        assert_eq!((operation[6] >> 4, operation[8] >> 6), (7, 2));
        let after = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
        let mut timestamp = [0; 8];
        timestamp[2..].copy_from_slice(&operation[..6]);
        assert!((before..=after).contains(&u128::from(u64::from_be_bytes(timestamp))));
        assert!(generated.insert(operation));
        assert!(offers.iter().all(|offer| offer.operation != operation));
        buyer
            .market_reply(
                exchange,
                &coin_market::Request {
                    action: 4,
                    amount: 25,
                    price,
                    operation,
                    ..Default::default()
                },
                bind_buy_reply(
                    reply(captures, reply_file)?,
                    offer.operation,
                    operation,
                    price,
                )?,
            )
            .await?;
        let panel = buyer.link()?.market_panel().coins;
        assert_eq!(panel.feedback, "Server confirmed");
        assert!(panel.pending.is_none() && panel.confirmed.is_none());
    }
    Ok(())
}

async fn check_listing(captures: &Path, offers: &[Offer; 4]) -> TestResult {
    let mut observer = Replay::start().await?;
    let listing = reply(captures, "g25-listing.bin")?;
    let next_sequence = listing.server_sequence + 1;
    let next_command = listing.command_id + 1;
    observer.open_book(listing).await?;
    let market = observer.link()?.market_panel();
    assert!(market.coins.book_view && !market.coins.own_quotes && market.coins.pending.is_none());
    assert_eq!(market.coins.feedback, "Server confirmed");
    let rows = market.coins.quotes["offers"]
        .as_array()
        .ok_or("missing market book")?;
    assert_eq!(rows.len(), offers.len());
    assert_eq!(
        market.coins.quotes.get("next_offer_cursor"),
        Some(&Value::Null)
    );
    let rendered = observer.text()?;
    assert_eq!(
        rendered.lines().nth(1),
        Some("Server confirmed"),
        "{rendered}"
    );
    let displayed: Vec<_> = rendered
        .lines()
        .filter_map(|line| {
            let (index, terms) = line.split_once(". ")?;
            index.parse::<usize>().ok().map(|_| terms)
        })
        .collect();
    assert_eq!(displayed.len(), offers.len(), "{rendered}");
    for (offer, (price, _, _)) in offers.iter().zip(BUY_CASES) {
        let mut matches = rows.iter().filter(|row| row["offer"] == offer.offer);
        let row = matches
            .next()
            .ok_or("public offer missing in client store")?;
        assert!(matches.next().is_none());
        assert_eq!(row["name"], "Packet Two");
        assert_eq!(row["side"], "buy");
        assert_eq!(row["amount"], 25);
        assert_eq!(row["remaining"], 25);
        assert_eq!(row["price"], price);
        assert_eq!(row["state"], 1);
        assert!(offer.expires > 0);
        assert_eq!(row["expires"], offer.expires);
        assert!(
            displayed.contains(
                &format!("buy 25 coins at {price} gold each — Packet Two — open").as_str()
            ),
            "{rendered}"
        );
    }

    observer.click(0)?;
    let exchange = observer.market_request().await?;
    let error = encode_command_result(
        1,
        next_sequence,
        next_command,
        CommandStatus::Accepted,
        &coin_market::encode_reply(r#"{"result":"depot_required"}"#)
            .map_err(|_| "invalid negative listing reply")?,
    )?;
    observer
        .market_reply(
            exchange,
            &coin_market::Request::default(),
            decode_reply(&error)?,
        )
        .await?;
    let rendered = observer.text()?;
    assert_eq!(
        rendered.lines().nth(1),
        Some("depot required"),
        "{rendered}"
    );
    assert!(!rendered.contains("coins at"), "{rendered}");
    observer.finish().await
}

async fn check_gifts(buyer: &mut Replay, captures: &Path) -> TestResult {
    for (amount, reply_file) in [(50, "g25-gift-refused.bin"), (25, "g25-gift.bin")] {
        assert!(
            buyer
                .link()?
                .coin_gift_control(0, ["Packet One".into(), amount.to_string()])
        );
        let exchange = buyer
            .request(coin_transfer::CAPABILITY, coin_transfer::COMMAND)
            .await?;
        assert_eq!(
            exchange.request.payload,
            coin_transfer::encode(&coin_transfer::Request {
                action: 1,
                amount,
                recipient: "Packet One".into(),
                ..Default::default()
            })
            .map_err(|_| "invalid expected gift review request")?
        );
        let review = reply(captures, reply_file)?;
        let payload = coin_transfer::decode_reply(&review.payload)
            .map_err(|_| "invalid captured gift review")?;
        let terms: Value = serde_json::from_str(&payload)?;
        if amount == 25 {
            assert_eq!(terms["transferable"], "25");
            assert_eq!(terms["non_transferable"], "50");
        } else {
            assert_eq!(
                terms,
                serde_json::json!({"result": "insufficient_transferable"})
            );
        }
        exchange
            .reply
            .send(review)
            .map_err(|_| "session dropped gift reply")?;
        let link = buyer.link()?;
        timeout(LIMIT, async {
            while link.store_panel().gift.pending.is_some() {
                tokio::task::yield_now().await;
            }
        })
        .await?;
        let store = link.store_panel();
        let feedback = store.feedback.as_deref();
        if amount == 50 {
            assert_eq!(
                feedback,
                Some("Gift: insufficient_transferable. No local coin balance was changed.")
            );
            assert!(store.gift.quote.is_none() && store.gift_reviewed.is_none());
        } else {
            let quote = store
                .gift
                .quote
                .ok_or("reviewed gift missing in client store")?;
            assert_eq!((quote.recipient.as_str(), quote.amount), ("Packet One", 25));
            assert_eq!(quote.quote[6] >> 4, 7);
            assert!(
                feedback.is_some_and(|text| text.contains("Balance: 75.")),
                "{feedback:?}"
            );
        }
        assert!(store.gift.pending.is_none() && store.gift.confirmed.is_none());
        assert!(store.gift.receipt.is_empty());
    }
    Ok(())
}

#[test]
fn g25_replays_market_and_gift_into_client_store() -> TestResult {
    let Some(captures) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return Ok(());
    };
    let captures = std::path::PathBuf::from(captures);
    std::thread::Builder::new()
        .stack_size(128 << 20)
        .spawn(move || {
            oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
                let offers: [Offer; 4] =
                    serde_json::from_slice(&std::fs::read(captures.join("g25-offers.json"))?)?;
                check_listing(&captures, &offers).await?;
                let mut buyer = Replay::start().await?;
                buyer
                    .open_book(reply(&captures, "g25-opening-book.bin")?)
                    .await?;
                assert!(buyer.text()?.contains("No offers on this page."));
                buyer.click(11)?;
                let exchange = buyer.market_request().await?;
                let wallet_reply = reply(&captures, "g25-wallet.bin")?;
                let payload = coin_market::decode_reply(&wallet_reply.payload)
                    .map_err(|_| "invalid wallet reply")?;
                let wallet: Value = serde_json::from_str(&payload)?;
                assert_eq!(wallet["transferable"], "25");
                assert_eq!(wallet["non_transferable"], "50");
                buyer
                    .market_reply(
                        exchange,
                        &coin_market::Request {
                            action: 9,
                            ..Default::default()
                        },
                        wallet_reply,
                    )
                    .await?;
                let rendered = buyer.text()?;
                assert_eq!(
                    rendered.lines().nth(1),
                    Some("Server confirmed"),
                    "{rendered}"
                );
                assert!(
                    rendered.contains("Balance: 75\r\nReserved: 0\r\n"),
                    "{rendered}"
                );
                check_buys(&mut buyer, &captures, &offers).await?;
                check_gifts(&mut buyer, &captures).await?;
                buyer.finish().await
            })
        })?
        .join()
        .map_err(|_| "G25 replay thread failed")??
}
