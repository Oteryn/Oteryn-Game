//! S18 verifies attributed public speech on two live clients and captures their original
//! server envelopes, including fresh admissions, for the Session replay.
use super::s18_recorded_harness as harness_support;
use super::*;
use oteryn_dev_client::native_session::{Admission, Session};
use oteryn_dev_client::{ChatDisposition, ChatIntent, ChatLine, ChatSpeechMode, SessionEvent};
use oteryn_protocol_oteryn::{
    FrameLength, MessageType, chat, decode_command_result, decode_wire_envelope,
};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

type WireBytes = Rc<RefCell<Vec<u8>>>;
type SentBytes = Rc<RefCell<Option<Vec<u8>>>>;
type GameplayTls = tokio_rustls::client::TlsStream<TcpStream>;
struct WireCapture {
    received: WireBytes,
    sent: SentBytes,
    admission_sequence: u64,
    character_id: [u8; 16],
    trace: [u8; 16],
}

type RecordedSession = Session<RecordingStream<GameplayTls>>;

struct RecordingStream<S> {
    inner: S,
    received: WireBytes,
    sent: SentBytes,
}

impl<S: AsyncRead + Unpin> AsyncRead for RecordingStream<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let before = buffer.filled().len();
        let result = std::task::ready!(Pin::new(&mut this.inner).poll_read(cx, buffer));
        if result.is_ok() {
            let received = &buffer.filled()[before..];
            let mut bytes = this.received.borrow_mut();
            if bytes.len() + received.len() > 8 * 1024 * 1024 {
                return Poll::Ready(Err(io::Error::other("S18 wire capture exceeds 8 MiB")));
            }
            bytes.extend_from_slice(received);
        }
        Poll::Ready(result)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for RecordingStream<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        let written = std::task::ready!(Pin::new(&mut this.inner).poll_write(cx, bytes))?;
        if let Some(sent) = this.sent.borrow_mut().as_mut() {
            if sent.len() + written > 8 * 1024 * 1024 {
                return Poll::Ready(Err(io::Error::other(
                    "S18 client wire capture exceeds 8 MiB",
                )));
            }
            sent.extend_from_slice(&bytes[..written]);
        }
        Poll::Ready(Ok(written))
    }
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }
}

async fn recorded_character(
    clients: &SeamClients<'_>,
    index: usize,
) -> TestResult<(RecordedSession, WireCapture)> {
    connect_character_using(clients, 0x0b, index, async |request| {
        let received = WireBytes::default();
        let sent = Rc::default();
        let stream = tokio::time::timeout(request.deadline, async {
            let tcp = TcpStream::connect(request.address).await?;
            let stream = connector(request.root_certificate, &EXACT)?
                .connect(ServerName::try_from("localhost")?, tcp)
                .await?;
            if stream.get_ref().1.alpn_protocol() != EXACT.alpn {
                return Err("S18 negotiated wrong ALPN".into());
            }
            Ok::<_, Box<dyn std::error::Error>>(stream)
        })
        .await??;
        let session = Session::admit(
            RecordingStream {
                inner: stream,
                received: Rc::clone(&received),
                sent: Rc::clone(&sent),
            },
            Admission {
                appearance_items: None,
                schema_revision: request.schema_revision,
                character_id: request.character_id,
                admission_material: request.admission_material,
                client_build_id: request.client_build_id,
                supported_capabilities: oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES,
                deadline: request.deadline,
            },
        )
        .await?;
        *sent.borrow_mut() = Some(Vec::new());
        let admission_sequence = session.last_server_sequence();
        let trace = {
            let wire = received.borrow();
            let (prefix, rest) = wire
                .split_at_checked(4)
                .ok_or("S18 missing admission prefix")?;
            let length = FrameLength::from_prefix(prefix)?.get() as usize;
            let frame = rest.get(..length).ok_or("S18 missing admission frame")?;
            let envelope = decode_wire_envelope(frame)?;
            if envelope.message_type() != MessageType::ServerAccepted {
                return Err("S18 first recorded frame is not ServerAccepted".into());
            }
            oteryn_protocol_oteryn::decode_server_accepted(envelope.payload())?
                .connection_trace
                .ok_or("S18 admission trace absent")?
        };

        Ok((
            session,
            WireCapture {
                received,
                sent,
                admission_sequence,
                character_id: clients.characters[index],
                trace,
            },
        ))
    })
    .await
}

async fn service_while<T>(
    parked: &mut RecordedSession,
    action: impl Future<Output = TestResult<T>>,
) -> TestResult<T> {
    service_during(parked, action, false).await
}

async fn service_during<T>(
    parked: &mut RecordedSession,
    action: impl Future<Output = TestResult<T>>,
    keep_events: bool,
) -> TestResult<T> {
    let (done, mut stop) = tokio::sync::oneshot::channel();
    let (result, serviced) = tokio::join!(
        async {
            let result = action.await;
            let _ = done.send(());
            result
        },
        async {
            while stop
                .try_recv()
                .is_err_and(|error| error == tokio::sync::oneshot::error::TryRecvError::Empty)
            {
                if keep_events {
                    parked.service_liveness(Duration::from_millis(100)).await?;
                } else {
                    parked.service_liveness(Duration::from_millis(100)).await?;
                    reject_unexpected_chat(parked)?;
                }
            }
            Ok::<_, Box<dyn std::error::Error>>(())
        },
    );
    serviced?;
    result
}

