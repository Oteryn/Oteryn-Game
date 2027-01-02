//! Hunts started by participation itself, with a separate once-only chest claim.
use super::{Counter, table};
use crate::quest::QuestTrack;

pub(super) fn automatic(transition: &str) -> bool {
    table::get()
        .claims
        .iter()
        .any(|(_, key)| *key == transition)
}

pub fn claim_counter(claim: &str) -> Result<Option<&'static Counter>, String> {
    table::check()?;
    let Some((_, key)) = table::get().claims.iter().find(|(name, _)| *name == claim) else {
        return Ok(None);
    };
    super::counter(key)
        .map(Some)
        .ok_or_else(|| format!("missing claim counter {key}"))
}

pub(super) fn extend_tracks(tracks: &mut Vec<QuestTrack>) -> Result<(), String> {
    table::check()?;
    for counter in table::get()
        .counters
        .iter()
        .filter(|c| automatic(c.transition))
    {
        for (key, max) in [(counter.gate, 1), (counter.track, counter.maximum)] {
            if tracks.iter().any(|track| track.key == key) {
                return Err(format!("duplicate automatic hunt track {key}"));
            }
            tracks.push(QuestTrack {
                key: key.into(),
                quest: counter.quest.into(),
                initial: 0,
                min: 0,
                max,
            });
        }
    }
    Ok(())
}
