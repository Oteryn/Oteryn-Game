//! ADM-G9 local handoff of bounded, best-effort analytics observations.
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tokio::sync::mpsc;

use super::canonical_uuid;
use crate::durability::character_death::PublicDeathCause;
use crate::foundation::{ChannelId, NodeId, WorldId};

#[derive(Clone)]
pub(super) struct AnalyticsSpool {
    queue: mpsc::Sender<Observation>,
    counts: Arc<Counts>,
}

#[derive(Default)]
struct Counts {
    enqueued: AtomicU64,
    delivered: AtomicU64,
    dropped_full: AtomicU64,
    dropped_unavailable: AtomicU64,
}

#[derive(Clone, Copy)]
pub(super) struct Scope {
    pub(super) world_id: WorldId,
    pub(super) channel_id: ChannelId,
    pub(super) node_id: NodeId,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub(super) enum Cause {
    Player,
    Creature,
    Unknown,
}

impl Cause {
    pub(super) fn from_public(cause: Option<&PublicDeathCause>) -> Self {
        match cause {
            Some(PublicDeathSelf::Player { .. } | PublicDeathSelf::PlayerSession { .. }) => {
                Self::Player
            }
            Some(
                PublicDeathSelf::Creature { .. }
                | PublicDeathSelf::UnidentifiedCreature
                | PublicDeathSelf::Unpublishable { .. },
            ) => Self::Creature,
            None => Self::Unknown,
        }
    }
}

#[derive(Clone, Copy, Serialize)]
#[serde(tag = "event", rename_all = "SCREAMING_SNAKE_CASE")]
enum Event {
    PlayerDied { cause: Cause, level: u32 },
    LevelChanged { level_before: u32, level_after: u32 },
}

struct Observation {
    occurred_at_ms: u64,
    scope: Scope,
    event: Event,
}

#[derive(Serialize)]
struct Datagram {
    version: u32,
    occurred_at_ms: u64,
    world_id: String,
    channel_id: String,
    node_id: String,
    #[serde(flatten)]
    event: Event,
}

impl AnalyticsSpool {
    pub(super) fn start() -> Option<Self> {
        let path = std::path::PathBuf::from(std::env::var_os("OTERYN_ADM_G9_SPOOL_SOCKET")?);
        if !path.is_absolute() {
            super::operator_event("event=analytics_spool_disabled reason=invalid_socket_path");
            return None;
        }
        let socket = std::os::unix::net::UnixDatagram::unbound().and_then(|socket| {
            socket.set_nonblocking(true)?;
            Ok(socket)
        });
        let Ok(socket) = socket else {
            super::operator_event("event=analytics_spool_disabled reason=socket_unavailable");
            return None;
        };
        let (spool, receiver) = Self::bounded(1024);
        tokio::spawn(drain(receiver, Arc::clone(&spool.counts), move |bytes| {
            socket
                .send_to(bytes, &path)
                .is_ok_and(|sent| sent == bytes.len())
        }));
        Some(spool)
    }

    fn bounded(capacity: usize) -> (Self, mpsc::Receiver<Observation>) {
        let (queue, receiver) = mpsc::channel(capacity);
        (
            Self {
                queue,
                counts: Arc::default(),
            },
            receiver,
        )
    }

    pub(super) fn player_died(
        &self,
        scope: Scope,
        level_before: u32,
        level_after: u32,
        cause: Cause,
    ) {
        let Some(occurred_at_ms) = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|duration| u64::try_from(duration.as_millis()).ok())
        else {
            self.counts
                .dropped_unavailable
                .fetch_add(1 + u64::from(level_before != level_after), Relaxed);
            return;
        };
        self.publish(Observation {
            occurred_at_ms,
            scope,
            event: Event::PlayerDied {
                cause,
                level: level_before,
            },
        });
        if level_before != level_after {
            self.publish(Observation {
                occurred_at_ms,
                scope,
                event: Event::LevelChanged {
                    level_before,
                    level_after,
                },
            });
        }
    }

    fn publish(&self, observation: Observation) {
        let counter = match self.queue.try_send(observation) {
            Ok(()) => &self.counts.enqueued,
            Err(mpsc::error::TrySendError::Full(_)) => &self.counts.dropped_full,
            Err(mpsc::error::TrySendError::Closed(_)) => &self.counts.dropped_unavailable,
        };
        counter.fetch_add(1, Relaxed);
    }
}

impl Observation {
    fn encode(self) -> Option<Vec<u8>> {
        let bytes = serde_json::to_vec(&Datagram {
            version: 1,
            occurred_at_ms: self.occurred_at_ms,
            world_id: canonical_uuid(self.scope.world_id.as_bytes()),
            channel_id: canonical_uuid(self.scope.channel_id.as_bytes()),
            node_id: canonical_uuid(self.scope.node_id.as_bytes()),
            event: self.event,
        })
        .ok()?;
        (bytes.len() <= 512).then_some(bytes)
    }
}

