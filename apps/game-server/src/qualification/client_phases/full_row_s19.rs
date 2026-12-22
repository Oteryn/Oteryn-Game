//! S19: the sender and a nearby observer receive each exact typing transition.
//! Typing is transient. A fresh observer must see no old indicator and still receive updates.
use super::harness_support::{
    CapacityAssertions, ObservedWire, RecordingWire, drain_through_logout, require_logout_eof,
};
use super::*;
use oteryn_dev_client::client_ui::player_typing::{PlayerTypingPanel, TypingIndicator, protocol};
use oteryn_dev_client::native_session::{
    Admission, AppliedDelta, GatedCommandResult, Session, SessionStream,
};
use oteryn_dev_client::{EntityKind, SessionEvent};
use oteryn_protocol_oteryn::capability_tables::CAPABILITY_WORLD_SPATIAL_FIELDS;
use oteryn_protocol_oteryn::chat::{
    CAPABILITY_CHAT_V1, ChatDisposition, ChatIntent, ChatLine, ChatSpeaker, ChatSpeechMode,
};
use oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1;
use oteryn_protocol_oteryn::logout::CAPABILITY_LOGOUT_V1;
use oteryn_protocol_oteryn::player_typing::{
    CAPABILITY_PLAYER_TYPING_V1, COMMAND_TYPE_PLAYER_TYPING, TypingUpdate, encode_intent,
};
use oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1;
use oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1;
use oteryn_protocol_oteryn::world_object::CAPABILITY_ITEM_USE_V1;
use oteryn_protocol_oteryn::world_spatial_entities::{
    CAPABILITY_WORLD_SPATIAL_ENTITIES, EntityRef,
};
use std::num::NonZeroU64;

