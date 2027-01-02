//! A kill of a player whose Prey is not loaded yet. The stored slots come with a read that may
//! only be late, so the reward waits for them and then takes the slot of the kill and its loot
//! roll as they were at the death. A read that stays broken stops no reward for ever.
use super::orc_sam_backpack::ordinary_entries;
use super::*;
use crate::combat::LootTableEntry;
use crate::durability::prey::PreyCheckpoint;
use std::time::{Duration, Instant};

/// How long the kills of one session wait for its Prey, from the first of them. The load is
/// tried again each second.
const LATE_PREY_WAIT: Duration = Duration::from_secs(10);

/// A session that is late for so long waits once more. It bounds the list of the waits.
const WAIT_FORGOTTEN: Duration = Duration::from_secs(3_600);

/// The percentage that a loot bonus has to be above to give its roll, drawn once for a death.
pub fn loot_draw(occurrence: [u8; 16]) -> u8 {
    use sha2::Digest as _;
    let roll = sha2::Sha256::digest([b"oteryn.prey.loot.v1".as_slice(), &occurrence].concat());
    let value = u64::from_be_bytes(roll[..8].try_into().unwrap_or([0; 8]));
    ((u128::from(value) * 100) >> 64) as u8
}

/// What a death would have given with a loot bonus. Empty where a kill has no such roll.
#[derive(Debug, Default, Clone)]
pub struct LatePrey {
    entries: Vec<LootTableEntry>,
}

impl LatePrey {
    /// `base` is the table of the creature, absent when no bonus rolls on it.
    pub fn new(creature: &str, base: Option<&CreatureRewardRow>) -> Self {
        let entries = base.map_or_else(Vec::new, |base| {
            ordinary_entries(creature, &base.loot_table.entries)
                .cloned()
                .collect()
        });
        Self { entries }
    }
}

/// The Prey of a principal, as of the death.
pub enum PreyAtDeath {
    Late,
    Known {
        checkpoint: Option<PreyCheckpoint>,
        loot_percent: u8,
    },
}

impl KillSettlementQueue {
    pub fn waits_for_prey(&self, death: CreatureDeathOccurrenceKey) -> bool {
        self.state()
            .queued
            .iter()
            .any(|entry| entry.facts.death == death && entry.late_prey.is_some())
    }

    /// Give a queued kill the Prey it was taken without. False: the reward waits.
    pub fn settle_late_prey(
        &self,
        death: CreatureDeathOccurrenceKey,
        now: Instant,
        prey: impl FnOnce(&PendingKillSettlement) -> PreyAtDeath,
    ) -> bool {
        let mut state = self.state();
        let KillQueueState {
            queued,
            prey_waits,
            prey_loot,
            ..
        } = &mut *state;
        // The source of a death may still change its table. Its reward waits for that first.
        let Some(entry) = queued
            .iter_mut()
            .find(|entry| entry.facts.death == death && !entry.source_death_pending)
        else {
            return true;
        };
        if entry.late_prey.is_none() {
            return true;
        }
        let session = entry.facts.principal.session;
        prey_waits.retain(|(_, since)| now.saturating_duration_since(*since) < WAIT_FORGOTTEN);
        let (checkpoint, loot_percent) = match prey(entry) {
            PreyAtDeath::Known {
                checkpoint,
                loot_percent,
            } => (checkpoint, loot_percent),
            PreyAtDeath::Late => {
                let first = prey_waits.iter().find(|(waiting, _)| *waiting == session);
                let since = first.map(|(_, since)| *since).unwrap_or_else(|| {
                    prey_waits.push((session, now));
                    now
                });
                if now.saturating_duration_since(since) < LATE_PREY_WAIT {
                    return false;
                }
                refuse("prey_load_unavailable", &entry.creature);
                entry.late_prey = None;
                return true;
            }
        };
        prey_waits.retain(|(waiting, _)| *waiting != session);
        entry.prey_checkpoint = checkpoint;
        let late = entry.late_prey.take();
        if let Some((_, frozen)) = prey_loot
            .iter_mut()
            .find(|(actor, _)| *actor == entry.target)
        {
            *frozen = loot_percent;
        }
        // The loot of a reward boss goes to the private chests and has no such roll.
        if let (Some(late), Some(row), None) = (late, entry.row.as_mut(), &entry.boss_reward)
            && !late.entries.is_empty()
            && loot_draw(entry.facts.occurrence) < loot_percent
        {
            Arc::make_mut(row).loot_table.entries.extend(late.entries);
            entry.loot_words = Arc::new(entry.loot_words.with_prey());
        }
        true
    }
}
