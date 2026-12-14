//! S19: the sender and a nearby observer receive each exact typing transition.
//! Typing is transient. A fresh observer must see no old indicator and still receive updates.
use super::harness_support::{ObservedWire, RecordingWire, drain_through_logout, exact_visible_actor};
use super::*;
use oteryn_dev_client::client_runtime::player_typing::{PlayerTypingCommand, PlayerTypingOrigin, send};
use oteryn_dev_client::client_ui::player_typing::{PlayerTypingPanel, TypingIndicator, protocol};
use oteryn_dev_client::native_session::{AppliedDelta, Session, SessionStream};
use oteryn_dev_client::{EntityKind, SessionEvent};
use oteryn_protocol_oteryn::capability_tables::CAPABILITY_WORLD_SPATIAL_FIELDS;
use oteryn_protocol_oteryn::chat::{CAPABILITY_CHAT_V1, ChatDisposition, ChatIntent, ChatLine, ChatSpeaker, ChatSpeechMode};
use oteryn_protocol_oteryn::entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2;
use oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1;
use oteryn_protocol_oteryn::logout::CAPABILITY_LOGOUT_V1;
use oteryn_protocol_oteryn::player_typing::{CAPABILITY_PLAYER_TYPING_V1, TypingUpdate};
use oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1;
use oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1;
use oteryn_protocol_oteryn::world_object::CAPABILITY_ITEM_USE_V1;
use oteryn_protocol_oteryn::world_spatial_entities::{CAPABILITY_WORLD_SPATIAL_ENTITIES, EntityRef};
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
    CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
];
const SENDER: usize = 1;
const OBSERVER: usize = 0;
const BEFORE_RELOG: [bool; 3] = [true, false, true];
const AFTER_RELOG: [bool; 3] = [false, true, false];
const CHAT_MARKER: &str = "S19 observer relog";
const WIRE_DEADLINE: Duration = Duration::from_secs(5);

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
    fn from_admission(client: &Session<impl SessionStream>) -> TestResult<Self> {
        let entities = client.world_entities().ok_or("S19 missing entity snapshot")?;
        let own = entities.iter().find(|entry| {
            entry.kind == EntityKind::Player && &entry.entity.identity == entities.own_identity()
        }).ok_or("S19 missing sender's own player")?;
        let name = own.display_name.as_ref().ok_or("S19 missing sender name")?.as_str()
            .map_err(|error| format!("S19 invalid sender name: {error:?}"))?.to_owned();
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
        exact_visible_actor(entities.others(), self.entity, EntityKind::Player, &self.name)?;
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
    fn transition(&mut self, delta: AppliedDelta<TypingUpdate>, speaker: ChatSpeaker, typing: bool) -> TestResult {
        judge(&delta.value, Some(speaker), typing)?;
        if delta.base_revision.checked_add(1) != Some(delta.new_revision)
            || delta.new_revision <= self.revision || delta.server_sequence <= self.sequence
        {
            return Err(format!("S19 nonconsecutive typing revision or repeated sequence: {delta:?}").into());
        }
        protocol::reduce(&mut self.panel, delta.value);
        let indicator = TypingIndicator { identity: speaker.identity, generation: speaker.generation };
        let expected: &[TypingIndicator] = if typing { std::slice::from_ref(&indicator) } else { &[] };
        if self.panel.indicators != expected {
            return Err("S19 incorrect native typing indicator".into());
        }
        self.revision = delta.new_revision;
        self.sequence = delta.server_sequence;
        Ok(())
    }

    async fn wait_for(
        &mut self, client: &mut Session<impl SessionStream>, speaker: ChatSpeaker, typing: bool,
    ) -> TestResult {
        let delta = tokio::time::timeout(WIRE_DEADLINE, async {
            loop {
                let mut typing_deltas = client.wait_for_events(WIRE_DEADLINE).await?
                    .into_iter().filter_map(typing_delta);
                if let Some(delta) = typing_deltas.next() {
                    if typing_deltas.next().is_some() {
                        return Err("S19 received multiple typing deltas for one command".into());
                    }
                    return Ok::<_, Box<dyn std::error::Error>>(delta);
                }
            }
        }).await.map_err(|_| format!("S19 missing typing={typing} from {speaker:?}"))??;
        self.transition(delta, speaker, typing)
    }
}

fn typing_delta(event: SessionEvent) -> Option<AppliedDelta<TypingUpdate>> {
    match event {
        SessionEvent::PlayerTyping(delta) => Some(delta),
        _ => None,
    }
}

async fn set_typing(client: &mut Session<impl SessionStream>, typing: bool) -> TestResult {
    let reply = send(client, &PlayerTypingCommand { typing, origin: PlayerTypingOrigin::Manual }).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("S19 typing={typing} returned {:?}", reply.status).into());
    }
    Ok(())
}

async fn say_marker(client: &mut Session<impl SessionStream>) -> TestResult {
    let reply = client.chat(&ChatIntent::Say { mode: ChatSpeechMode::Say, text: CHAT_MARKER.into() }).await?;
    if reply.status != CommandStatus::Accepted || reply.disposition != ChatDisposition::Ok {
        return Err(format!("S19 relog marker refused: {reply:?}").into());
    }
    Ok(())
}

