//! Core part of `gameplay_transport::analytics_spool`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod tally;

use self::tally::Counted;
use self::tally::Tally;
use super::SecureIdentifiers;
use super::canonical_uuid;
use crate::durability::character_death::PublicDeathCause;
use crate::foundation::ChannelId;
use crate::foundation::NodeId;
use crate::foundation::WorldId;
use serde::Serialize;
use sqlx::types::Uuid;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::Relaxed;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;
use tokio::sync::mpsc;

pub const QUEUE_CAPACITY: usize = 1024;

const MAX_EVENT_BYTES: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamScope {
    pub node_id: NodeId,
    pub world_id: WorldId,
    pub channel_id: ChannelId,
}

/// One producer stream. Gameplay only offers to its bounded FIFO.
pub struct AnalyticsSpool {
    pub scope: StreamScope,
    pub events: mpsc::Sender<SpoolEvent>,
    pub tally: Arc<Tally>,
    pub counters: Arc<Counters>,
}

/// The ADM-G8 adapter reads this stream in order and retains an unconfirmed
/// batch unchanged until append is confirmed or abandoned.
pub struct AnalyticsSpoolDrain {
    pub stream_id: Uuid,
    pub scope: StreamScope,
    pub events: mpsc::Receiver<SpoolEvent>,
    pub tally: Arc<Tally>,
    pub counters: Arc<Counters>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProducerDrops {
    pub queue_full: u64,
    pub publish_failed: u64,
}

#[derive(Default)]
pub struct Counters {
    pub queue_full: AtomicU64,
    pub publish_failed: AtomicU64,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct SpoolEvent {
    pub version: u8,
    pub event_id: String,
    pub occurred_at_ms: u64,
    /// Null, with the session, for the counts of a minute.
    pub actor: Option<Actor>,
    pub session: Option<Session>,
    #[serde(flatten)]
    pub payload: Payload,
}

impl SpoolEvent {
    pub fn event_id(&self) -> &str {
        &self.event_id
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Actor {
    pub account_id: String,
    pub character_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Session {
    pub game_session_id: String,
    pub generation: String,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "payload", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Payload {
    PlayerDied {
        level: u32,
        cause: Cause,
    },
    LevelChanged {
        previous_level: u32,
        level: u32,
    },
    CreatureKillAgg {
        creature_key: String,
        count: u64,
    },
    LootDropAgg {
        creature_key: String,
        item_key: String,
        count: u64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Cause {
    Player,
    Creature,
    Other,
}

impl Cause {
    pub fn from_public(cause: Option<&PublicDeathCause>) -> Self {
        match cause {
            Some(PublicDeathCause::Player { .. } | PublicDeathCause::PlayerSession { .. }) => {
                Self::Player
            }
            Some(
                PublicDeathCause::Creature { .. }
                | PublicDeathCause::UnidentifiedCreature
                | PublicDeathCause::Unpublishable { .. },
            ) => Self::Creature,
            None => Self::Other,
        }
    }
}

impl AnalyticsSpool {
    /// Create the FIFO for one active node, World and Channel assignment.
    /// The configured adapter owns stream registration and starts the drain.
    pub fn bounded(scope: StreamScope) -> Option<(Self, AnalyticsSpoolDrain)> {
        let stream_id = Uuid::from_bytes(SecureIdentifiers.source_think_event_id()?);
        let (events, receiver) = mpsc::channel(QUEUE_CAPACITY);
        let counters = Arc::<Counters>::default();
        let tally = Arc::<Tally>::default();
        Some((
            Self {
                scope,
                events,
                tally: Arc::clone(&tally),
                counters: Arc::clone(&counters),
            },
            AnalyticsSpoolDrain {
                stream_id,
                scope,
                events: receiver,
                tally,
                counters,
            },
        ))
    }

    pub fn offer(&self, actor: Actor, session: Session, occurred_at_ms: u64, payload: Payload) {
        let Some(id) = SecureIdentifiers.source_think_event_id() else {
            self.counters.publish_failed.fetch_add(1, Relaxed);
            return;
        };
        let event = SpoolEvent {
            version: 1,
            event_id: canonical_uuid(&id),
            occurred_at_ms,
            actor: Some(actor),
            session: Some(session),
            payload,
        };
        // All strings are canonical UUIDs or one bounded decimal generation.
        // Reserve space in the FIFO before encoding the validated candidate.
        let counter = match self.events.try_reserve() {
            Ok(permit) => {
                if serde_json::to_vec(&event).is_ok_and(|bytes| bytes.len() <= MAX_EVENT_BYTES) {
                    permit.send(event);
                    return;
                }
                &self.counters.publish_failed
            }
            Err(mpsc::error::TrySendError::Full(_)) => &self.counters.queue_full,
            Err(mpsc::error::TrySendError::Closed(_)) => &self.counters.publish_failed,
        };
        counter.fetch_add(1, Relaxed);
    }
}

/// `None` for a clock that no exact JSON integer can hold.
pub fn unix_ms() -> Option<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok())
        .filter(|ms| *ms < (1 << 53))
}

impl AnalyticsSpoolDrain {
    /// The kills and the loot of the minutes that are over, as events that wait nowhere else.
    /// `is_last`: the gameplay has ended, so the open minute is over as well.
    pub fn closed_minutes(&self, is_last: bool) -> Vec<SpoolEvent> {
        let now = if is_last {
            None
        } else {
            let Some(now) = unix_ms() else {
                return Vec::new();
            };
            Some(now)
        };
        let mut events = Vec::new();
        for closed in self.tally.take_closed(now) {
            let Some(id) = SecureIdentifiers.source_think_event_id() else {
                self.counters.publish_failed.fetch_add(1, Relaxed);
                continue;
            };
            let count = closed.count;
            events.push(SpoolEvent {
                version: 1,
                event_id: canonical_uuid(&id),
                occurred_at_ms: closed.minute_ms,
                actor: None,
                session: None,
                payload: match closed.counted {
                    Counted::Kill { creature } => Payload::CreatureKillAgg {
                        creature_key: creature,
                        count,
                    },
                    Counted::Loot { creature, item } => Payload::LootDropAgg {
                        creature_key: creature,
                        item_key: item,
                        count,
                    },
                },
            });
        }
        events
    }

    /// These cumulative producer losses are sent with the adapter's heartbeat
    /// and append calls. Database capacity loss is accounted by the spool.
    pub fn local_drops(&self) -> ProducerDrops {
        ProducerDrops {
            queue_full: self.counters.queue_full.load(Relaxed),
            publish_failed: self.counters.publish_failed.load(Relaxed),
        }
    }
}
