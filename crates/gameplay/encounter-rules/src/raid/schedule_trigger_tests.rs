use super::*;
use oteryn_gameplay_content::content::ProductionKey;
use oteryn_protocol_oteryn::WorldId;

#[test]
fn manual_raid_trigger_advances_runner_without_a_scheduler_roll()
-> Result<(), Box<dyn std::error::Error>> {
    let key = ProductionKey::new("raid:badger")?;
    let catalogue = RaidCatalogue::embedded()?;
    let raid = catalogue.get(&key).ok_or("badger raid missing")?;
    let world = WorldId::decode(&[1, 2, 3, 4, 5, 6, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1])?;
    let firing = [1, 2, 3, 4, 5, 6, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2];
    let bundle = [7; 32];
    let selected = raid.select(bundle, firing)?;
    let schedule = RaidSchedule::initial(1, 0)?;
    let now_ms = schedule.next_check_at_ms - 1;
    let transition = schedule.plan(
        world,
        &key,
        &selected.definition,
        RaidAction::Trigger {
            now_ms,
            firing_id: firing,
            bundle_digest: bundle,
        },
    )?;
    let after = transition.after();
    assert_eq!(after.check_ordinal, schedule.check_ordinal);
    assert_eq!(after.revision, schedule.revision + 1);
    let admitted = after.latest_firing.as_ref().ok_or("no manual firing")?;
    assert_eq!(admitted.firing_id, firing);
    let cursor = RaidRunCursor { committed_steps: 0 };
    let first_due = admitted.fired_at_ms + i64::from(selected.definition.waves[0].delay_ms);
    assert!(
        cursor
            .next_due(&selected.definition, admitted.fired_at_ms, first_due - 1)?
            .is_none()
    );
    let step = cursor
        .next_due(&selected.definition, admitted.fired_at_ms, first_due)?
        .ok_or("manual firing never became due")?;
    assert!(matches!(step.action, RaidRunAction::SpawnWave { .. }));
    let duplicate = after.plan(
        world,
        &key,
        &selected.definition,
        RaidAction::Trigger {
            now_ms: now_ms + 1,
            firing_id: firing,
            bundle_digest: bundle,
        },
    )?;
    assert_eq!(duplicate.before(), duplicate.after());
    let completed = after.plan(
        world,
        &key,
        &selected.definition,
        RaidAction::Close {
            now_ms: admitted.deadline_ms,
        },
    )?;
    let repeat = completed.after().plan(
        world,
        &key,
        &selected.definition,
        RaidAction::Trigger {
            now_ms: admitted.deadline_ms + 1,
            firing_id: firing,
            bundle_digest: bundle,
        },
    )?;
    assert_eq!(repeat.before(), repeat.after());
    Ok(())
}