async fn drain(
    mut queue: mpsc::Receiver<Observation>,
    counts: Arc<Counts>,
    mut send: impl FnMut(&[u8]) -> bool,
) {
    let period = std::time::Duration::from_secs(60);
    let mut report = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
    report.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            observation = queue.recv() => {
                let Some(observation) = observation else { break };
                let counter = if observation.encode().is_some_and(|bytes| send(&bytes)) {
                    &counts.delivered
                } else {
                    &counts.dropped_unavailable
                };
                counter.fetch_add(1, Relaxed);
            }
            _ = report.tick() => counts.report(),
        }
    }
    counts.report();
}

impl Counts {
    fn report(&self) {
        super::operator_event(&format!(
            "event=analytics_spool_counts enqueued={} delivered={} dropped_full={} dropped_unavailable={}",
            self.enqueued.load(Relaxed),
            self.delivered.load(Relaxed),
            self.dropped_full.load(Relaxed),
            self.dropped_unavailable.load(Relaxed),
        ));
    }
}

#[cfg(test)]
pub(super) struct Probe(mpsc::Receiver<Observation>);

#[cfg(test)]
impl Probe {
    pub(super) fn new() -> (AnalyticsSpool, Self) {
        let (spool, queue) = AnalyticsSpool::bounded(4);
        (spool, Self(queue))
    }

    pub(super) fn next(&mut self) -> Option<serde_json::Value> {
        let bytes = self.0.try_recv().ok()?.encode()?;
        serde_json::from_slice(&bytes).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uuid(tag: u8) -> [u8; 16] {
        [1, 144, 0, 0, 0, tag, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, tag]
    }

    fn observation(event: Event) -> Result<Observation, String> {
        let scope = Scope {
            world_id: WorldId::decode(&uuid(42)).map_err(|error| format!("{error:?}"))?,
            channel_id: ChannelId::decode(&uuid(43)).map_err(|error| format!("{error:?}"))?,
            node_id: NodeId::decode(&uuid(62)).map_err(|error| format!("{error:?}"))?,
        };
        Ok(Observation {
            occurred_at_ms: 1_796_625_000_000,
            scope,
            event,
        })
    }

    #[test]
    fn analytics_spool_datagrams_match_pinned_fixtures() -> Result<(), Box<dyn std::error::Error>> {
        let (spool, mut probe) = Probe::new();
        let cases = [
            (
                Event::PlayerDied {
                    cause: Cause::Player,
                    level: 50,
                },
                include_str!(
                    "../../../../../docs/contracts/admin-control/v1/fixtures/adm-g9/player-died.json"
                ),
            ),
            (
                Event::LevelChanged {
                    level_before: 50,
                    level_after: 49,
                },
                include_str!(
                    "../../../../../docs/contracts/admin-control/v1/fixtures/adm-g9/level-changed.json"
                ),
            ),
        ];
        for (event, fixture) in cases {
            spool.publish(observation(event)?);
            assert_eq!(probe.next(), Some(serde_json::from_str(fixture)?));
        }
        Ok(())
    }

    #[tokio::test]
    async fn analytics_spool_sends_death_without_unchanged_level_event()
    -> Result<(), Box<dyn std::error::Error>> {
        let (spool, queue) = AnalyticsSpool::bounded(2);
        let cause = Cause::from_public(Some(&PublicDeathCause::UnidentifiedCreature));
        let scope = observation(Event::PlayerDied { cause, level: 50 })?.scope;
        spool.player_died(scope, 50, 50, cause);

        let counts = Arc::clone(&spool.counts);
        drop(spool);
        let (sender, collector) = std::os::unix::net::UnixDatagram::pair()?;
        sender.set_nonblocking(true)?;
        collector.set_nonblocking(true)?;
        drain(queue, Arc::clone(&counts), |bytes| {
            sender.send(bytes).is_ok_and(|sent| sent == bytes.len())
        })
        .await;

        let mut buffer = [0; 512];
        let size = collector.recv(&mut buffer)?;
        let event: serde_json::Value = serde_json::from_slice(&buffer[..size])?;
        assert_eq!(event["event"], "PLAYER_DIED");
        assert_eq!(event["cause"], "CREATURE");
        assert_eq!(event["level"], 50);
        assert_eq!(counts.enqueued.load(Relaxed), 1);
        assert_eq!(counts.delivered.load(Relaxed), 1);
        assert_eq!(counts.dropped_full.load(Relaxed), 0);
        assert_eq!(counts.dropped_unavailable.load(Relaxed), 0);
        Ok(())
    }

    #[tokio::test]
    async fn analytics_spool_counts_overflow_and_failed_delivery() -> Result<(), String> {
        let (spool, queue) = AnalyticsSpool::bounded(1);
        let death = Event::PlayerDied {
            cause: Cause::Unknown,
            level: 1,
        };
        spool.publish(observation(death)?);
        spool.publish(observation(death)?);
        assert_eq!(spool.counts.enqueued.load(Relaxed), 1);
        assert_eq!(spool.counts.dropped_full.load(Relaxed), 1);

        let counts = Arc::clone(&spool.counts);
        drop(spool);
        drain(queue, Arc::clone(&counts), |_| false).await;
        assert_eq!(counts.dropped_unavailable.load(Relaxed), 1);
        assert_eq!(counts.delivered.load(Relaxed), 0);
        Ok(())
    }
}