fn capture(root: &Path, name: &str, bytes: &[u8]) -> TestResult {
    use std::io::Write as _;

    std::fs::File::create_new(root.join(name))
        .and_then(|mut file| file.write_all(bytes))
        .map_err(|error| format!("S18 capture write failed for {name}: {error}"))?;
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn frame_envelopes(
    mut wire: &[u8],
    session: &[u8; 16],
    capacity: &mut harness_support::CapacityAssertions,
) -> TestResult<Vec<serde_json::Value>> {
    let session = uuid_text(session);
    let mut frames = Vec::new();
    while !wire.is_empty() {
        let (prefix, rest) = wire
            .split_at_checked(4)
            .ok_or("S18 incomplete frame prefix")?;
        let length = FrameLength::from_prefix(prefix)?.get() as usize;
        let (body, rest) = rest
            .split_at_checked(length)
            .ok_or("S18 incomplete frame body")?;
        let envelope = decode_wire_envelope(body)?;
        if envelope.message_type() == MessageType::StateDelta {
            use oteryn_protocol_oteryn::{
                container_tree::STATE_DOMAIN_CONTAINER_VIEWS,
                decode_state_delta,
                item_view::{STATE_DOMAIN_CHARACTER_INVENTORY, STATE_DOMAIN_OPEN_CONTAINER},
                npc_service::{STATE_DOMAIN_NPC_CONVERSATION, STATE_DOMAIN_NPC_TRADE_WINDOW},
            };
            let delta = decode_state_delta(envelope.payload())?;
            capacity.observe_delta(delta, envelope.server_sequence(), &mut None)?;
            if matches!(
                delta.domain_id,
                STATE_DOMAIN_CHARACTER_INVENTORY
                    | STATE_DOMAIN_OPEN_CONTAINER
                    | STATE_DOMAIN_CONTAINER_VIEWS
                    | STATE_DOMAIN_NPC_CONVERSATION
                    | STATE_DOMAIN_NPC_TRADE_WINDOW
            ) {
                return Err(format!(
                    "S18 unexpected domain {} at sequence {}",
                    delta.domain_id,
                    envelope.server_sequence()
                )
                .into());
            }
        }
        let (command_id, status) = if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload())?;
            (Some(result.command_id), Some(result.status as u32))
        } else {
            (None, None)
        };
        frames.push(serde_json::json!({
            "command_id": command_id,
            "game_session_id": session,
            "payload": envelope.payload(),
            "server_sequence": envelope.server_sequence(),
            "status": status,
        }));
        wire = rest;
    }
    capacity.require_admission()?;
    Ok(frames)
}

type CommandReceipt = (u64, u64);

fn check_log(client: &RecordedSession, expected: &[ChatLine], phase: &str) -> TestResult {
    let log = client.chat_log().ok_or("S18 chat log absent")?;
    check_lines(log.lines(), expected, phase)
}

fn check_lines<'a>(
    received: impl Iterator<Item = &'a ChatLine>,
    expected: &[ChatLine],
    phase: &str,
) -> TestResult {
    let mut received = received;
    for (index, expected) in expected.iter().enumerate() {
        let actual = received.next();
        if actual != Some(expected) {
            return Err(format!(
                "{phase}: line {index} expected {expected:?}, observed {actual:?}"
            )
            .into());
        }
    }
    if let Some(extra) = received.next() {
        return Err(format!("{phase}: unexpected extra line {extra:?}").into());
    }
    Ok(())
}

async fn move_listener(
    listener: &mut RecordedSession,
    world: &BundleWorld,
    speaker: TilePos,
    target: TilePos,
    receipts: &mut Vec<CommandReceipt>,
) -> TestResult {
    let from = tile(listener.world_spatial().actor_position)?;
    // Keep the route clear of Quentin’s spawn and the adjacent northern cell.
    const QUENTIN: TilePos = TilePos {
        x: 32368,
        y: 32240,
        floor: -7,
    };
    let path = route_avoiding(world, from, &|at| at == target, |at| {
        at != speaker && at != QUENTIN && at != TilePos { y: QUENTIN.y - 1, ..QUENTIN }
    })
    .ok_or_else(|| format!("S18 speech geometry has no authored route: from={from:?} target={target:?} occupied={speaker:?}"))?;
    for direction in path {
        let from = tile(listener.world_spatial().actor_position)?;
        let expected = destination(world, from, direction).ok_or("S18 route landing absent")?;
        let outcome = harness_support::route_step(listener, direction, expected).await?;
        receipts.push((outcome.command_id, outcome.result_server_sequence));
        verdict::Harness::global().progress("speech-listener-walk");
        tokio::time::sleep(Duration::from_millis(u64::from(outcome.step_wait_ms))).await;
    }
    if tile(listener.world_spatial().actor_position)? != target {
        return Err("S18 listener did not reach the required geometry".into());
    }
    Ok(())
}

fn reject_unexpected_chat(client: &mut RecordedSession) -> TestResult {
    for event in client.take_events() {
        if let SessionEvent::ChatLine(line) = event {
            return Err(format!("S18 unsolicited chat publication: {line:?}").into());
        }
    }
    Ok(())
}

async fn observe_delivery(
    client: &mut RecordedSession,
    expected: &[ChatLine],
    mut next: usize,
    after_sequence: u64,
    phase: &str,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        for event in client.take_events() {
            if let SessionEvent::ChatLine(line) = event {
                if line.server_sequence <= after_sequence
                    || line.base_revision.checked_add(1) != Some(line.new_revision)
                    || expected.get(next) != Some(&line.value)
                {
                    return Err(format!(
                        "{phase}: unexpected chat publication at index {next}: {line:?}"
                    )
                    .into());
                }
                next += 1;
            }
        }
        if tokio::time::Instant::now() >= deadline {
            break;
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    if next != expected.len() {
        return Err(format!(
            "{phase}: received {next} chat publications, expected {}",
            expected.len()
        )
        .into());
    }
    check_log(client, expected, phase)
}

fn check_saved_position(role: &str, expected: ActorPosition, actual: ActorPosition) -> TestResult {
    if actual != expected {
        return Err(format!(
            "S18 {role} persisted position differs: expected={expected:?} actual={actual:?}"
        )
        .into());
    }
    Ok(())
}

fn inventory_without_handles(
    mut inventory: oteryn_dev_client::CharacterInventory,
) -> oteryn_dev_client::CharacterInventory {
    // The item handle is scoped to the GameSession. Keep all appearance, subtype, order,
    // slot and quantity fields in the relog comparison.
    let handle = std::num::NonZeroU64::MIN;
    for item in inventory
        .main_backpack
        .iter_mut()
        .chain(&mut inventory.entries)
    {
        item.handle = handle;
    }
    for equipped in &mut inventory.equipment {
        equipped.item.handle = handle;
    }
    inventory
}

/// Read every carried instance and its placement, including nested bags.
async fn committed_items(clients: &SeamClients<'_>, index: usize) -> TestResult<Vec<String>> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_scalar(
        "WITH RECURSIVE placements AS (
            SELECT item_instance_id, to_jsonb(s) AS placement
              FROM game_item_container_slots s WHERE character_id=encode($1,'hex')::uuid
            UNION ALL
            SELECT item_instance_id, to_jsonb(s)
              FROM game_character_equipment_slots s WHERE character_id=encode($1,'hex')::uuid
          ), children AS (
            SELECT item_instance_id, parent_item_instance_id, to_jsonb(c) AS placement
              FROM game_item_container_entries c WHERE character_id=encode($1,'hex')::uuid
            UNION ALL
            SELECT item_instance_id, parent_item_instance_id, to_jsonb(n)
              FROM game_item_nested_entries n WHERE world_id=encode($2,'hex')::uuid
          ), carried AS (
            SELECT item_instance_id, placement FROM placements
            UNION
            SELECT c.item_instance_id, c.placement FROM carried p
              JOIN children c ON c.parent_item_instance_id=p.item_instance_id
          )
          SELECT jsonb_build_array(to_jsonb(i), c.placement)::text FROM carried c
            JOIN game_item_instances i USING (item_instance_id)
           ORDER BY c.item_instance_id, c.placement",
    )
    .bind(clients.characters[index].as_slice())
    .bind(clients.world.as_slice())
    .fetch_all(&mut database)
    .await?)
}

