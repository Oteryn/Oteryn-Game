//! P22: Cyclopedia Bestiary (383) and Bosstiary (384) tracker commands.
//!
//! Crystal `parseCyclopediaMonsterTracker` (protocolgame.cpp:2782-2816) acts only on a known
//! boss (with a credited kill) or a known Bestiary race; every accepted change answers with the
//! refreshed list (player.cpp:836, :857), built as `refreshCyclopediaMonsterTracker`
//! (protocolgame.cpp:3171-3209). A stored creature the loaded content no longer knows is left
//! out of the refresh, as Crystal's load skips it (iologindata_load_player.cpp:556, :973).
//!
//! State domain 98 pushes both trackers on join (player.cpp:11560-11563) and one tracker after
//! a credited kill of a creature on it (iobestiary.cpp:504-507, io_bosstiary.cpp:194).

use crate::content::creature_reward::CreatureRewardTable;
use crate::domain::bosstiary::{kill_thresholds, progress};
use crate::durability::DurabilityError;
use crate::durability::cyclopedia_tracker::{TrackedCreature, TrackerKind};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::gameplay_transport::host::{ProgressionHost, ProgressionOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession;
use oteryn_protocol_oteryn::cyclopedia_tracker::{
    COMMAND_TYPE_BESTIARY_TRACKER, COMMAND_TYPE_BOSSTIARY_TRACKER, TrackerEntry, TrackerRequest,
    TrackerSnapshot,
};

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static TRACKER_JOIN_READ_BARRIER: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

/// The content entry's stage thresholds and whether `kills` completes it, or `None` when the
/// loaded content has no such Bestiary race or boss.
pub fn stages(
    rewards: &CreatureRewardTable,
    kind: TrackerKind,
    key: &str,
    kills: u64,
) -> Option<([u32; 3], bool)> {
    match kind {
        TrackerKind::Bestiary => {
            let row = rewards.row(key).ok()?;
            let thresholds: [u32; 3] = row.race.as_ref()?.kill_thresholds().try_into().ok()?;
            // Crystal getKillStatus == 4: every stage reached (protocolgame.cpp:3200).
            Some((thresholds, kills >= u64::from(thresholds[2])))
        }
        TrackerKind::Bosstiary => {
            let category = &rewards.boss(key)?.category;
            let [first, second, third] = kill_thresholds(category)?;
            let thresholds = [
                u32::try_from(first).ok()?,
                u32::try_from(second).ok()?,
                u32::try_from(third).ok()?,
            ];
            // Crystal getBossCurrentLevel == 3 (protocolgame.cpp:3195).
            Some((thresholds, progress(category, kills)?.stage == 3))
        }
    }
}

pub fn snapshot(
    rewards: &CreatureRewardTable,
    kind: TrackerKind,
    tracked: Vec<TrackedCreature>,
) -> TrackerSnapshot {
    TrackerSnapshot {
        boss: kind == TrackerKind::Bosstiary,
        entries: tracked
            .into_iter()
            .filter_map(|creature| {
                let (thresholds, completed) =
                    stages(rewards, kind, &creature.creature_key, creature.kill_count)?;
                Some(TrackerEntry {
                    kill_count: u32::try_from(creature.kill_count).unwrap_or(u32::MAX),
                    creature_key: creature.creature_key,
                    thresholds,
                    completed,
                })
            })
            .collect(),
    }
}

/// The session's item fence, when it is still the current connection's.
pub fn current_fence(admitted: &AdmittedSession) -> Option<CurrentCharacterItemFence> {
    let fence = admitted.item_fence?;
    (fence.game_session_id == admitted.game_session_id
        && fence.connection_generation.get() == admitted.continuity.connection_generation)
        .then_some(fence)
}

impl<H: ProgressionHost> ProgressionOwner<'_, '_, '_, '_, H> {
    pub async fn read_cyclopedia_tracker(
        &self,
        fence: CurrentCharacterItemFence,
        kind: TrackerKind,
    ) -> Result<TrackerSnapshot, DurabilityError> {
        let permit = self
            .host
            .optional_spell_lane_permit()
            .await
            .ok_or(DurabilityError::Unavailable)?;
        let rewards = self.host.reward_table();
        let tracked = self
            .root
            .cyclopedia_tracker(
                self.character,
                self.holder,
                fence,
                kind,
                None,
                permit,
                |key| stages(rewards, kind, key, 0).is_some(),
            )
            .await?
            .ok_or(DurabilityError::CommitRejected)?;
        Ok(snapshot(rewards, kind, tracked))
    }

    pub async fn read_cyclopedia_domains(
        &self,
        fence: CurrentCharacterItemFence,
    ) -> Result<Vec<u8>, DurabilityError> {
        let _permit = self
            .host
            .optional_spell_lane_permit()
            .await
            .ok_or(DurabilityError::Unavailable)?;
        let (bestiary, bosstiary) = self
            .root
            .read_cyclopedia_trackers(self.character, self.holder, fence)
            .await?
            .ok_or(DurabilityError::CommitRejected)?;
        let rewards = self.host.reward_table();
        let bestiary = snapshot(rewards, TrackerKind::Bestiary, bestiary);
        let bosstiary = snapshot(rewards, TrackerKind::Bosstiary, bosstiary);
        oteryn_protocol_oteryn::cyclopedia_tracker::encode_domain_snapshot(&bestiary, &bosstiary)
            .ok_or(DurabilityError::InvalidStoredState)
    }

    pub async fn cyclopedia_tracker_domain_snapshot(
        &self,
        admitted: AdmittedSession,
    ) -> Option<Vec<u8>> {
        self.read_cyclopedia_domains(current_fence(&admitted)?)
            .await
            .ok()
    }

    #[allow(clippy::result_unit_err)]
    pub async fn cyclopedia_tracker_for_publication(
        &self,
        admitted: AdmittedSession,
    ) -> Result<Option<Vec<u8>>, ()> {
        use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::repeat_cancelled_read;
        let expected = current_fence(&admitted).ok_or(())?;
        let budget =
            oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(
                self.root,
            );
        let current = budget
            .retry_durability("cyclopedia_tracker_fence", || async {
                self.observed_quest_fence(admitted.game_session_id)
                    .await
                    .map_err(repeat_cancelled_read)
            })
            .await
            .map_err(|_| ())?
            .ok_or(())?;
        if current.item_fence() != expected {
            return Err(());
        }
        #[cfg(any(test, feature = "test-support"))]
        if let Ok(barrier) = TRACKER_JOIN_READ_BARRIER.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        budget
            .retry_durability("cyclopedia_tracker_join", || async {
                self.read_cyclopedia_domains(expected)
                    .await
                    .map_err(repeat_cancelled_read)
            })
            .await
            .map(Some)
            .map_err(|_| ())
    }

    /// A tracker is pushed when one of its marked kills is on it. A failed read keeps the
    /// marks for the next cadence.
    pub async fn refresh_cyclopedia_tracker(
        &self,
        admitted: AdmittedSession,
        selected: bool,
    ) -> Vec<TrackerSnapshot> {
        let Some(fence) = current_fence(&admitted) else {
            return Vec::new();
        };
        let marks = &self.states.cyclopedia_tracker_refresh;
        let taken = marks.take(fence.character_id);
        let mut refreshed = Vec::new();
        if !selected {
            return refreshed;
        }
        for (kind, keys) in [TrackerKind::Bestiary, TrackerKind::Bosstiary]
            .into_iter()
            .zip(taken)
        {
            if keys.is_empty() {
                continue;
            }
            let Ok(tracker) = self.read_cyclopedia_tracker(fence, kind).await else {
                for key in &keys {
                    marks.mark(fence.character_id, kind, key);
                }
                continue;
            };
            if tracker
                .entries
                .iter()
                .any(|entry| keys.contains(&entry.creature_key))
            {
                refreshed.push(tracker);
            }
        }
        refreshed
    }

    pub async fn execute_cyclopedia_tracker(
        &self,
        admitted: AdmittedSession,
        command_type: u32,
        request: TrackerRequest,
    ) -> Result<Option<TrackerSnapshot>, DurabilityError> {
        let kind = match command_type {
            COMMAND_TYPE_BESTIARY_TRACKER => TrackerKind::Bestiary,
            COMMAND_TYPE_BOSSTIARY_TRACKER => TrackerKind::Bosstiary,
            _ => return Ok(None),
        };
        let Some(fence) = current_fence(&admitted) else {
            return Ok(None);
        };
        let rewards = self.host.reward_table();
        let change = match &request {
            TrackerRequest::Read => None,
            TrackerRequest::Change {
                action,
                creature_key,
            } => {
                if stages(rewards, kind, creature_key, 0).is_none() {
                    return Ok(None);
                }
                Some((*action, creature_key.as_str()))
            }
        };
        let Some(permit) = self.host.optional_spell_lane_permit().await else {
            return Ok(None);
        };
        let tracked = self
            .root
            .cyclopedia_tracker(
                self.character,
                self.holder,
                fence,
                kind,
                change,
                permit,
                |key| stages(rewards, kind, key, 0).is_some(),
            )
            .await;
        match tracked {
            Ok(rows) => Ok(rows.map(|rows| snapshot(rewards, kind, rows))),
            Err(
                error @ (DurabilityError::CommitOutcomeUnknown
                | DurabilityError::RootPassDeadlineExceeded),
            ) => Err(error),
            Err(_) => Ok(None),
        }
    }
}
