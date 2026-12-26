//! Read the published combined circuit through the independent job tracks.
//! An absent row inherits the original credit until that job writes its own row.
use std::collections::BTreeMap;

use crate::quest::mechanic_facts::facts;

facts!(
    "../../../../../content/quests/mechanic-facts/venore-predecessor.json",
    pub QUEST: str = quest,
    PREFIX: str = prefix,
    pub STAGE: str = stage,
    pub LAST_REPORT: str = last_report,
    MAINTENANCE_STAGE: str = maintenance_stage,
    PATHFINDER_STAGE: str = pathfinder_stage,
    SABOTAGE_STAGE: str = sabotage_stage,
    MAINTENANCE_LAST_REPORT: str = maintenance_last_report,
    PATHFINDER_LAST_REPORT: str = pathfinder_last_report,
    SABOTAGE_LAST_REPORT: str = sabotage_last_report,
    SCOTT: str = scott,
    FRANK: str = frank,
    MACHINE: str = machine,
    FIRST_STAGE: i64 = first_stage,
    PAID_STAGE: i64 = paid_stage,
    JOB_PAID: i64 = job_paid,
    JOB_ACTIVE: i64 = job_active,
    SCOTT_STAGE: i64 = scott_stage,
    FRANK_STAGE: i64 = frank_stage,
    MACHINES: i64 = machines,
);

pub(super) fn is_job_stage(track: &str) -> bool {
    matches!(
        track.strip_prefix(PREFIX),
        Some(MAINTENANCE_STAGE | PATHFINDER_STAGE | SABOTAGE_STAGE)
    )
}

pub(super) fn inherited_job_stage(old_stage: i64) -> Option<i64> {
    (FIRST_STAGE..=PAID_STAGE)
        .contains(&old_stage)
        .then_some(if old_stage == PAID_STAGE {
            JOB_PAID
        } else {
            JOB_ACTIVE
        })
}

/// Older saves numbered machinery in order, then Scott, Frank, and the final report.
/// Stage 13 was paid out and has the same cooldown for all three independent jobs.
pub fn inherited_value(track: &str, stored: &BTreeMap<String, i64>) -> Option<i64> {
    let stage = *stored.get(STAGE)?;
    if !(FIRST_STAGE..=PAID_STAGE).contains(&stage) {
        return None;
    }
    match track.strip_prefix(PREFIX)? {
        MAINTENANCE_STAGE | PATHFINDER_STAGE | SABOTAGE_STAGE => inherited_job_stage(stage),
        MAINTENANCE_LAST_REPORT | PATHFINDER_LAST_REPORT | SABOTAGE_LAST_REPORT => {
            stored.get(LAST_REPORT).copied()
        }
        SCOTT => Some(i64::from(stage >= SCOTT_STAGE)),
        FRANK => Some(i64::from(stage >= FRANK_STAGE)),
        suffix => {
            let number: i64 = suffix.strip_prefix(MACHINE)?.parse().ok()?;
            (1..=MACHINES)
                .contains(&number)
                .then_some(i64::from(stage > number))
        }
    }
}
