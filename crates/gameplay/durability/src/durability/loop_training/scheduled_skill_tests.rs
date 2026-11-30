use super::*;
use crate::domain::character_build::cumulative_progress;

#[test]
fn offline_settlement_weights_only_eligible_time_in_the_event_window() -> Result<(), DurabilityError> {
    const START: i64 = 1_788_494_400; // September 4, 04:00 UTC.
    const END: i64 = 1_788_753_600; // September 7, 04:00 UTC (exclusive).
    const SECONDS: u32 = 600;

    let context = TrainingContext {
        rates: Arc::new(TrainingRates::from_json(include_bytes!(
            "../../../../../../rulesets/training/crystal-201189f-v1.json"
        )).map_err(unavailable)?),
        formula: CompiledTrainingFormula::from_profile(include_bytes!(
            "../../../../../../tools/content-schema/native-gameplay/build-training.json"
        ), "training-event").map_err(unavailable)?,
        progression: None,
    };
    let before = DurableBuildState::new("sorcerer", (0, 0), [(10, 0); 7]).map_err(unavailable)?;
    let baseline = context.rates.offline_gain("sorcerer", 0, SECONDS).map_err(unavailable)?;
    assert_eq!(baseline, 300);
    for (eligible_start, expected) in [
        (START - 600, baseline),
        (START - 300, baseline * 3 / 2),
        (START, baseline * 2),
        (END - 300, baseline * 3 / 2),
        (END, baseline),
    ] {
        let after = settle_offline_gain(&before, &context, 0, (eligible_start - 600) * 1_000_000, SECONDS)?;
        let (level, tries) = after.magic();
        assert_eq!(cumulative_progress(level, tries, 0, |level| {
            context.formula.required("sorcerer", 0, level)
        }), expected);
    }
    Ok(())
}