const CAPABILITIES: &[u32] = &[
    CAPABILITY_ITEM_VIEW_MOVE_V1,
    CAPABILITY_WORLD_SPATIAL_ENTITIES,
    CAPABILITY_CHAT_V1,
    CAPABILITY_WORLD_INTERACTION_V1,
    CAPABILITY_ITEM_USE_V1,
    CAPABILITY_WORLD_MAP_VIEW_V1,
    CAPABILITY_LOGOUT_V1,
    CAPABILITY_WORLD_SPATIAL_FIELDS,
    CAPABILITY_PLAYER_TYPING_V1,
];
const SENDER: usize = 1;
const OBSERVER: usize = 0;
const BEFORE_RELOG: [bool; 3] = [true, false, true];
// Ask for an explicit ON publication first. An unsolicited OFF on relog would
// otherwise look identical to the first command on the observer's stream.
const AFTER_RELOG: [bool; 4] = [true, false, true, false];
const CHAT_MARKER: &str = "S19 observer relog";
const OFFLINE_MARKER: &str = "S19 observer released";
const WIRE_DEADLINE: Duration = Duration::from_secs(5);
const ADMISSION_DEADLINE: Duration = Duration::from_secs(20);
const ACTIVE_SESSION: i16 = 2;
const TERMINAL_SESSION: i16 = 3;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(Duration::from_secs(60), verdict::observe(journey(clients))).await;
    let (status, detail) = match result {
        Ok(Ok(())) => ("PASS", "exact-typing-transitions-on-two-clients-and-clean-relog".to_owned()),
        Ok(Err(error)) => ("FAIL", compact(&error.to_string())),
        Err(_) => ("FAIL", "step=journey-observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=S19.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn compact(value: &str) -> String {
    let token: String = value.split_whitespace().collect::<Vec<_>>().join("-").chars().take(300).collect();
    if token.is_empty() { "unknown".to_owned() } else { token }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Speaker {
    entity: EntityRef,
    name: String,
}

impl Speaker {
    fn from_admission(client: &Session<impl SessionStream>, name: String) -> TestResult<Self> {
        let entities = client.world_entities().ok_or("S19 missing entity snapshot")?;
        let own = entities.iter().find(|entry| {
            entry.kind == EntityKind::Player && &entry.entity.identity == entities.own_identity()
        }).ok_or("S19 missing sender's own player")?;
        Ok(Self { entity: own.entity, name })
    }

    fn on_wire(&self) -> TestResult<ChatSpeaker> {
        Ok(ChatSpeaker {
            identity: self.entity.identity,
            generation: NonZeroU64::new(self.entity.generation).ok_or("S19 sender generation is zero")?,
        })
    }

    fn visible_to(&self, observer: &Session<impl SessionStream>) -> TestResult {
        let entities = observer.world_entities().ok_or("S19 missing observer entity snapshot")?;
        let mut matching = entities.others().filter(|entry| {
            entry.entity == self.entity && entry.kind == EntityKind::Player
        });
        if matching.next().is_none() || matching.next().is_some() {
            return Err(format!("S19 observer expected one visible player {:?}", self.entity).into());
        }
        Ok(())
    }
}

fn judge(update: &TypingUpdate, expected: Option<ChatSpeaker>, typing: bool) -> TestResult {
    if Some(update.speaker) != expected || update.typing != typing {
        return Err(format!("S19 typing={typing} from {expected:?}, received {update:?}").into());
    }
    Ok(())
}

#[derive(Default)]
struct TypingProof {
    panel: PlayerTypingPanel,
    revision: u64,
    sequence: u64,
}

impl TypingProof {
    fn transition(
        &mut self,
        delta: AppliedDelta<TypingUpdate>,
        speaker: ChatSpeaker,
        typing: bool,
    ) -> TestResult {
        judge(&delta.value, Some(speaker), typing)?;
        if delta.base_revision.checked_add(1) != Some(delta.new_revision)
            || delta.new_revision <= self.revision
            || delta.server_sequence <= self.sequence
        {
            return Err(format!(
                "S19 nonconsecutive typing revision or repeated sequence: {delta:?}"
            )
            .into());
        }
        protocol::reduce(&mut self.panel, delta.value);
        let indicator = TypingIndicator {
            identity: speaker.identity,
            generation: speaker.generation,
        };
        let expected: &[TypingIndicator] = if typing {
            std::slice::from_ref(&indicator)
        } else {
            &[]
        };
        if self.panel.indicators != expected {
            return Err("S19 incorrect native typing indicator".into());
        }
        self.revision = delta.new_revision;
        self.sequence = delta.server_sequence;
        Ok(())
    }

    async fn wait_for(
        &mut self,
        client: &mut Session<impl SessionStream>,
        speaker: ChatSpeaker,
        typing: bool,
        after_sequence: u64,
    ) -> TestResult {
        let delta = tokio::time::timeout(WIRE_DEADLINE, async {
            loop {
                let mut typing_deltas = client
                    .wait_for_events(WIRE_DEADLINE)
                    .await?
                    .into_iter()
                    .filter_map(typing_delta);
                if let Some(delta) = typing_deltas.next() {
                    if typing_deltas.next().is_some() {
                        return Err("S19 received multiple typing deltas for one command".into());
                    }
                    return Ok::<_, Box<dyn std::error::Error>>(delta);
                }
            }
        })
        .await
        .map_err(|_| format!("S19 missing typing={typing} from {speaker:?}"))??;
        self.transition_after(delta, speaker, typing, after_sequence)
    }

    fn transition_after(
        &mut self,
        delta: AppliedDelta<TypingUpdate>,
        speaker: ChatSpeaker,
        typing: bool,
        after_sequence: u64,
    ) -> TestResult {
        if delta.server_sequence <= after_sequence {
            return Err(format!(
                "S19 typing at sequence {} preceded its receipt or observer fence {after_sequence}",
                delta.server_sequence,
            )
            .into());
        }
        self.transition(delta, speaker, typing)
    }
}

fn typing_delta(event: SessionEvent) -> Option<AppliedDelta<TypingUpdate>> {
    match event {
        SessionEvent::PlayerTyping(delta) => Some(delta),
        _ => None,
    }
}

async fn set_typing(
    client: &mut Session<impl SessionStream>,
    typing: bool,
) -> TestResult<GatedCommandResult> {
    let command_id = client.next_command_id();
    let sequence = client.last_server_sequence();
    let reply = client
        .gated_command(
            CAPABILITY_PLAYER_TYPING_V1,
            COMMAND_TYPE_PLAYER_TYPING,
            &encode_intent(typing),
        )
        .await?;
    if reply.command_id != command_id
        || reply.server_sequence <= sequence
        || reply.status != CommandStatus::Accepted
        || !reply.payload.is_empty()
    {
        return Err(format!(
            "S19 typing={typing} for command {command_id} after {sequence}: {reply:?}"
        )
        .into());
    }
    Ok(reply)
}

async fn say_marker(client: &mut Session<impl SessionStream>, marker: &str) -> TestResult {
    let reply = client.chat(&ChatIntent::Say { mode: ChatSpeechMode::Say, text: marker.into() }).await?;
    if reply.status != CommandStatus::Accepted || reply.disposition != ChatDisposition::Ok {
        return Err(format!("S19 relog marker refused: {reply:?}").into());
    }
    Ok(())
}

/// Inspect every event until the local chat line that follows typing in the server's CHAT refresh.
fn clean_through_marker(
    events: &mut impl Iterator<Item = SessionEvent>, expected: &Speaker, marker: &str,
) -> TestResult<bool> {
    let speaker = expected.on_wire()?;
    for event in events {
        match event {
            SessionEvent::PlayerTyping(delta) => {
                return Err(format!("S19 stale typing before the relog marker: {:?}", delta.value).into());
            }
            SessionEvent::ChatLine(line) => {
                let ChatLine::Local { speaker: actual, speaker_name, text, .. } = line.value else {
                    continue;
                };
                if text != marker {
                    continue;
                }
                if actual != speaker || speaker_name != expected.name {
                    return Err(format!("S19 marker named {actual:?} {speaker_name:?}, expected {expected:?}").into());
                }
                return Ok(true);
            }
            _ => {}
        }
    }
    Ok(false)
}

async fn connect(clients: &SeamClients<'_>) -> TestResult<RecordingWire> {
    let connector = connector(clients.certificate, &EXACT)?;
    let server_name = ServerName::try_from("localhost")?;
    let tls = tokio::time::timeout(ADMISSION_DEADLINE, async {
        let tcp = TcpStream::connect(clients.address).await?;
        connector.connect(server_name, tcp).await
    })
    .await??;
    if tls.get_ref().1.alpn_protocol() != EXACT.alpn {
        return Err("S19 admission ALPN mismatch".into());
    }
    Ok(RecordingWire {
        tls,
        received: ObservedWire::default(),
    })
}

async fn admit<'a>(
    wire: &'a mut RecordingWire,
    clients: &SeamClients<'_>,
    tag: u8,
    index: usize,
) -> TestResult<Session<&'a mut RecordingWire>> {
    let security_generation =
        platform_generation(clients.descriptor, &clients.accounts[index]).await?;
    let (nonce, attempt) = fresh_grant_material(tag)?;
    let token = sign_grant(
        &Grant {
            signing: clients.signing,
            key_id: clients.key_id,
            account_id: &clients.accounts[index],
            character_id: clients.characters[index],
            world_id: clients.world,
            channel_id: clients.channel,
            security_generation,
            scope_generation: clients.scope_generation,
            nonce,
            attempt,
        },
        now_seconds()?,
    );
    let client = Session::admit(
        wire,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: CharacterId::decode(&clients.characters[index])?,
            admission_material: token.as_bytes(),
            client_build_id: "oteryn-dev-client/s19-qualification",
            supported_capabilities: CAPABILITIES,
            deadline: ADMISSION_DEADLINE,
        },
    )
    .await
    .map_err(|error| format!("S19 admission tag={tag:#x} fixture={index}: {error:?}"))?;
    if client.selected_capabilities() != CAPABILITIES {
        return Err(format!(
            "S19 selected capabilities {:?}, expected {CAPABILITIES:?}",
            client.selected_capabilities()
        )
        .into());
    }
    verdict::Harness::global().progress("admission");
    Ok(client)
}

