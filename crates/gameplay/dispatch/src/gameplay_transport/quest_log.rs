//! Domain 16 `QUEST_LOG` and command type 22 `QUEST_LOG_QUERY` behind capability 16
//! `QUEST_LOG_V1` (QUEST-LOG-WIRE-1; QUEST-GATE-0 §7).
//!
//! - **Projection.** The domain is computed from the session's quest copy by `quest::log` and
//!   never stored: the last requested list or quest line, and the tracked quests with their
//!   visible missions. Only content whose every quest's worst-case line fits
//!   `QUESTGATE0-RL-08-BYTES` is used ([`QuestLogLines`]), so a projection always encodes.
//! - **State.** Per GameSession, in the session continuity ([`QuestLogContinuity`]): the domain
//!   revision, the tracked set and the `QUESTGATE0-RL-09` query window, so a reconnect, resume or
//!   transfer resets none of them. Per connection ([`QuestLogState`]): the requested view, which
//!   closes at every reconnect and transfer, and the last payload sent.
//! - **Query.** Over the rate, malformed, with the copy not loaded, or naming a quest that is not
//!   listed, a query is `REJECTED` with an empty payload and changes nothing. Otherwise it is
//!   `ACCEPTED` with an empty payload and the whole domain follows as a delta. ListOnly instead
//!   returns a bounded list-only result without changing the view, tracked set or revision.
//! - **Refresh.** Every [`QUEST_LOG_REFRESH`] the connection asks the owner for a copy changed
//!   since the one it projected; a committed receipt that changes what the domain shows sends a
//!   delta.
//!
//! Boot composes the journal content and the admitted-session copy source.

#[cfg(test)]
use std::sync::Arc;

#[cfg(test)]
use crate::durability::quest_tracker::QuestTrackerEntry;

#[cfg(test)]
use oteryn_gameplay_quests::quest::log::QuestLogContent;
#[cfg(test)]
use oteryn_gameplay_quests::quest::log::QuestLogFacts;
#[cfg(test)]
use oteryn_protocol_oteryn::quest_log::{MAX_TRACKED_QUESTS, QuestLine, QuestMission};
#[cfg(test)]
use oteryn_protocol_oteryn::quest_log::{
    QuestListEntry, QuestLog, QuestLogQuery, QuestLogView, TrackedMission,
};
#[cfg(test)]
use tokio::time::Duration;
#[cfg(test)]
use tokio::time::Instant;

#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::quest_log::{
    TrackedMissions, line,
};

pub use oteryn_gameplay_dispatch_core::gameplay_transport::connection::quest_log::{
    QUEST_LOG_QUERY_WINDOW, QueryWindow, QuestLogContinuity, QuestLogLines, QuestLogObservation,
    QuestLogSource, TrackedQuests,
};

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::connection::quest_log::seasonal_track;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::connection::quest_log::QuestLogDomain;
pub use oteryn_gameplay_dispatch_quests::gameplay_transport::connection::quest_log::{
    QUEST_LOG_REFRESH, QuestLogFault, QuestLogState, with_shared_seasons,
};

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "quest_log_counter_notice_tests.rs"]
mod counter_notice_tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "quest_log_tests.rs"]
mod tests;
