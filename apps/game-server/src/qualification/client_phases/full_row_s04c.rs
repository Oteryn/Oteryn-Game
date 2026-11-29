use super::*;
#[path = "s04c_rate.rs"]
pub(super) mod rate;
use oteryn_dev_client::{ChatDisposition, ChatIntent, ChatLine, ChatRoom, DevClientSession};
use rate::{GateCapture, RateOracle};

const ROOMS: [ChatRoom; 4] = [
    ChatRoom::World,
    ChatRoom::English,
    ChatRoom::Help,
    ChatRoom::Advertising,
];

pub(super) async fn connect_speaker(
    clients: &SeamClients<'_>,
    row: &str,
    tag: u8,
    index: usize,
    capture: Option<oteryn_dev_client::WireCapture>,
) -> TestResult<DevClientSession> {
    const LEVEL: u32 = 100;
    let mut client = connect_character(clients, tag, index).await?;
    let old_session = client.join_snapshot().game_session_id;
    evidence(&format!(
        "FIXTURE row={row} character={} profile=sorcerer level={LEVEL}",
        uuid_text(&clients.characters[index])
    ));
    request_fixture_control(
        uuid_text(old_session.as_bytes()),
        "--profile",
        "sorcerer".to_owned(),
    )
    .await?;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    drop(client);

    let client = connect_character_recording(clients, tag, index, capture).await?;
    if client.join_snapshot().game_session_id == old_session {
        return Err("speaker fixture reused its original game session".into());
    }
    use sqlx::Connection;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let level: i64 = sqlx::query_scalar(
        "SELECT level::bigint FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(clients.characters[index].as_slice())
    .fetch_one(&mut database)
    .await?;
    let (max_health, max_mana, _) = oteryn_gameplay_characters::vitals::maxima(
        "sorcerer",
        LEVEL,
        oteryn_protocol_oteryn::actor_spell::MAX_VITAL_POOL,
        oteryn_protocol_oteryn::actor_spell::MAX_SOUL,
    )
    .ok_or("speaker fixture source vitals are missing")?;
    if level != i64::from(LEVEL)
        || !client
            .actor_vitals()
            .is_some_and(|vitals| vitals.max_health == max_health && vitals.max_mana == max_mana)
    {
        return Err(format!(
            "speaker fixture expected level {LEVEL} and maxima {max_health}/{max_mana}, observed level {level:?} and {:?}",
            client.actor_vitals()
        ).into());
    }
    Ok(client)
}

use oteryn_dev_client::native_session::{
    ChatOutcome, CommandStatus, Session, SessionEvent, WorldEntities,
};

#[derive(Clone, Copy)]
pub(super) enum Action {
    Open(ChatRoom),
    Close(ChatRoom),
    Speak(ChatRoom, &'static str, ChatDisposition, u32),
    Burst(&'static str),
}

impl Action {
    pub(super) fn intent(self) -> ChatIntent {
        match self {
            Self::Open(room) => ChatIntent::OpenRoom(room),
            Self::Close(room) => ChatIntent::CloseRoom(room),
            Self::Burst(text) => ChatIntent::Room {
                room: ChatRoom::World,
                text: text.into(),
            },
            Self::Speak(room, text, ..) => ChatIntent::Room {
                room,
                text: text.into(),
            },
        }
    }

    pub(super) fn validate(
        self,
        reply: &ChatOutcome,
        now: Option<u64>,
        rates: &mut RateOracle,
    ) -> TestResult<Self> {
        let (disposition, wait) = rates.expects(self, now)?;
        if let Self::Speak(_, _, expected, _) = self
            && expected != disposition
        {
            return Err(format!("S04c {:?}: reference gate expected {disposition:?} instead of required {expected:?}; observed {reply:?}", self.intent()).into());
        }
        if (reply.status, reply.disposition, reply.wait_seconds)
            != (CommandStatus::Accepted, disposition, wait)
        {
            return Err(format!(
                "S04c {:?}: expected {disposition:?}/{wait}, observed {reply:?}",
                self.intent()
            )
            .into());
        }
        Ok(match self {
            Self::Speak(room, text, ..) => Self::Speak(room, text, disposition, wait),
            Self::Burst(text) => Self::Speak(ChatRoom::World, text, disposition, wait),
            _ => self,
        })
    }

    pub(super) fn speaks(self) -> bool {
        matches!(self, Self::Speak(..) | Self::Burst(_))
    }
}

use Action::{Burst, Close, Open, Speak};
use ChatDisposition::{Exhausted, Muted, RoomNotOpen};
use ChatRoom::{Advertising, English, Help, World};

// Tibia Fandom, Channels, Advertising Channel and Mute. The initial burst is
// four lines under CHAT0-RL-02. The refusal after the burst is mandatory.
pub(super) const FIRST: &[Action] = &[
    Open(World),
    Open(English),
    Open(Help),
    Open(Advertising),
    Speak(World, "S04c world", ChatDisposition::Ok, 0),
    Speak(English, "S04c english", ChatDisposition::Ok, 0),
    Speak(Help, "S04c help", ChatDisposition::Ok, 0),
    Speak(Advertising, "S04c advertising", ChatDisposition::Ok, 0),
    Speak(Advertising, "S04c advertising again", Exhausted, 120),
    Close(World),
    Speak(World, "S04c closed", RoomNotOpen, 0),
    Open(World),
    Burst("S04c burst 1"),
    Burst("S04c burst 2"),
    Burst("S04c burst 3"),
    Burst("S04c burst 4"),
    Burst("S04c burst 5"),
    Burst("S04c burst 6"),
    Burst("S04c burst 7"),
    Burst("S04c burst 8"),
    Burst("S04c burst 9"),
    Burst("S04c burst 10"),
    Burst("S04c burst 11"),
    Burst("S04c burst 12"),
    Burst("S04c burst 13"),
    Burst("S04c burst 14"),
    Burst("S04c burst 15"),
    Burst("S04c burst 16"),
    Speak(English, "S04c cross-room mute", Muted, 5),
];
pub(super) const RELOG: &[Action] = &[Open(World), Speak(World, "S04c relog mute probe", Muted, 5)];

#[derive(Default)]
pub(super) struct ChatAssertions {
    rooms: oteryn_dev_client::native_session::ChatRoomSet,
    next: Option<Expected>,
    offered_rooms_seen: bool,
}

enum Expected {
    Rooms(oteryn_dev_client::native_session::ChatRoomSet),
    Line(ChatLine),
}

impl ChatAssertions {
    pub(super) fn expect(&mut self, action: Action, speaker: &str) -> TestResult {
        if self.next.is_some() {
            return Err("previous CHAT publication was not consumed".into());
        }
        self.next = match action {
            Open(room) => {
                if self.rooms.contains(room) {
                    return Err("planned room was already open".into());
                }
                self.rooms.insert(room);
                Some(Expected::Rooms(self.rooms))
            }
            Close(room) => {
                if !self.rooms.contains(room) {
                    return Err("planned room was already closed".into());
                }
                self.rooms.remove(room);
                Some(Expected::Rooms(self.rooms))
            }
            Speak(room, text, ChatDisposition::Ok, _) => Some(Expected::Line(ChatLine::Room {
                room,
                speaker_name: speaker.to_owned(),
                text: text.to_owned(),
            })),
            _ => None,
        };
        Ok(())
    }

    pub(super) fn inspect(&mut self, events: Vec<SessionEvent>) -> TestResult {
        for event in events {
            match event {
                SessionEvent::ChatSnapshot(snapshot)
                    if snapshot.value.rooms() == Default::default()
                        && snapshot.value.lines().next().is_none() => {}
                SessionEvent::ChatRooms(delta) => {
                    if !matches!(self.next.take(), Some(Expected::Rooms(rooms)) if rooms == delta.value)
                    {
                        return Err(format!("unexpected CHAT room publication {delta:?}").into());
                    }
                    evidence(&format!("S04C_ROOMS {delta:?}"));
                }
                SessionEvent::ChatLine(delta) => {
                    if !matches!(self.next.take(), Some(Expected::Line(line)) if line == delta.value)
                    {
                        return Err(format!("unexpected CHAT line publication {delta:?}").into());
                    }
                    evidence(&format!("S04C_LINE {delta:?}"));
                }
                SessionEvent::ChatChannelList(delta) => {
                    let mut expected = oteryn_dev_client::native_session::ChatRoomSet::default();
                    for room in ROOMS {
                        expected.insert(room);
                    }
                    if std::mem::replace(&mut self.offered_rooms_seen, true)
                        || delta.value.public_rooms != expected
                        || delta.value.own_channel.is_some()
                        || !delta.value.invited.is_empty()
                    {
                        return Err(format!("unexpected CHAT channel list {delta:?}").into());
                    }
                    evidence(&format!("S04C_CHANNEL_LIST {delta:?}"));
                }
                SessionEvent::ChatSnapshot(_)
                | SessionEvent::ChatNotice(_)
                | SessionEvent::Inventory(_)
                | SessionEvent::ContainerViews(_)
                | SessionEvent::OpenContainer(_) => {
                    return Err(format!("unexpected S04c event {event:?}").into());
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub(super) async fn settle<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(
        &mut self,
        session: &mut Session<S>,
    ) -> TestResult {
        self.inspect(session.take_events())?;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while self.next.is_some() {
            if tokio::time::Instant::now() >= deadline {
                return Err("first required CHAT delta absent before the next command".into());
            }
            session
                .service_next_frame(Duration::from_millis(20))
                .await?;
            self.inspect(session.take_events())?;
        }
        if !session.take_duplicate_outcomes().is_empty() {
            return Err("duplicate command outcomes in S04c".into());
        }
        Ok(())
    }

    async fn command(
        &mut self,
        client: &mut DevClientSession,
        action: Action,
        speaker: &str,
        rates: &mut RateOracle,
        gates: &mut GateCapture,
    ) -> TestResult<Action> {
        self.settle(client.session_mut()).await?;
        let reply = client.chat(&action.intent()).await?;
        evidence(&format!(
            "S04C_REPLY intent={:?} {reply:?}",
            action.intent()
        ));
        if reply.disposition == ChatDisposition::ChatUnavailable {
            return Err(format!(
                "S04c chat unavailable session={} intent={:?} reply={reply:?}",
                uuid_text(client.join_snapshot().game_session_id.as_bytes()),
                action.intent()
            )
            .into());
        }
        let now = if action.speaks() {
            Some(
                gates
                    .observe(client.join_snapshot().game_session_id, reply.command_id)
                    .await?,
            )
        } else {
            None
        };
        let observed = action.validate(&reply, now, rates)?;
        self.expect(observed, speaker)?;
        self.settle(client.session_mut()).await?;
        Ok(observed)
    }
}

pub(super) fn speaker_name(entities: Option<&WorldEntities>) -> TestResult<String> {
    let entities = entities.ok_or("missing speaker entities")?;
    let name = entities
        .iter()
        .find(|entity| entity.entity.identity == *entities.own_identity())
        .and_then(|entity| entity.display_name.as_ref())
        .ok_or("missing speaker display name")?;
    Ok(name
        .as_str()
        .map_err(|error| format!("invalid speaker name: {error:?}"))?
        .to_owned())
}

async fn logout(
    client: &mut DevClientSession,
    state: &mut ChatAssertions,
    database: &mut sqlx::PgConnection,
) -> TestResult {
    harness_support::asserted_logout_on(client, database).await?;
    state.inspect(client.take_events())
}

pub(super) async fn journey(clients: &SeamClients<'_>, row: &str) -> TestResult {
    use sqlx::Connection;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let first = oteryn_dev_client::WireCapture::default();
    let relog = oteryn_dev_client::WireCapture::default();
    let mut client = connect_speaker(clients, row, 0xc4, 0, Some(first.clone())).await?;
    let mut peer = connect_character(clients, 0xc6, 1).await?;
    let speaker = speaker_name(client.world_entities())?;
    if speaker != "Packet One"
        || speaker_name(peer.world_entities())? != "Packet Two"
    {
        return Err("S04c admission identities do not match the planned speaker and subscriber".into());
    }
    let mut sender = ChatAssertions::default();
    let mut subscriber = ChatAssertions::default();
    let mut rates = RateOracle::default();
    let mut first_gates = GateCapture::default();
    let mut relog_gates = GateCapture::default();
    for room in ROOMS {
        subscriber
            .command(&mut peer, Open(room), "", &mut rates, &mut first_gates)
            .await?;
    }
    for &action in FIRST {
        if rates.skip(action) {
            continue;
        }
        let outcome = sender
            .command(&mut client, action, &speaker, &mut rates, &mut first_gates)
            .await
            .map_err(|error| format!("{:?} sender: {error}", action.intent()))?;
        if outcome.speaks() {
            subscriber.expect(outcome, &speaker)?;
        }
        subscriber
            .settle(peer.session_mut())
            .await
            .map_err(|error| format!("{:?} subscriber: {error}", action.intent()))?;
    }

    let old_session = client.join_snapshot().game_session_id;
    logout(&mut client, &mut sender, &mut database).await?;
    drop(client);
    let mut client = connect_released_character_recording(clients, 0xc5, 0, Some(relog.clone())).await?;
    if old_session == client.join_snapshot().game_session_id
        || speaker_name(client.world_entities())? != speaker
        || client
            .chat_log()
            .is_none_or(|log| ROOMS.iter().any(|room| log.rooms().contains(*room)))
    {
        return Err(
            "fresh session failed to bind the same character with closed public rooms".into(),
        );
    }
    let mut fresh = ChatAssertions::default();
    for &action in RELOG {
        fresh
            .command(&mut client, action, &speaker, &mut rates, &mut relog_gates)
            .await?;
        subscriber.settle(peer.session_mut()).await?;
    }
    logout(&mut client, &mut fresh, &mut database).await?;
    logout(&mut peer, &mut subscriber, &mut database).await?;
    drop(client);
    super::client_row_s04c::save(
        (first, first_gates),
        (relog, relog_gates),
        row,
        clients.characters[0],
    )
    .await
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    super::client_row_s04c::run(clients, "S04c.full").await;
}