async fn logout(
    mut client: Session<&mut RecordingWire>,
    received: &ObservedWire,
    database: &mut sqlx::PgConnection,
    character: [u8; 16],
) -> TestResult<(usize, u64, u64)> {
    let offset = received.lock().map_err(|_| "S19 capture lock")?.len();
    let command_id = client.next_command_id();
    let session = *client.join_snapshot().game_session_id.as_bytes();
    let (state, active_lease, exact_guards) = read_lease(database, session, character).await?;
    if state != ACTIVE_SESSION || !exact_guards {
        return Err("S19 logout did not start with an active, held lease".into());
    }
    let outcome = client.logout().await?;
    if outcome.result != Some(LogoutResult::Accepted) {
        return Err(format!("S19 logout refused: {outcome:?}").into());
    }
    // Keep the independent lease read immediately after Accepted, before any log I/O.
    let (state, lease, released) = read_lease(database, session, character).await?;
    if state != TERMINAL_SESSION || lease != active_lease || !released {
        return Err(format!(
            "S19 logout accepted before release: state={state} lease={lease} released={released}"
        )
        .into());
    }
    if std::env::var_os("OTERYN_QUALIFICATION_CLOCK_FILE").is_some() {
        let trace_log = required("NODE_BOOT_QUALIFICATION_LOG")?;
        let trace = std::fs::read_to_string(trace_log)?;
        let witness = logout_release_witness(
            &trace,
            &uuid_text(&session),
            outcome.command_id,
            outcome.result_server_sequence,
        )?;
        println!("{witness}");
    }
    if client
        .take_events()
        .into_iter()
        .any(|event| typing_delta(event).is_some())
    {
        return Err("S19 unexpected typing delta at logout".into());
    }
    Ok((offset, command_id, lease))
}

