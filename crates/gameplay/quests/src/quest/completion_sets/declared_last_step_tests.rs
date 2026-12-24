//! A claim-set quest whose story declares its own last step.

use std::collections::BTreeMap;

/// The only claim-set quest whose authored story declares its own last step.
pub(super) const STORY_COMPLETED: &str = "oteryn:quest.dreamer_s_challenge_quest";

#[test]
fn declared_last_step_completes_with_or_without_the_chests() -> Result<(), String> {
    let lowered = super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|e| format!("{e:?}"))?;
    let catalogue = lowered.catalogue();
    let declared: Vec<_> = catalogue
        .transitions
        .values()
        .filter(|step| step.completes && catalogue.completion_sets.contains_key(&step.quest))
        .map(|step| (step.quest.as_str(), step.key.as_str()))
        .collect();
    assert_eq!(
        declared,
        [(
            STORY_COMPLETED,
            "oteryn:quest-reward/dreamers-challenge/report"
        )]
    );
    let report = catalogue.transition(declared[0].1).ok_or("report")?;
    let chest = catalogue
        .transition("oteryn:quest-transition/quest/u7_9/dreamers_challenge/chests_wine/chest")
        .ok_or("chest")?;
    let chests: BTreeMap<String, i64> = catalogue
        .completion_tracks(STORY_COMPLETED)
        .map(|track| (track.to_owned(), 1))
        .collect();
    assert_eq!(chests.len(), 4);
    for stored in [&BTreeMap::new(), &chests] {
        assert!(catalogue.completes_after_claim_sets(report, stored, &[]));
        assert!(!catalogue.completes_after_claim_sets(chest, stored, &[]));
    }
    Ok(())
}