/// Inspect every event until the local chat line that follows typing in the server's CHAT refresh.
fn clean_through_marker(events: &mut impl Iterator<Item = SessionEvent>, speaker: ChatSpeaker) -> TestResult<bool> {
    for event in events {
        match event {
            SessionEvent::PlayerTyping(delta) => {
                return Err(format!("S19 stale typing before the relog marker: {:?}", delta.value).into());
            }
            SessionEvent::ChatLine(line) if matches!(&line.value, ChatLine::Local { speaker: actual, text, .. }
                if *actual == speaker && text == CHAT_MARKER) => return Ok(true),
            _ => {}
        }
    }
    Ok(false)
}

async fn open(clients: &SeamClients<'_>, tag: u8, index: usize) -> TestResult<(Session<RecordingWire>, ObservedWire)> {
    let wire = ObservedWire::default();
    let client = client_row_i12::connect_for_capture(clients, tag, index, CAPABILITIES, |tls| RecordingWire {
        tls,
        received: Arc::clone(&wire),
    }).await?;
    if client.selected_capabilities() != CAPABILITIES {
        return Err(format!("S19 selected capabilities {:?}, expected {CAPABILITIES:?}", client.selected_capabilities()).into());
    }
    Ok((client, wire))
}

async fn logout(mut client: Session<RecordingWire>, wire: ObservedWire) -> TestResult<Vec<u8>> {
    let offset = wire.lock().map_err(|_| "S19 capture lock")?.len();
    let command_id = client.next_command_id();
    // The native client sends exactly one LOGOUT. Verify the raw frames it consumed as well.
    let outcome = client.logout().await?;
    if outcome.result != Some(LogoutResult::Accepted) {
        return Err(format!("S19 logout refused: {outcome:?}").into());
    }
    let bytes = std::mem::take(&mut *wire.lock().map_err(|_| "S19 capture lock")?);
    let mut tail = bytes.get(offset..).ok_or("S19 logout tail offset")?;
    drain_through_logout(&mut tail, command_id, &[]).await?;
    if !tail.is_empty() || client.take_events().into_iter().filter_map(typing_delta).next().is_some() {
        return Err("S19 unexpected trailing data or typing delta at logout".into());
    }
    Ok(bytes)
}

async fn read_lease(clients: &SeamClients<'_>, session: [u8; 16]) -> TestResult<(i16, i64)> {
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_as(
        "SELECT session_state, character_lease_generation::bigint FROM game_durability_reconnect_sessions \
         WHERE game_session_id=encode($1,'hex')::uuid AND character_id=encode($2,'hex')::uuid",
    ).bind(session.as_slice()).bind(clients.characters[OBSERVER].as_slice()).fetch_one(&mut connection).await?)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let (mut sender, sender_wire) = open(clients, 0xc1, SENDER).await?;
    let expected = Speaker::from_admission(&sender)?;
    let speaker = expected.on_wire()?;
    let (mut observer, observer_wire) = open(clients, 0xc2, OBSERVER).await?;
    expected.visible_to(&observer)?;
    let old_session = *observer.join_snapshot().game_session_id.as_bytes();
    let mut sent = TypingProof::default();
    let mut seen = TypingProof::default();
    for typing in BEFORE_RELOG {
        set_typing(&mut sender, typing).await?;
        sent.wait_for(&mut sender, speaker, typing).await?;
        seen.wait_for(&mut observer, speaker, typing).await?;
    }
    let before = logout(observer, observer_wire).await?;
    let (mut observer, relog_wire) = open(clients, 0xc3, OBSERVER).await?;
    let new_session = *observer.join_snapshot().game_session_id.as_bytes();
    let (old_state, old_lease) = read_lease(clients, old_session).await?;
    let (new_state, new_lease) = read_lease(clients, new_session).await?;
    if old_state != 3 || new_state != 2 || new_session == old_session || new_lease <= old_lease {
        return Err("S19 relog did not replace the terminal observer session with a newer active lease".into());
    }
    expected.visible_to(&observer)?;

    say_marker(&mut sender).await?;
    tokio::time::timeout(WIRE_DEADLINE, async {
        loop {
            let mut events = observer.wait_for_events(WIRE_DEADLINE).await?.into_iter();
            if clean_through_marker(&mut events, speaker)? {
                if events.filter_map(typing_delta).next().is_some() {
                    return Err("S19 unexpected typing immediately after the relog marker".into());
                }
                return Ok::<_, Box<dyn std::error::Error>>(());
            }
        }
    }).await.map_err(|_| "S19 missing observer relog chat marker")??;

    let mut seen_after = TypingProof::default();
    for typing in AFTER_RELOG {
        set_typing(&mut sender, typing).await?;
        sent.wait_for(&mut sender, speaker, typing).await?;
        seen_after.wait_for(&mut observer, speaker, typing).await?;
    }

    let after = logout(observer, relog_wire).await?;
    let sender = logout(sender, sender_wire).await?;
    replay::capture(clients, &expected, [sender, before, after])
}

#[path = "full_row_s19_replay.rs"]
mod replay;

#[cfg(test)]
mod tests {
    use super::*;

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
    fn compact_is_one_token() {
        assert!(!compact("a b\nc").contains(char::is_whitespace));
        assert_eq!(compact("  "), "unknown");
    }
}
