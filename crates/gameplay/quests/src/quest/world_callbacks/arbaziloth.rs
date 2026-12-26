//! Exact source contract for the stateless Arbaziloth party entry.
use super::{Callback, Document, EncounterPhase};

pub(super) const KEY: &str = "oteryn:quest-callback/nrwicked/arbaziloth";
pub(super) const DOCUMENT: &str =
    include_str!("../../../../../../content/quests/world-callbacks/nrwicked-arbaziloth.json");

pub(super) fn exact(candidate: &Callback) -> bool {
    if candidate.key != KEY
        || candidate
            .effects
            .encounter
            .as_ref()
            .and_then(|encounter| encounter.phase.as_ref())
            != Some(&EncounterPhase::Arbaziloth)
    {
        return false;
    }
    // Decode the typed witness directly because the public parser uses this predicate.
    let Ok(Document {
        schema: 1,
        callbacks,
        ..
    }) = serde_json::from_str(DOCUMENT)
    else {
        return false;
    };
    callbacks.as_slice() == std::slice::from_ref(candidate)
}

#[cfg(test)]
#[path = "arbaziloth_tests.rs"]
mod tests;
