//! Bounded ADM-G9 producer for the ADM-G8 spool v1 contract.

mod tally;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use sqlx::types::Uuid;
use tokio::sync::mpsc;

use self::tally::{Counted, Tally};
use super::{SecureIdentifiers, canonical_uuid};
use crate::combat::LootDefinitionRef;
use crate::durability::character_death::{CommittedCharacterDeath, PublicDeathCause};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::item_mint::CommittedItemMint;
use crate::foundation::{ChannelId, NodeId, WorldId};

const QUEUE_CAPACITY: usize = 1024;
const MAX_EVENT_BYTES: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamScope {
    pub node_id: NodeId,
    pub world_id: WorldId,
    pub channel_id: ChannelId,
}

/// One producer stream. Gameplay only offers to its bounded FIFO.
pub struct AnalyticsSpool {
    scope: StreamScope,
    events: mpsc::Sender<SpoolEvent>,
    tally: Arc<Tally>,
    counters: Arc<Counters>,
}

/// The ADM-G8 adapter reads this stream in order and retains an unconfirmed
/// batch unchanged until append is confirmed or abandoned.
pub struct AnalyticsSpoolDrain {
    pub stream_id: Uuid,
    pub scope: StreamScope,
    pub events: mpsc::Receiver<SpoolEvent>,
    tally: Arc<Tally>,
    counters: Arc<Counters>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProducerDrops {
    pub queue_full: u64,
    pub publish_failed: u64,
}

#[derive(Default)]
struct Counters {
    queue_full: AtomicU64,
    publish_failed: AtomicU64,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct SpoolEvent {
    version: u8,
    event_id: String,
    occurred_at_ms: u64,
    /// Null, with the session, for the counts of a minute.
    actor: Option<Actor>,
    session: Option<Session>,
    #[serde(flatten)]
    payload: Payload,
}

impl SpoolEvent {
    pub fn event_id(&self) -> &str {
        &self.event_id
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct Actor {
    account_id: String,
    character_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct Session {
    game_session_id: String,
    generation: String,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "payload", rename_all = "SCREAMING_SNAKE_CASE")]
enum Payload {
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
pub(super) enum Cause {
    Player,
    Creature,
    Other,
}

impl Cause {
    pub(super) fn from_public(cause: Option<&PublicDeathCause>) -> Self {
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

    fn offer(&self, actor: Actor, session: Session, occurred_at_ms: u64, payload: Payload) {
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
fn unix_ms() -> Option<u64> {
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

impl super::ComposedFreshAdmission<'_, '_, '_> {
    /// Count a settled kill and what it dropped, whether somebody takes it or not. A repeated
    /// settle counts nothing twice. The loot is in memory or committed, and nothing waits here
    /// for the statistics.
    pub(super) async fn count_settled_kill(
        &self,
        entry: &super::kill_reward::PendingKillSettlement,
        dropped: &[(CommittedItemMint, LootDefinitionRef, u32)],
    ) {
        let Some(spool) = &self.analytics_spool else {
            return;
        };
        let receipts = self.analyser_receipts(entry.target).await;
        let Ok(mut receipts) = receipts.lock() else {
            return;
        };
        let now = unix_ms();
        let add = |counted, count| {
            let lost = |counter: &AtomicU64| {
                counter.fetch_add(1, Relaxed);
            };
            match now {
                Some(now) if spool.scope.channel_id == self.channel_id => {
                    if !spool.tally.add(now, counted, count) {
                        lost(&spool.counters.queue_full);
                    }
                }
                _ => lost(&spool.counters.publish_failed),
            }
        };
        if !std::mem::replace(&mut receipts.counted_kill, true) {
            let creature = entry.creature.clone();
            add(Counted::Kill { creature }, 1);
        }
        for (mint, definition, units) in dropped {
            if receipts.counted_loot.insert(mint.item_instance_id) {
                let counted = Counted::Loot {
                    creature: entry.creature.clone(),
                    item: definition.production_key.clone(),
                };
                add(counted, u64::from(*units));
            }
        }
    }

    pub(super) fn observe_committed_death(
        &self,
        fence: CurrentCharacterGameplayFence,
        account_id: String,
        death: &CommittedCharacterDeath,
        cause: Cause,
    ) {
        let Some(spool) = &self.analytics_spool else {
            return;
        };
        let scope = StreamScope {
            world_id: fence.runtime_scope.world_id(),
            channel_id: self.channel_id,
            node_id: self.holder.fact().node_id(),
        };
        let leveled = death.level_before != death.level_after;
        let failed = || {
            spool
                .counters
                .publish_failed
                .fetch_add(1 + u64::from(leveled), Relaxed);
        };
        if spool.scope != scope || !Uuid::parse_str(&account_id).is_ok_and(|id| !id.is_nil()) {
            failed();
            return;
        }
        let Some(occurred_at_ms) = unix_ms() else {
            failed();
            return;
        };
        let actor = Actor {
            account_id,
            character_id: canonical_uuid(death.character_id.as_bytes()),
        };
        let session = Session {
            game_session_id: canonical_uuid(fence.game_session_id.as_bytes()),
            generation: fence.connection_generation.get().to_string(),
        };
        spool.offer(
            actor.clone(),
            session.clone(),
            occurred_at_ms,
            Payload::PlayerDied {
                level: death.level_before,
                cause,
            },
        );
        if leveled {
            spool.offer(
                actor,
                session,
                occurred_at_ms,
                Payload::LevelChanged {
                    previous_level: death.level_before,
                    level: death.level_after,
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bindings() -> (Actor, Session) {
        (
            Actor {
                account_id: "01900000-0028-7000-8000-000000000028".into(),
                character_id: "01900000-0029-7000-8000-000000000029".into(),
            },
            Session {
                game_session_id: "01900000-0032-7000-8000-000000000032".into(),
                generation: "1".into(),
            },
        )
    }

    #[test]
    fn analytics_spool_envelope_matches_g8_fixtures() -> Result<(), Box<dyn std::error::Error>> {
        let cases = [
            (
                "01900000-005a-7000-8000-00000000005a",
                Payload::PlayerDied {
                    level: 50,
                    cause: Cause::Other,
                },
                include_str!(
                    "../../../../../docs/contracts/admin-control/v1/fixtures/adm-g9/player-died.json"
                ),
            ),
            (
                "01900000-005b-7000-8000-00000000005b",
                Payload::LevelChanged {
                    previous_level: 50,
                    level: 49,
                },
                include_str!(
                    "../../../../../docs/contracts/admin-control/v1/fixtures/adm-g9/level-changed.json"
                ),
            ),
        ];
        for (event_id, payload, fixture) in cases {
            let (actor, session) = bindings();
            let event = SpoolEvent {
                version: 1,
                event_id: event_id.into(),
                occurred_at_ms: 1_796_625_000_000,
                actor: Some(actor),
                session: Some(session),
                payload,
            };
            assert_eq!(
                serde_json::to_value(event)?,
                serde_json::from_str::<serde_json::Value>(fixture)?
            );
        }
        Ok(())
    }

    #[test]
    fn counts_of_a_minute_have_no_actor() -> Result<(), Box<dyn std::error::Error>> {
        let cases = [
            (
                Payload::CreatureKillAgg {
                    creature_key: "oteryn:creature.rat".into(),
                    count: 12,
                },
                include_str!(
                    "../../../../../docs/contracts/admin-control/v1/fixtures/adm-g9/creature-kill-agg.json"
                ),
            ),
            (
                Payload::LootDropAgg {
                    creature_key: "oteryn:creature.rat".into(),
                    item_key: "oteryn:item.tibia.i3031".into(),
                    count: 31,
                },
                include_str!(
                    "../../../../../docs/contracts/admin-control/v1/fixtures/adm-g9/loot-drop-agg.json"
                ),
            ),
        ];
        for (payload, fixture) in cases {
            let event = SpoolEvent {
                version: 1,
                event_id: "01900000-005c-7000-8000-00000000005c".into(),
                occurred_at_ms: 1_796_625_000_000,
                actor: None,
                session: None,
                payload,
            };
            assert_eq!(
                serde_json::to_value(event)?,
                serde_json::from_str::<serde_json::Value>(fixture)?
            );
        }
        Ok(())
    }

    #[test]
    fn analytics_spool_counts_capacity_and_closed_receiver() -> Result<(), String> {
        let world =
            Uuid::parse_str("01900000-002a-7000-8000-00000000002a").map_err(|e| e.to_string())?;
        let channel =
            Uuid::parse_str("01900000-002b-7000-8000-00000000002b").map_err(|e| e.to_string())?;
        let node =
            Uuid::parse_str("01900000-003e-7000-8000-00000000003e").map_err(|e| e.to_string())?;
        let scope = StreamScope {
            world_id: WorldId::decode(world.as_bytes()).map_err(|e| format!("{e:?}"))?,
            channel_id: ChannelId::decode(channel.as_bytes()).map_err(|e| format!("{e:?}"))?,
            node_id: NodeId::decode(node.as_bytes()).map_err(|e| format!("{e:?}"))?,
        };
        let (spool, mut drain) = AnalyticsSpool::bounded(scope).ok_or("stream identity")?;
        for _ in 0..=QUEUE_CAPACITY {
            let (actor, session) = bindings();
            spool.offer(
                actor,
                session,
                1,
                Payload::PlayerDied {
                    level: 50,
                    cause: Cause::Other,
                },
            );
        }
        assert_eq!(
            drain.local_drops(),
            ProducerDrops {
                queue_full: 1,
                publish_failed: 0
            }
        );
        assert_eq!(drain.events.len(), QUEUE_CAPACITY);
        drain.events.close();
        let (actor, session) = bindings();
        spool.offer(
            actor,
            session,
            2,
            Payload::PlayerDied {
                level: 50,
                cause: Cause::Other,
            },
        );
        assert_eq!(
            drain.local_drops(),
            ProducerDrops {
                queue_full: 1,
                publish_failed: 1
            }
        );
        Ok(())
    }
}