fn logout_release_witness<'a>(
    log: &'a str,
    session: &str,
    command_id: u64,
    result_server_sequence: u64,
) -> TestResult<&'a str> {
    let mut witnesses = log.lines().filter(|line| {
        log_field(line, "event") == Some("qualification_logout_release")
            && log_field(line, "session") == Some(session)
            && log_field(line, "command_id").and_then(|value| value.parse().ok()) == Some(command_id)
    });
    let witness = witnesses.next().ok_or_else(|| {
        format!("S19 missing logout release witness for session {session} command {command_id}")
    })?;
    if witnesses.next().is_some() {
        return Err(format!(
            "S19 duplicate logout release witness for session {session} command {command_id}"
        )
        .into());
    }
    let witnessed_sequence = log_field(witness, "result_server_sequence")
        .ok_or("S19 logout release witness missing result_server_sequence")?
        .parse::<u64>()?;
    if witnessed_sequence != result_server_sequence {
        return Err(format!(
            "S19 logout release witness sequence {witnessed_sequence} differs from Accepted sequence {result_server_sequence} for session {session} command {command_id}"
        )
        .into());
    }
    log_field(witness, "release_committed_ns")
        .ok_or("S19 logout release witness missing release_committed_ns")?
        .parse::<i128>()?;
    Ok(witness)
}

fn log_field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    line.split_whitespace()
        .filter_map(|field| field.split_once('='))
        .find_map(|(name, value)| (name == key).then_some(value))
}

async fn drain_closed(
    wire: &mut RecordingWire,
    offset: usize,
    command_id: u64,
) -> TestResult<Vec<u8>> {
    use tokio::io::AsyncReadExt;

    let bytes = std::mem::take(&mut *wire.received.lock().map_err(|_| "S19 capture lock")?);
    // Re-read the frames consumed by Session::logout, then continue reading the
    // same live TLS stream. An empty in-memory capture alone cannot prove EOF.
    let prefix = bytes.get(offset..).ok_or("S19 logout tail offset")?;
    let mut tail = prefix.chain(wire);
    // S19 selects no capacity sidecar, so the capacity check observes nothing.
    let mut capacity = CapacityAssertions::new(
        CAPABILITIES,
        oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity {
            capacity: 0,
            free: 0,
        },
        0,
        0,
    )?;
    drain_through_logout(&mut tail, command_id, &[], &mut capacity, None).await?;
    require_logout_eof(&mut tail).await?;
    Ok(bytes)
}

