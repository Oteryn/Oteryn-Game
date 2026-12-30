//! Keep a repeatable counter uncapped while its mission journal stops at the report stage.
use super::{Callback, QuestEffect, QuestEffectKind, QuestTransition};
use crate::quest::QuestTrack;

pub(super) fn lower(callback: &Callback, effects: &mut [QuestEffect]) -> Result<(), String> {
    let Some(maximum) = callback.effects.counter_journal_limit else {
        return Ok(());
    };
    if let [counter, journal] = effects
        && matches!(
            counter.effect,
            QuestEffectKind::AddWithBinding { delta: 1, .. }
        )
        && journal.effect == QuestEffectKind::Add(0)
        && callback.requires_world_admission
        && callback.storage[0].minimum == 0
        && callback.storage[0].maximum >= i64::from(maximum)
        && callback.storage[1].minimum == 1
        && callback.storage[1].maximum == i64::from(maximum)
        && maximum > 1
    {
        journal.effect = QuestEffectKind::HuntMissionProgress {
            kill_counter: 0,
            maximum,
        };
        return Ok(());
    }
    Err(format!("invalid counter journal {}", callback.key))
}

// A character may have a partial journal from before the counter existed.
// The journal starts at one, so its old stage already includes today's increment.
pub(in crate::quest) fn next(
    transition: &QuestTransition,
    current: &[(&QuestTrack, i64)],
    effect: &QuestEffect,
    before: i64,
) -> Option<i64> {
    let next = before.checked_add(1)?;
    if let [counter, journal, ..] = transition.effects.as_slice()
        && counter.track == effect.track
        && matches!(
            journal.effect,
            QuestEffectKind::HuntMissionProgress {
                kill_counter: 0,
                ..
            }
        )
    {
        return Some(next.max(current.get(1)?.1));
    }
    Some(next)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    #[test]
    fn repairs_preserve_legacy_credit_and_run_past_the_journal_limit() -> Result<(), String> {
        let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let transition = catalogue
            .transition("oteryn:quest-callback/oramond/sewer-repair-33525-31917-9")
            .ok_or("missing repair")?;
        let counter = &transition.effects[0].track;
        let stage = &transition.effects[1].track;
        for (bank, mission, expected, journal) in [
            (0, 1, 1, 2),
            (0, 20, 20, 21),
            (0, 21, 21, 21),
            (20, 21, 21, 21),
            (1, 1, 2, 3),
            (39, 21, 40, 21),
        ] {
            let stored = BTreeMap::from([(counter.clone(), bank), (stage.clone(), mission)]);
            let result = catalogue
                .evaluate(transition, &stored, 0)
                .map_err(|err| format!("{err:?}"))?;
            assert_eq!(result[0].after, expected);
            assert_eq!(result[1].after, journal);
        }
        let done = BTreeMap::from([(counter.clone(), 1), (stage.clone(), 22)]);
        assert!(catalogue.evaluate(transition, &done, 0).is_err());
        Ok(())
    }
}
