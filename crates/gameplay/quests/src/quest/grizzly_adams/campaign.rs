//! The selected finite programme observes successful source actions under the same lock.
//! Source tasks, repeat limits, Premium/rank gates and boss visits retain their owner.
use super::*;
use crate::quest::rule_bindings::GRIZZLY;

pub const PHASE: &str = GRIZZLY.phase;
pub const COUNT: &str = GRIZZLY.count;
pub const REPORTED: &str = GRIZZLY.reported;
pub const TRACKS: [&str; 3] = [PHASE, COUNT, REPORTED];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Hunt {
    phase: i64,
    task: u8,
    boss: u8,
    promotion: bool,
}

// Each hunt occupies three consecutive phases: kills, boss death and report.
// The source catalogue already owns the task quotas.
fn hunts() -> Result<&'static [Hunt; 3], GrizzlyRefusal> {
    static HUNTS: OnceLock<Result<[Hunt; 3], GrizzlyRefusal>> = OnceLock::new();
    HUNTS
        .get_or_init(|| {
            let hunts: [Hunt; 3] = serde_json::from_str(include_str!(
                "../../../../../../content/quests/grizzly-campaign.json"
            ))
            .map_err(|_| GrizzlyRefusal::InvalidCatalogue)?;
            let mut tasks = std::collections::BTreeSet::new();
            let mut bosses = std::collections::BTreeSet::new();
            for (i, hunt) in hunts.iter().enumerate() {
                if hunt.phase != 1 + 3 * i as i64
                    || !tasks.insert(hunt.task)
                    || !bosses.insert(hunt.boss)
                    || task(hunt.task)
                        .is_none_or(|row| !(1..=GRIZZLY.max_count).contains(&row.required))
                    || boss(hunt.boss).is_none()
                {
                    return Err(GrizzlyRefusal::InvalidCatalogue);
                }
            }
            Ok(hunts)
        })
        .as_ref()
        .map_err(|e| *e)
}

pub(super) fn observe(
    state: &GrizzlyState,
    action: &GrizzlyAction,
    transition: &mut GrizzlyTransition,
) -> Result<(), GrizzlyRefusal> {
    let read = |key: &str| state.get(key).copied().unwrap_or(0);
    let (mut phase, mut count, mut reported) = (read(PHASE), read(COUNT), read(REPORTED));
    if !(0..=GRIZZLY.max_phase).contains(&phase)
        || !(0..=GRIZZLY.max_count).contains(&count)
        || !(0..=1).contains(&reported)
    {
        return Err(GrizzlyRefusal::OutOfRange);
    }
    let source_after = |id| {
        let key = storage_track(id);
        transition
            .changes
            .iter()
            .find(|c| c.track == key)
            .map_or_else(|| storage_value(state, id), |c| c.after)
    };
    let hunts = hunts()?;
    if phase == 0
        && (matches!(action, GrizzlyAction::Join)
            || matches!(action,GrizzlyAction::StartTask(id) if *id == hunts[0].task))
    {
        phase = hunts[0].phase;
    } else if let Some(hunt) = hunts
        .iter()
        .find(|hunt| (hunt.phase..hunt.phase + 3).contains(&phase))
    {
        match (phase - hunt.phase, action) {
            (0, GrizzlyAction::KillCreature { task_id, .. }) if *task_id == hunt.task => {
                count = count.checked_add(1).ok_or(GrizzlyRefusal::OutOfRange)?;
                let required = task(hunt.task)
                    .ok_or(GrizzlyRefusal::InvalidCatalogue)?
                    .required;
                if count == required {
                    phase += 1;
                } else if count > required {
                    return Err(GrizzlyRefusal::OutOfRange);
                }
            }
            (1, GrizzlyAction::BossKill { boss_id, .. }) if *boss_id == hunt.boss => phase += 1,
            (2, GrizzlyAction::ReportBoss(id))
                if *id == hunt.boss
                    && source_after(boss(*id).ok_or(GrizzlyRefusal::InvalidBoss)?.storage)
                        == GRIZZLY.boss_reported =>
            {
                if hunt.promotion && source_after(PROMOTION_STORAGE) < 0 {
                    reported = 1;
                } else {
                    phase += 1;
                }
            }
            (2, GrizzlyAction::Promote)
                if hunt.promotion && reported == 1 && source_after(PROMOTION_STORAGE) >= 0 =>
            {
                phase += 1
            }
            _ => {}
        }
    }
    if phase != read(PHASE) {
        count = 0;
        reported = 0;
    }
    for (track, after) in TRACKS.into_iter().zip([phase, count, reported]) {
        let before = read(track);
        if before != after {
            transition.changes.push(QuestTrackChange {
                track: track.into(),
                before,
                after,
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn future_hunt_kills_do_not_pay_an_earlier_campaign_stage() -> Result<(), GrizzlyRefusal> {
        let state = GrizzlyState::from([(PHASE.into(), 1), (COUNT.into(), 299)]);
        let mut unrelated = GrizzlyTransition::default();
        observe(
            &state,
            &GrizzlyAction::KillCreature {
                task_id: 4,
                creature: "oteryn:creature.carniphila".into(),
                observed_revision: 8,
            },
            &mut unrelated,
        )?;
        assert!(unrelated.changes.is_empty());
        let mut matching = GrizzlyTransition::default();
        observe(
            &state,
            &GrizzlyAction::KillCreature {
                task_id: 1,
                creature: "oteryn:creature.crocodile".into(),
                observed_revision: 8,
            },
            &mut matching,
        )?;
        assert_eq!(
            matching.changes,
            [
                QuestTrackChange {
                    track: PHASE.into(),
                    before: 1,
                    after: 2
                },
                QuestTrackChange {
                    track: COUNT.into(),
                    before: 299,
                    after: 0
                },
            ]
        );
        Ok(())
    }

    #[test]
    fn promotion_without_the_ordered_deathbine_report_cannot_advance() -> Result<(), GrizzlyRefusal>
    {
        let mut state = GrizzlyState::from([(PHASE.into(), 6)]);
        let mut promotion = GrizzlyTransition::default();
        promotion.changes.push(QuestTrackChange {
            track: storage_track(PROMOTION_STORAGE),
            before: -1,
            after: 0,
        });
        observe(&state, &GrizzlyAction::Promote, &mut promotion)?;
        assert!(!promotion.changes.iter().any(|c| c.track == PHASE));
        state.insert(REPORTED.into(), 1);
        observe(&state, &GrizzlyAction::Promote, &mut promotion)?;
        assert!(
            promotion
                .changes
                .iter()
                .any(|c| c.track == PHASE && c.after == 7)
        );
        Ok(())
    }
}