async fn read_lease(
    database: &mut sqlx::PgConnection,
    session: [u8; 16],
    character: [u8; 16],
) -> TestResult<(i16, u64, bool)> {
    let (state, lease, guards): (i16, String, bool) = sqlx::query_as(
        "SELECT s.session_state, s.character_lease_generation::text, \
                CASE s.session_state \
                  WHEN 2 THEN s.current_transport_ref IS NOT NULL \
                    AND c.holder_game_session_id IS NOT DISTINCT FROM s.game_session_id \
                    AND a.holder_game_session_id IS NOT DISTINCT FROM s.game_session_id \
                    AND a.presence_character_id IS NOT DISTINCT FROM s.character_id \
                    AND c.lease_generation = s.character_lease_generation \
                  WHEN 3 THEN s.current_transport_ref IS NULL \
                    AND c.holder_game_session_id IS NULL AND a.holder_game_session_id IS NULL \
                    AND a.presence_character_id IS NULL \
                  ELSE false \
                END \
         FROM game_durability_reconnect_sessions s \
         JOIN game_durability_admission_character_guards c USING (character_id, account_id, world_id) \
         JOIN game_durability_admission_account_guards a USING (account_id) \
         WHERE s.game_session_id=encode($1,'hex')::uuid AND s.character_id=encode($2,'hex')::uuid",
    ).bind(session.as_slice()).bind(character.as_slice()).fetch_one(database).await?;
    Ok((state, lease.parse()?, guards))
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    full_row_s04a::gather_pair_at_town(clients, "S19").await?;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    // Bind the actor from the join to its durable name via the ordinary CHAT
    // line. Typing delivery needs only the base spatial projection.
    let sender_name: String = sqlx::query_scalar(
        "SELECT name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    ).bind(clients.characters[SENDER].as_slice()).fetch_one(&mut database).await?;
    let mut sender_wire = connect(clients).await?;
    let sender_bytes = Arc::clone(&sender_wire.received);
    let mut sender = admit(&mut sender_wire, clients, 0xc1, SENDER).await?;
    let expected = Speaker::from_admission(&sender, sender_name)?;
    let speaker = expected.on_wire()?;
    let mut observer_wire = connect(clients).await?;
    let observer_bytes = Arc::clone(&observer_wire.received);
    let mut observer = admit(&mut observer_wire, clients, 0xc2, OBSERVER).await?;
    expected.visible_to(&observer)?;
    say_marker(&mut sender, CHAT_MARKER).await?;
    wait_through_marker(&mut observer, &expected, CHAT_MARKER).await?;
    let old_session = *observer.join_snapshot().game_session_id.as_bytes();
    let mut sent = TypingProof::default();
    let mut seen = TypingProof::default();
    for typing in BEFORE_RELOG {
        typing_round(
            &mut sender,
            &mut observer,
            &mut sent,
            &mut seen,
            speaker,
            typing,
        )
        .await?;
    }
    let character = clients.characters[OBSERVER];
    let (offset, command, old_lease) =
        logout(observer, &observer_bytes, &mut database, character).await?;
    let before = drain_closed(&mut observer_wire, offset, command).await?;
    // The remaining sender must still be able to process a command and an
    // egress refresh while the observer is offline. This crosses any pending
    // visibility work before the next foreground admission takes its turn.
    say_marker(&mut sender, OFFLINE_MARKER).await?;
    wait_through_marker(&mut sender, &expected, OFFLINE_MARKER).await?;
    let mut relog_wire = connect(clients).await?;
    let relog_bytes = Arc::clone(&relog_wire.received);
    let mut observer = admit(&mut relog_wire, clients, 0xc3, OBSERVER).await?;
    let new_session = *observer.join_snapshot().game_session_id.as_bytes();
    let (new_state, new_lease, held) = read_lease(&mut database, new_session, character).await?;
    if new_state != ACTIVE_SESSION || !held || new_session == old_session || new_lease <= old_lease
    {
        return Err(
            "S19 relog did not replace the terminal observer session with a newer active lease"
                .into(),
        );
    }
    expected.visible_to(&observer)?;

    say_marker(&mut sender, CHAT_MARKER).await?;
    wait_through_marker(&mut observer, &expected, CHAT_MARKER).await?;

    let mut seen_after = TypingProof::default();
    for typing in AFTER_RELOG {
        typing_round(
            &mut sender,
            &mut observer,
            &mut sent,
            &mut seen_after,
            speaker,
            typing,
        )
        .await?;
    }

    let (offset, command, _) = logout(observer, &relog_bytes, &mut database, character).await?;
    let after = drain_closed(&mut relog_wire, offset, command).await?;
    let (offset, command, _) = logout(
        sender,
        &sender_bytes,
        &mut database,
        clients.characters[SENDER],
    )
    .await?;
    let sender = drain_closed(&mut sender_wire, offset, command).await?;
    replay::capture(clients, &expected, [sender, before, after])
}

async fn wait_through_marker(
    observer: &mut Session<impl SessionStream>,
    expected: &Speaker,
    marker: &str,
) -> TestResult {
    tokio::time::timeout(WIRE_DEADLINE, async {
        loop {
            let mut events = observer.wait_for_events(WIRE_DEADLINE).await?.into_iter();
            if clean_through_marker(&mut events, expected, marker)? {
                if events.filter_map(typing_delta).next().is_some() {
                    return Err("S19 unexpected typing immediately after the chat marker".into());
                }
                return Ok(());
            }
        }
    })
    .await
    .map_err(|_| "S19 missing observer chat marker")?
}

async fn typing_round(
    sender: &mut Session<impl SessionStream>,
    observer: &mut Session<impl SessionStream>,
    sent: &mut TypingProof,
    seen: &mut TypingProof,
    speaker: ChatSpeaker,
    typing: bool,
) -> TestResult {
    // Read queued TLS frames before sending each command, including frames
    // delivered separately from the marker or preceding transition.
    observer.service_liveness(Duration::from_millis(25)).await?;
    reject_pre_command_typing(observer.take_events(), speaker, sender.next_command_id())?;
    let observer_sequence = observer.last_server_sequence();
    let receipt = set_typing(sender, typing).await?;
    // Begin reading the expected observer transition only after Accepted.
    // Each sequence watermark belongs to its own connection.
    sent.wait_for(sender, speaker, typing, receipt.server_sequence)
        .await?;
    seen.wait_for(observer, speaker, typing, observer_sequence)
        .await
        .map_err(|error| {
            format!(
                "S19 observer delivery for sender command {} at sequence {}: {error}",
                receipt.command_id, receipt.server_sequence,
            )
            .into()
        })
}

fn reject_pre_command_typing(
    events: impl IntoIterator<Item = SessionEvent>,
    speaker: ChatSpeaker,
    command_id: u64,
) -> TestResult {
    if let Some(delta) = events
        .into_iter()
        .filter_map(typing_delta)
        .find(|delta| delta.value.speaker == speaker)
    {
        return Err(format!(
            "S19 unsolicited typing={} at observer sequence {} before sender command {command_id}",
            delta.value.typing, delta.server_sequence,
        )
        .into());
    }
    Ok(())
}

#[path = "full_row_s19_replay.rs"]
mod replay;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logout_release_requires_the_exact_session_command_and_result() -> TestResult {
        let line = "event=qualification_logout_release session=observer command_id=1 release_committed_ns=0 result_server_sequence=6";
        assert_eq!(logout_release_witness(line, "observer", 1, 6)?, line);
        assert!(logout_release_witness(line, "sender", 1, 6).is_err());
        assert!(logout_release_witness(line, "observer", 2, 6).is_err());
        assert!(logout_release_witness(line, "observer", 1, 7).is_err());
        assert!(logout_release_witness(&format!("{line}\n{line}"), "observer", 1, 6).is_err());
        assert!(
            logout_release_witness(
                &line.replace("release_committed_ns=0", "release_committed_ns=invalid"),
                "observer",
                1,
                6,
            )
            .is_err()
        );
        Ok(())
    }

    fn update(typing: bool) -> TypingUpdate {
        TypingUpdate { speaker: ChatSpeaker { identity: [3; 16], generation: NonZeroU64::MIN }, typing }
    }

    #[test]
    fn typing_update_must_name_own_actor_and_requested_state() {
        let expected = update(true).speaker;
        assert!(judge(&update(true), Some(expected), true).is_ok());
        assert!(judge(&update(true), Some(ChatSpeaker { identity: [4; 16], ..expected }), true).is_err());
        assert!(judge(&update(true), Some(ChatSpeaker { generation: NonZeroU64::MAX, ..expected }), true).is_err());
        assert!(judge(&update(true), None, true).is_err());
        assert!(judge(&update(false), Some(expected), true).is_err());
    }

    #[test]
    fn stale_relog_off_and_echo_at_or_before_the_receipt_fail() {
        let mut proof = TypingProof::default();
        let delta = AppliedDelta {
            server_sequence: 12,
            base_revision: 2,
            new_revision: 3,
            value: update(true),
        };
        let speaker = delta.value.speaker;
        let first = AFTER_RELOG[0];
        let unsolicited = AppliedDelta {
            value: update(false),
            ..delta.clone()
        };
        assert!(
            proof
                .transition_after(unsolicited, speaker, first, 11)
                .is_err()
        );
        assert!(
            proof
                .transition_after(delta.clone(), speaker, first, 12)
                .is_err()
        );
        assert!(
            proof
                .transition_after(delta.clone(), speaker, first, 13)
                .is_err()
        );
        assert!(proof.transition_after(delta, speaker, first, 11).is_ok());
    }

    #[test]
    fn unsolicited_typing_on_before_the_command_is_rejected() -> TestResult {
        let value = update(true);
        let speaker = value.speaker;
        let delta = AppliedDelta {
            server_sequence: 12,
            base_revision: 2,
            new_revision: 3,
            value,
        };
        reject_pre_command_typing([], speaker, 7)?;
        let error = reject_pre_command_typing([SessionEvent::PlayerTyping(delta)], speaker, 7)
            .err()
            .ok_or("unsolicited typing satisfied the pre-command check")?;
        assert_eq!(
            error.to_string(),
            "S19 unsolicited typing=true at observer sequence 12 before sender command 7"
        );
        Ok(())
    }

    #[test]
    fn compact_is_one_token() {
        assert!(!compact("a b\nc").contains(char::is_whitespace));
        assert_eq!(compact("  "), "unknown");
    }
}
