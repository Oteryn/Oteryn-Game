use super::*;
use crate::gameplay_transport::actor_spell::test_runtime::runtime_with_capacity;

#[test]
fn phased_roster_accepts_carrier_limit_and_rejects_one_more() -> Result<(), String> {
    // stage_quest_entry admits up to sixteen monsters in a phased encounter.
    const LIMIT: usize = 16;
    let (mut runtime, _, session) = runtime_with_capacity(5, LIMIT + 2);
    let origin = Origin::new(
        [1; 16],
        QuestCause::Step(CommandRef::new(
            session,
            CommandId::new(1).map_err(|e| format!("{e:?}"))?,
        )),
        [2; 32],
        "fixture",
        1,
    );
    let mut actors = Vec::new();
    for index in 0..=LIMIT {
        actors.push(
            runtime
                .admit_encounter_actor(
                    "creature:rat",
                    20,
                    MovementLocalPosition {
                        x: i32::try_from(index).map_err(|e| e.to_string())?,
                        y: 1000,
                        floor: 7,
                    },
                )
                .map_err(|e| format!("{e:?}"))?,
        );
    }
    let pool = Cohorts::default();
    let reserve = || pool.reserve(&runtime, "fixture", origin.clone());
    let mut reservation = reserve().map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        reservation.publish(&runtime, actors.clone()),
        Err(UseDisposition::Rejected)
    );
    actors.truncate(LIMIT);
    assert_eq!(reservation.publish(&runtime, actors.clone()), Ok(()));
    assert_eq!(
        reservation.publish(&runtime, actors),
        Err(UseDisposition::Rejected)
    );
    assert!(matches!(reserve(), Err(UseDisposition::Occupied)));
    Ok(())
}