/// The admission capacity is derived independently from the committed build and carried instances.
async fn capacity_baseline(
    clients: &SeamClients<'_>,
    index: usize,
    session: &RecordedSession,
    admission_sequence: u64,
    items: &[String],
) -> TestResult<harness_support::CapacityAssertions> {
    use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let (level, vocation): (i64, String) = sqlx::query_as(
        "SELECT p.level, b.vocation FROM game_character_progression_state p
         JOIN game_character_build_state b USING (character_id)
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(clients.characters[index].as_slice())
    .fetch_one(&mut database)
    .await?;
    if vocation != "sorcerer" || level < 1 {
        return Err(
            format!("S18 expected a valid Sorcerer fixture, got {vocation} level {level}").into(),
        );
    }
    // TibiaWiki Formulae/Sorcerer documents 10 oz per level. D1199 records the
    // measured 600 oz level-one base used by the native qualification profile.
    let total = 60_000 + (u64::try_from(level)? - 1) * 1_000;
    let mut weight = 0;
    for item in items {
        let item: [serde_json::Value; 2] = serde_json::from_str(item)?;
        let definition = item[0]["definition_production_key"]
            .as_str()
            .ok_or("S18 missing carried definition")?;
        let quantity = item[0]["quantity"]
            .as_u64()
            .ok_or("S18 missing carried quantity")?;
        // Unit weights in centi-oz from the TibiaWiki articles for the starter kit.
        let unit = match definition.strip_prefix("oteryn:item.tibia.i") {
            Some("266" | "268") => 270,     // Health Potion, Mana Potion
            Some("2854" | "3003") => 1_800, // Backpack, Rope
            Some("3031") => 1,              // Gold Coin
            Some("3355") => 2_200,          // Leather Helmet
            Some("3457") => 3_500,          // Shovel
            Some("3552") => 900,            // Leather Boots
            Some("3559") => 1_800,          // Leather Legs
            Some("3561") => 2_400,          // Jacket
            Some("3578") => 520,            // Fish
            Some("21348") => 1_500,         // The Scorcher
            Some("21351") => 210,           // Light Stone Shower Rune
            Some("21400") => 1_400,         // Spellbook of the Novice
            Some("34017") => 500,           // Lit Torch
            _ => return Err(format!("S18 unreferenced carried item {definition}").into()),
        };
        weight += quantity * unit;
    }
    let expected = InventoryCapacity::from_carried(total, weight)
        .ok_or("S18 capacity baseline exceeds the wire range")?;
    let sequence = admission_sequence
        .checked_add(1)
        .ok_or("S18 admission sequence exhausted")?;
    harness_support::CapacityAssertions::new(
        session.selected_capabilities(),
        expected,
        weight,
        sequence,
    )
}

async fn journey(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    root: &Path,
    head: &str,
    run: &str,
) -> TestResult<String> {
    let (mut speaker, speaker_capture) = recorded_character(clients, 1).await?;
    let (mut listener, listener_capture) =
        service_while(&mut speaker, recorded_character(clients, 0)).await?;
    let listener_start = listener.world_spatial().actor_position;
    let speaker_items = service_while(&mut listener, committed_items(clients, 1)).await?;
    let listener_items = service_while(&mut speaker, committed_items(clients, 0)).await?;
    let mut speaker_capacity = service_while(
        &mut listener,
        capacity_baseline(
            clients,
            1,
            &speaker,
            speaker_capture.admission_sequence,
            &speaker_items,
        ),
    )
    .await?;
    let mut listener_capacity = service_while(
        &mut speaker,
        capacity_baseline(
            clients,
            0,
            &listener,
            listener_capture.admission_sequence,
            &listener_items,
        ),
    )
    .await?;
    evidence(&format!(
        "FIXTURE row=S18 prerequisite=accounts speaker={} listener={} vocation=sorcerer",
        uuid_text(&clients.characters[1]),
        uuid_text(&clients.characters[0])
    ));
    let speaker_inventory = speaker
        .inventory()
        .ok_or("S18 speaker inventory absent")?
        .clone();
    let listener_inventory = listener
        .inventory()
        .ok_or("S18 listener inventory absent")?
        .clone();
    check_log(&speaker, &[], "speaker fresh admission")?;
    check_log(&listener, &[], "listener fresh admission")?;

    let position = speaker.world_spatial().actor_position;
    let origin = tile(position)?;
    let entities = speaker.world_entities().ok_or("S18 own entities absent")?;
    let own = entities
        .iter()
        .find(|entity| &entity.entity.identity == entities.own_identity())
        .ok_or("S18 own actor absent")?
        .entity;
    // Provisioning fixes the Packet Two name independently of either chat log.
    let name = "Packet Two";
    let attribution = chat::ChatSpeaker {
        identity: own.identity,
        generation: std::num::NonZeroU64::new(own.generation)
            .ok_or("S18 own actor generation is zero")?,
    };
    let line = |mode, text: &str| ChatLine::Local {
        speaker: attribution,
        speaker_name: name.into(),
        mode,
        text: text.into(),
        position,
    };
    let mut speaker_receipts = Vec::new();
    let mut listener_receipts = Vec::new();
    let mut speaker_expected = Vec::new();
    let mut listener_expected = Vec::new();

    // Global Whispering documents adjacency and "pspsps" beyond it, and Local Chat
    // Channel documents visibility. Exact server-side bounds and floor selection come
    // from Crystal 201189f8 game.cpp:6821–6834, 6955–6962 and map_const.hpp:20–21.
    for (dx, dy, dz, label, audible) in [
        (1, -1, 0, "near", true),
        (1, 0, 0, "near-cardinal", true),
        (2, -1, 0, "boundary-whisper-two", true),
        (3, 0, 0, "boundary-whisper-two-x", true),
        (-1, -2, 0, "boundary-whisper-two-y", true),
        // The temple aisles give fixed inside and outside probes in each direction.
        (0, -7, 0, "boundary-north", true),
        (0, -7, 0, "outside-north", false),
        (-8, 3, 0, "boundary-west", true),
        (-9, 3, 0, "outside-west", false),
        (0, 7, 0, "boundary-south", true),
        (0, 7, 0, "outside-south", false),
        (8, 3, 0, "boundary-east", true),
        (9, 3, 0, "outside-east", false),
        (8, 5, 0, "boundary-diagonal", true),
        (8, 5, 0, "outside-corner-x", false),
        (8, 5, 0, "outside-corner-y", false),
        // The balcony landing is inside the horizontal window, one native floor above.
        (7, 4, 1, "other-floor", false),
        (7, 4, 1, "adjacent-other-floor", false),
    ] {
        let target = TilePos {
            x: origin
                .x
                .checked_add_signed(dx)
                .ok_or("S18 x offset overflow")?,
            y: origin
                .y
                .checked_add_signed(dy)
                .ok_or("S18 y offset overflow")?,
            floor: origin
                .floor
                .checked_add(dz)
                .ok_or("S18 floor offset overflow")?,
        };
        service_while(
            &mut speaker,
            move_listener(&mut listener, world, origin, target, &mut listener_receipts),
        )
        .await?;
        // Distinguish every obscured whisper by its original speaker position.
        let (speaker_dx, speaker_dy) = match label {
            "boundary-whisper-two-x" => (1, 0),
            "boundary-whisper-two-y" => (-1, 0),
            "adjacent-other-floor" => (7, 3),
            "boundary-north" => (1, -1),
            "boundary-south" => (1, 1),
            "boundary-west" => (0, 1),
            "boundary-east" => (0, 2),
            "boundary-diagonal" => (0, -1),
            "outside-corner-x" => (-1, -1),
            "outside-corner-y" => (0, -2),
            _ => (0, 0),
        };
        let probe_origin = TilePos {
            x: origin
                .x
                .checked_add_signed(speaker_dx)
                .ok_or("S18 speaker x overflow")?,
            y: origin
                .y
                .checked_add_signed(speaker_dy)
                .ok_or("S18 speaker y overflow")?,
            ..origin
        };
        if probe_origin != origin {
            service_while(
                &mut listener,
                move_listener(
                    &mut speaker,
                    world,
                    target,
                    probe_origin,
                    &mut speaker_receipts,
                ),
            )
            .await?;
        }
        for (mode, suffix) in [
            (ChatSpeechMode::Say, "say"),
            (ChatSpeechMode::Whisper, "whisper"),
        ] {
            let text = format!("s18-{label}-{suffix}-{run}");
            let heard = audible.then_some(
                if label.starts_with("boundary-") && mode == ChatSpeechMode::Whisper {
                    "pspsps"
                } else {
                    text.as_str()
                },
            );
            reject_unexpected_chat(&mut speaker)?;
            reject_unexpected_chat(&mut listener)?;
            let speaker_sequence = speaker.last_server_sequence();
            let listener_sequence = listener.last_server_sequence();
            let speaker_count = speaker_expected.len();
            let listener_count = listener_expected.len();
            let outcome = service_during(
                &mut listener,
                async {
                    Ok(speaker
                        .chat(&ChatIntent::Say {
                            mode,
                            text: text.clone(),
                        })
                        .await?)
                },
                true,
            )
            .await?;
            require_mechanic_acceptance(outcome.status, "S18 speech").map_err(|error| {
                format!(
                    "{error}: trace={} {outcome:?}",
                    uuid_text(&speaker_capture.trace)
                )
            })?;
            if outcome.disposition != ChatDisposition::Ok {
                return Err(format!(
                    "speech {mode:?} first command refused: trace={} {outcome:?}",
                    uuid_text(&speaker_capture.trace)
                )
                .into());
            }
            speaker_receipts.push((outcome.command_id, outcome.result_server_sequence));
            let mut expected_line = line(mode, &text);
            if let ChatLine::Local { position, .. } = &mut expected_line {
                *position = speaker.world_spatial().actor_position;
            }
            speaker_expected.push(expected_line.clone());
            if let Some(heard) = heard {
                if let ChatLine::Local { text, .. } = &mut expected_line {
                    *text = heard.into();
                }
                listener_expected.push(expected_line);
            }
            let listener_at = listener.world_spatial().actor_position;
            let phase = format!("listener case={label} mode={mode:?} position={listener_at:?}");
            let (own_result, listener_result) = tokio::join!(
                observe_delivery(
                    &mut speaker,
                    &speaker_expected,
                    speaker_count,
                    speaker_sequence,
                    "speaker echo attribution and order"
                ),
                observe_delivery(
                    &mut listener,
                    &listener_expected,
                    listener_count,
                    listener_sequence,
                    &phase
                ),
            );
            if let Err(error) = own_result {
                capture(
                    root,
                    "s18-diagnostic-speaker.wire",
                    &speaker_capture.received.borrow(),
                )?;
                return Err(format!(
                    "S18 speaker trace={} command_id={} server_sequence={}: {error}",
                    uuid_text(&speaker_capture.trace),
                    outcome.command_id,
                    outcome.result_server_sequence
                )
                .into());
            }
            if let Err(error) = listener_result {
                capture(
                    root,
                    "s18-diagnostic-listener.wire",
                    &listener_capture.received.borrow(),
                )?;
                return Err(error);
            }
            verdict::Harness::global().progress("speech-delivery");
            evidence(&format!(
                "S18_DELIVERY case={label} mode={mode:?} x={} y={} floor={} heard={}",
                listener_at.x,
                listener_at.y,
                listener_at.floor,
                heard.is_some(),
            ));
        }
        if probe_origin != origin {
            service_while(
                &mut listener,
                move_listener(&mut speaker, world, target, origin, &mut speaker_receipts),
            )
            .await?;
        }
    }
    let listener_landing = listener.world_spatial().actor_position;
    if listener_start == listener_landing {
        return Err("S18 listener travel did not change its position".into());
    }

    let listener_entities = listener
        .world_entities()
        .ok_or("S18 listener entities absent")?;
    let listener_actor = listener_entities
        .iter()
        .find(|entity| &entity.entity.identity == listener_entities.own_identity())
        .ok_or("S18 listener actor absent")?
        .entity;
    let balcony_speaker = chat::ChatSpeaker {
        identity: listener_actor.identity,
        generation: std::num::NonZeroU64::new(listener_actor.generation)
            .ok_or("S18 balcony speaker generation is zero")?,
    };
    let below_target = TilePos {
        x: origin.x + 7,
        y: origin.y + 3,
        ..origin
    };
    for (label, target) in [
        ("below-floor", origin),
        ("adjacent-below-floor", below_target),
    ] {
        service_while(
            &mut listener,
            move_listener(
                &mut speaker,
                world,
                tile(listener_landing)?,
                target,
                &mut speaker_receipts,
            ),
        )
        .await?;
        let below_at = speaker.world_spatial().actor_position;
        for (mode, suffix) in [
            (ChatSpeechMode::Say, "say"),
            (ChatSpeechMode::Whisper, "whisper"),
        ] {
            let text = format!("s18-{label}-{suffix}-{run}");
            reject_unexpected_chat(&mut speaker)?;
            reject_unexpected_chat(&mut listener)?;
            let speaker_sequence = speaker.last_server_sequence();
            let listener_sequence = listener.last_server_sequence();
            let speaker_count = speaker_expected.len();
            let listener_count = listener_expected.len();
            let outcome = service_during(
                &mut speaker,
                async {
                    Ok(listener
                        .chat(&ChatIntent::Say {
                            mode,
                            text: text.clone(),
                        })
                        .await?)
                },
                true,
            )
            .await?;
            require_mechanic_acceptance(outcome.status, "S18 balcony speech")?;
            if outcome.disposition != ChatDisposition::Ok {
                return Err(format!("S18 balcony speech refused: {outcome:?}").into());
            }
            listener_receipts.push((outcome.command_id, outcome.result_server_sequence));
            listener_expected.push(ChatLine::Local {
                speaker: balcony_speaker,
                speaker_name: "Packet One".into(),
                mode,
                text,
                position: listener_landing,
            });
            let (below, own) = tokio::join!(
                observe_delivery(
                    &mut speaker,
                    &speaker_expected,
                    speaker_count,
                    speaker_sequence,
                    "below-floor must hear no speech"
                ),
                observe_delivery(
                    &mut listener,
                    &listener_expected,
                    listener_count,
                    listener_sequence,
                    "balcony speaker echo"
                ),
            );
            below?;
            own?;
            verdict::Harness::global().progress("speech-delivery");
            evidence(&format!(
                "S18_DELIVERY case={label} mode={mode:?} x={} y={} floor={} heard=false",
                below_at.x, below_at.y, below_at.floor
            ));
        }
    }
    let speaker_landing = speaker.world_spatial().actor_position;
    if position == speaker_landing || tile(speaker_landing)? != below_target {
        return Err("S18 speaker did not change position to the final probe tile".into());
    }

    let speaker_session = speaker.join_snapshot().game_session_id;
    let listener_session = listener.join_snapshot().game_session_id;
    let logout = service_while(
        &mut listener,
        harness_support::asserted_logout(&mut speaker, clients.url, speaker_capture.trace),
    )
    .await?;
    speaker_receipts.push((logout.command_id, logout.result_server_sequence));
    let logout =
        harness_support::asserted_logout(&mut listener, clients.url, listener_capture.trace)
            .await?;
    listener_receipts.push((logout.command_id, logout.result_server_sequence));
    reject_unexpected_chat(&mut speaker)?;
    reject_unexpected_chat(&mut listener)?;
    check_log(&speaker, &speaker_expected, "speaker through logout")?;
    check_log(&listener, &listener_expected, "listener through logout")?;
    if speaker.inventory() != Some(&speaker_inventory)
        || listener.inventory() != Some(&listener_inventory)
    {
        return Err("S18 inventory changed during the speech journey".into());
    }
    drop((speaker, listener));

    let binding = format!("{head} {run}\n");
    let save = |role: &str,
                recording: &WireCapture,
                capacity: &mut harness_support::CapacityAssertions,
                session: [u8; 16],
                receipts: &[CommandReceipt]|
     -> TestResult {
        let mut bytes = binding.as_bytes().to_vec();
        let mut provenance = format!("{} {}", hex(&session), hex(&recording.character_id));
        for (command, sequence) in receipts {
            use std::fmt::Write as _;
            write!(provenance, " {command}:{sequence}")?;
        }
        bytes.extend_from_slice(provenance.as_bytes());
        bytes.push(b'\n');
        let sent = recording.sent.borrow();
        let sent = sent
            .as_ref()
            .filter(|sent| !sent.is_empty())
            .ok_or("S18 captured no client commands")?;
        bytes.extend_from_slice(hex(sent).as_bytes());
        bytes.push(b'\n');
        let wire = recording.received.borrow();
        bytes.extend_from_slice(&wire);
        capture(root, &format!("s18-{role}.wire"), &bytes)?;
        let envelopes = frame_envelopes(&wire, &session, capacity)
            .map_err(|error| format!("S18 {role} trace={} {error}", uuid_text(&recording.trace)))?;
        capture(
            root,
            &format!("s18-{role}.json"),
            &serde_json::to_vec(&envelopes)?,
        )
    };
    save(
        "speaker",
        &speaker_capture,
        &mut speaker_capacity,
        *speaker_session.as_bytes(),
        &speaker_receipts,
    )?;
    save(
        "listener",
        &listener_capture,
        &mut listener_capacity,
        *listener_session.as_bytes(),
        &listener_receipts,
    )?;
    for (index, previous, expected_position, role, items, inventory) in [
        (
            1,
            speaker_session,
            speaker_landing,
            "speaker-relog",
            &speaker_items,
            speaker_inventory,
        ),
        (
            0,
            listener_session,
            listener_landing,
            "listener-relog",
            &listener_items,
            listener_inventory,
        ),
    ] {
        let mut database = sqlx::PgConnection::connect(clients.url).await?;
        let saved: Option<(i32, i32, i16)> = sqlx::query_as(
            "SELECT tile_x, tile_y, tile_floor FROM game_character_last_positions
             WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid",
        )
        .bind(clients.characters[index].as_slice())
        .bind(clients.world.as_slice())
        .fetch_optional(&mut database)
        .await?;
        let expected = (
            expected_position.x,
            expected_position.y,
            expected_position.floor,
        );
        if saved != Some(expected) {
            return Err(format!(
                "S18 {role} durable position expected={expected:?} actual={saved:?}"
            )
            .into());
        }
        let (mut fresh, recording) = recorded_character(clients, index).await?;
        if &committed_items(clients, index).await? != items {
            return Err(
                format!("S18 {role} committed carried instances or placements changed").into(),
            );
        }
        if fresh.inventory().cloned().map(inventory_without_handles)
            != Some(inventory_without_handles(inventory))
        {
            return Err(format!("S18 {role} visible inventory changed").into());
        }
        if fresh.join_snapshot().game_session_id == previous {
            return Err("S18 relog reused the old gameplay session".into());
        }
        check_saved_position(
            role,
            expected_position,
            fresh.world_spatial().actor_position,
        )?;
        let admission_sequence = fresh.last_server_sequence();
        observe_delivery(
            &mut fresh,
            &[],
            0,
            admission_sequence,
            "fresh relog must not show historical speech",
        )
        .await?;
        let mut capacity =
            capacity_baseline(clients, index, &fresh, recording.admission_sequence, items).await?;
        let session = *fresh.join_snapshot().game_session_id.as_bytes();
        let logout =
            harness_support::asserted_logout(&mut fresh, clients.url, recording.trace).await?;
        reject_unexpected_chat(&mut fresh)?;
        check_log(&fresh, &[], role)?;
        save(
            role,
            &recording,
            &mut capacity,
            session,
            &[(logout.command_id, logout.result_server_sequence)],
        )?;
    }

    let expected = format!(
        "speaker={}\ngeneration={}\nname={name}\nx={}\ny={}\nfloor={}\nbalcony_speaker={}\nbalcony_generation={}\nbalcony_x={}\nbalcony_y={}\nbalcony_floor={}\n",
        hex(&attribution.identity),
        attribution.generation,
        position.x,
        position.y,
        position.floor,
        hex(&balcony_speaker.identity),
        balcony_speaker.generation,
        listener_landing.x,
        listener_landing.y,
        listener_landing.floor,
    );
    capture(
        root,
        "s18-expected.txt",
        format!("{binding}{expected}").as_bytes(),
    )?;
    let mut digest = Sha256::new();
    for file in [
        "s18-expected.txt",
        "s18-listener-relog.json",
        "s18-listener-relog.wire",
        "s18-listener.json",
        "s18-listener.wire",
        "s18-speaker-relog.json",
        "s18-speaker-relog.wire",
        "s18-speaker.json",
        "s18-speaker.wire",
    ] {
        digest.update(Sha256::digest(std::fs::read(root.join(file))?));
    }
    let capture_digest = hex(&digest.finalize());
    Ok(format!(
        "head={head};run={run};speaker=Packet_Two;near=verified;four_boundaries=verified;outside_sides_and_corners=verified;other_floor=verified;relog=verified;capture_sha256={capture_digest}"
    ))
}

/// The paired client journey covers say, whisper, range and fresh capture replay.
pub(super) async fn run_full(clients: &SeamClients<'_>, world: &BundleWorld) -> TestResult {
    let mut row = verdict::Row::new("S18", "S18", &["yell-gate", "yell", "mute", "fresh-login"]);
    let result = verdict::indexed_timeout(
        Duration::from_secs(180),
        verdict::observe(full_speech(clients, world, &mut row)),
    )
    .await
    .unwrap_or_else(|_| Err("S18 full speech deadline".into()));
    row.finish(&result);
    verdict::Harness::global().progress("s18-full-verdict");
    Ok(())
}

async fn full_speech(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    row: &mut verdict::Row,
) -> TestResult {
    let (mut low, low_capture) = recorded_character(clients, 1).await?;
    let denied = low
        .chat(&ChatIntent::Say {
            mode: ChatSpeechMode::Yell,
            text: "s18 low level".into(),
        })
        .await?;
    evidence(&format!(
        "S18_YELL_GATE trace={} {denied:?}",
        uuid_text(&low_capture.trace)
    ));
    if (denied.status, denied.disposition, denied.wait_seconds)
        != (CommandStatus::Accepted, ChatDisposition::LevelTooLow, 0)
    {
        return Err(format!("S18 expected LevelTooLow: {denied:?}").into());
    }
    observe_delivery(
        &mut low,
        &[],
        0,
        denied.result_server_sequence,
        "low-level yell",
    )
    .await?;
    row.pass("yell-gate", "typed under-level refusal and no publication");

    // The level fixture changes eligibility before the tested admission. It does not
    // grant a cooldown, mute, publication, or any state checked after the final logout.
    let low_session = low.join_snapshot().game_session_id;
    evidence(&format!(
        "FIXTURE row=S18.full profile=sorcerer level=100 session={low_session:?}"
    ));
    request_fixture_control(
        uuid_text(low_session.as_bytes()),
        "--profile",
        Some(String::from("sorcerer")),
    )
    .await?;
    harness_support::asserted_logout(&mut low, clients.url, low_capture.trace).await?;
    reject_unexpected_chat(&mut low)?;
    let (mut speaker, capture) = recorded_character(clients, 1).await?;
    let (mut peer, peer_capture) =
        service_while(&mut speaker, recorded_character(clients, 0)).await?;
    let speaker_items = committed_items(clients, 1).await?;
    let peer_items = committed_items(clients, 0).await?;
    let speaker_inventory = speaker
        .inventory()
        .cloned()
        .ok_or("S18 full speaker inventory absent")?;
    let peer_inventory = peer
        .inventory()
        .cloned()
        .ok_or("S18 full peer inventory absent")?;
    let position = speaker.world_spatial().actor_position;
    let origin = tile(position)?;
    let observer_at = tile(peer.world_spatial().actor_position)?;
    let path = route(world, observer_at, |at| {
        let x = at.x.abs_diff(origin.x);
        let y = at.y.abs_diff(origin.y);
        at.floor == origin.floor && x == 9 && y <= 5
    })
    .ok_or("S18 no authored route to the yell observation tile")?;
    let target = path.iter().try_fold(observer_at, |from, &direction| {
        destination(world, from, direction).ok_or("S18 invalid yell-route step")
    })?;
    service_while(
        &mut speaker,
        move_listener(&mut peer, world, origin, target, &mut Vec::new()),
    )
    .await?;

    let entities = speaker
        .world_entities()
        .ok_or("S18 speaker entities absent")?;
    let actor = entities
        .iter()
        .find(|entity| &entity.entity.identity == entities.own_identity())
        .ok_or("S18 speaker actor absent")?
        .entity;
    let attribution = chat::ChatSpeaker {
        identity: actor.identity,
        generation: std::num::NonZeroU64::new(actor.generation)
            .ok_or("S18 speaker generation is zero")?,
    };
    let yell = ChatIntent::Say {
        mode: ChatSpeechMode::Yell,
        text: "s18 eligible yell".into(),
    };
    let expected = [ChatLine::Local {
        speaker: attribution,
        speaker_name: "Packet Two".into(),
        mode: ChatSpeechMode::Yell,
        text: "S18 ELIGIBLE YELL".into(),
        position,
    }];
    let speaker_before = speaker.last_server_sequence();
    let peer_before = peer.last_server_sequence();
    let accepted =
        service_during(&mut peer, async { Ok(speaker.chat(&yell).await?) }, true).await?;
    if (accepted.status, accepted.disposition, accepted.wait_seconds)
        != (CommandStatus::Accepted, ChatDisposition::Ok, 0)
    {
        return Err(format!(
            "S18 eligible yell refused: trace={} {accepted:?}",
            uuid_text(&capture.trace)
        )
        .into());
    }
    let (own, other) = tokio::join!(
        observe_delivery(
            &mut speaker,
            &expected,
            0,
            speaker_before,
            "eligible yell echo"
        ),
        observe_delivery(
            &mut peer,
            &expected,
            0,
            peer_before,
            "eligible yell beyond say range"
        ),
    );
    own?;
    other?;
    row.pass(
        "yell",
        "one uppercase echo and one attributed delivery beyond say range",
    );

    let mut speaker_expected = expected.to_vec();
    assert_spam_mute(&mut speaker, &capture, 5, &mut speaker_expected).await?;
    row.pass("mute", "first spam mute: five seconds");
    service_while(
        &mut peer,
        harness_support::asserted_logout(&mut speaker, clients.url, capture.trace),
    )
    .await?;
    check_log(&speaker, &speaker_expected, "speaker through logout")?;
    harness_support::asserted_logout(&mut peer, clients.url, peer_capture.trace).await?;
    reject_unexpected_chat(&mut peer)?;
    check_log(&peer, &expected, "S18 full listener through logout")?;

    if speaker.inventory() != Some(&speaker_inventory) || peer.inventory() != Some(&peer_inventory)
    {
        return Err("S18 full speech changed visible inventory".into());
    }
    let (mut fresh, fresh_capture) = recorded_character(clients, 1).await?;
    if fresh.join_snapshot().game_session_id == speaker.join_snapshot().game_session_id {
        return Err("S18 full reused the original session".into());
    }
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let saved: Option<(i32, i32, i16)> = sqlx::query_as(
        "SELECT tile_x, tile_y, tile_floor FROM game_character_last_positions
         WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid",
    )
    .bind(clients.characters[1].as_slice())
    .bind(clients.world.as_slice())
    .fetch_optional(&mut database)
    .await?;
    if saved != Some((position.x, position.y, position.floor))
        || committed_items(clients, 1).await? != speaker_items
        || committed_items(clients, 0).await? != peer_items
        || fresh.inventory().cloned().map(inventory_without_handles)
            != Some(inventory_without_handles(speaker_inventory))
    {
        return Err("S18 full durable position or inventory differs at relog".into());
    }
    check_saved_position(
        "S18 full fresh speaker",
        position,
        fresh.world_spatial().actor_position,
    )?;
    // Let the first mute expire while keeping the fresh connection alive. The
    // next flood must exercise a new offence, not the remaining first mute.
    fresh.service_liveness(Duration::from_secs(5)).await?;
    reject_unexpected_chat(&mut fresh)?;
    check_log(&fresh, &[], "S18 full before post-relog flood")?;
    let mut fresh_expected = Vec::new();
    // Tibia's chat manual: a spam mute lasts five seconds times the square
    // of the offence count. The second offence therefore lasts 20 seconds.
    assert_spam_mute(&mut fresh, &fresh_capture, 20, &mut fresh_expected).await?;
    harness_support::asserted_logout(&mut fresh, clients.url, fresh_capture.trace).await?;
    check_log(
        &fresh,
        &fresh_expected,
        "S18 full fresh speaker through logout",
    )?;
    row.pass(
        "fresh-login",
        "fresh session at saved position with empty chat and second-offence mute of twenty seconds",
    );
    Ok(())
}

async fn assert_spam_mute(
    speaker: &mut RecordedSession,
    capture: &WireCapture,
    expected_seconds: u32,
    speaker_expected: &mut Vec<ChatLine>,
) -> TestResult {
    let position = speaker.world_spatial().actor_position;
    let entities = speaker
        .world_entities()
        .ok_or("S18 speaker entities absent")?;
    let actor = entities
        .iter()
        .find(|entity| &entity.entity.identity == entities.own_identity())
        .ok_or("S18 speaker actor absent")?
        .entity;
    let attribution = chat::ChatSpeaker {
        identity: actor.identity,
        generation: std::num::NonZeroU64::new(actor.generation)
            .ok_or("S18 speaker generation is zero")?,
    };
    for index in 0..32 {
        let text = format!("s18 flood {index}");
        let submitted = speaker
            .chat(&ChatIntent::Say {
                mode: ChatSpeechMode::Say,
                text: text.clone(),
            })
            .await?;
        match (
            submitted.status,
            submitted.disposition,
            submitted.wait_seconds,
        ) {
            (CommandStatus::Accepted, ChatDisposition::Ok, 0) => {
                speaker_expected.push(ChatLine::Local {
                    speaker: attribution,
                    speaker_name: "Packet Two".into(),
                    mode: ChatSpeechMode::Say,
                    text,
                    position,
                })
            }
            (CommandStatus::Accepted, ChatDisposition::Muted, seconds)
                if seconds == expected_seconds =>
            {
                evidence(&format!(
                    "S18_MUTE trace={} {submitted:?}",
                    uuid_text(&capture.trace)
                ));
                return Ok(());
            }
            _ => {
                return Err(format!(
                    "S18 expected spam mute of {expected_seconds}s: trace={} {submitted:?}",
                    uuid_text(&capture.trace)
                )
                .into());
            }
        }
    }
    Err(format!("S18 no {expected_seconds}s spam mute after 32 lines").into())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>, world: &BundleWorld) {
    let started = tokio::time::Instant::now();
    let result = verdict::indexed_timeout(
        Duration::from_secs(540),
        verdict::observe(async {
            let root = required("E2E_ALL_CAPTURE_DIR")?;
            let checkout = std::process::Command::new("git")
                .args(["rev-parse", "HEAD"])
                .output()?;
            if !checkout.status.success() {
                return Err("S18 capture head unavailable".into());
            }
            let head = String::from_utf8(checkout.stdout)?;
            let root = Path::new(&root);
            let run = root
                .file_name()
                .and_then(std::ffi::OsStr::to_str)
                .filter(|name| name.starts_with("row-captures.") && name.len() == 19)
                .ok_or("S18 requires the cloud wrapper's fresh capture directory")?;
            journey(clients, world, root, head.trim(), run).await
        }),
    )
    .await;
    let seconds = started.elapsed().as_secs_f64();
    match result {
        Ok(Ok(expected)) => evidence(&format!(
            "e2e_all scenario=S18.client status=CAPTURED seconds={seconds:.3} evidence={expected}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=S18.client status=FAIL seconds={seconds:.3} evidence={error}"
        )),
        Err(_) => evidence(&format!(
            "e2e_all scenario=S18.client status=FAIL seconds={seconds:.3} evidence=timeout"
        )),
    }
}

#[cfg(test)]
mod audit_tests {
    use super::*;

    #[test]
    fn rejects_wrong_attribution_delivery_and_relogged_history() {
        let line = |identity, generation, name: &str, text: &str| ChatLine::Local {
            speaker: chat::ChatSpeaker {
                identity: [identity; 16],
                generation: std::num::NonZeroU64::new(generation).expect("nonzero audit fixture"),
            },
            speaker_name: name.into(),
            mode: ChatSpeechMode::Whisper,
            text: text.into(),
            position: ActorPosition {
                x: 32369,
                y: 32238,
                floor: 7,
            },
        };
        let expected = [line(1, 2, "Packet Two", "pspsps")];
        assert!(check_lines(expected.iter(), &expected, "control").is_ok());
        let mut next_probe = expected[0].clone();
        if let ChatLine::Local { position, .. } = &mut next_probe {
            position.x += 1;
        }
        let probes = [expected[0].clone(), next_probe];
        assert!(check_lines(probes.iter(), &probes, "distinct whisper probes").is_ok());
        assert!(
            check_lines(
                [&probes[0], &probes[0]].into_iter(),
                &probes,
                "delayed duplicate cannot satisfy next whisper"
            )
            .is_err()
        );

        for invalid in [
            line(2, 2, "Packet Two", "pspsps"),
            line(1, 3, "Packet Two", "pspsps"),
            line(1, 2, "Packet One", "pspsps"),
            line(1, 2, "Packet Two", "private text"),
        ] {
            assert!(check_lines([&invalid].into_iter(), &expected, "mutation").is_err());
        }
        assert!(check_lines(std::iter::empty(), &expected, "missing listener echo").is_err());
        for corner in ["outside-corner-x", "outside-corner-y"] {
            assert!(check_lines(expected.iter(), &[], corner).is_err());
        }
        let clear = [line(1, 2, "Packet Two", "cardinal text")];
        assert!(check_lines(clear.iter(), &clear, "clear cardinal whisper").is_ok());
        assert!(check_lines(expected.iter(), &clear, "redacted cardinal whisper").is_err());
        assert!(check_lines(expected.iter(), &[], "relog leakage").is_err());
    }

    #[test]
    fn rejects_speaker_relog_reset_to_admission_position() {
        let admission = ActorPosition {
            x: 32369,
            y: 32238,
            floor: 7,
        };
        let landing = ActorPosition {
            x: 32376,
            y: 32241,
            ..admission
        };
        assert!(check_saved_position("speaker-relog", landing, landing).is_ok());
        assert!(check_saved_position("speaker-relog", landing, admission).is_err());
    }
}

#[path = "client_row_s18_replay.rs"]
mod replay;
