use super::*;
use crate::domain::character_build::cumulative_progress;
use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};

#[test]
fn offline_training_uses_the_rate_at_settlement() -> Result<(), DurabilityError> {
    const START: i64 = 1_788_494_400; // September 4, 04:00 UTC.
    const END: i64 = 1_788_753_600; // September 7, 04:00 UTC (exclusive).
    const SECONDS: u32 = 600;

    let schedule = Schedule::parse(
        r#"{"events":[{"name":"double skill","startdate":"09/04/2026","enddate":"09/07/2026",
            "starthour":"04:00","endhour":"03:59:59","ingame":{"skillrate":200}}]}"#,
    )
    .map_err(unavailable)?;
    let _clock = test_clock::set(schedule, START);
    let context = TrainingContext {
        rates: Arc::new(
            TrainingRates::from_json(include_bytes!(
                "../../../../../../rulesets/training/crystal-201189f-v1.json"
            ))
            .map_err(unavailable)?,
        ),
        formula: CompiledTrainingFormula::from_profile(
            include_bytes!(
                "../../../../../../tools/content-schema/native-gameplay/build-training.json"
            ),
            "training-event",
        )
        .map_err(unavailable)?,
        progression: None,
    };
    let before = DurableBuildState::new("sorcerer", (0, 0), [(10, 0); 7]).map_err(unavailable)?;
    let baseline = context
        .rates
        .offline_gain("sorcerer", 0, SECONDS)
        .map_err(unavailable)?;
    assert_eq!(baseline, 300);
    for (settled_at, expected) in [
        (START - 1, baseline),
        (START, baseline * 2),
        (END - 1, baseline * 2),
        (END, baseline),
    ] {
        let after = settle_offline_gain(&before, &context, 0, settled_at, SECONDS)?;
        let (level, tries) = after.magic();
        assert_eq!(
            cumulative_progress(level, tries, 0, |level| {
                context.formula.required("sorcerer", 0, level)
            }),
            expected,
            "settled_at={settled_at}"
        );
    }
    Ok(())
}
