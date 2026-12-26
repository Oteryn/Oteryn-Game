//! Extend admission with an immutable resolved World source, preserving published owners.
use super::*;

// Existing native readers can supply the entire embedded source, including
// both paid coffin routes. The unpublished subset keeps its document bound.
const MAX_RESOLVED_CALLBACKS: usize = world_callbacks::MAX_EMBEDDED_CALLBACKS;

pub(in crate::quest) fn gated_world_operations<'a>(
    callbacks: impl Iterator<Item = &'a world_callbacks::Callback>,
) -> Result<Vec<QuestTransition>, String> {
    callbacks
        .filter_map(|callback| match world_callbacks::gated_binding(callback) {
            Ok(Some(_)) => Some(world_callbacks::primary_transition(callback)),
            Ok(None) => None,
            Err(error) => Some(Err(error)),
        })
        .collect()
}

pub fn validate_resolved_world(
    catalogue: &super::super::QuestStateCatalogue,
    transition: &QuestTransition,
    world_context: bool,
    callbacks: &[world_callbacks::Callback],
) -> Result<(), String> {
    let published = registry()?;
    // Published transitions also require a structurally valid supplied registry.
    // The catalogue composition and its embedded fallback are already validated.
    let composed = catalogue.authored_world_callbacks();
    let exact_composed = composed.is_some_and(|registered| std::ptr::eq(registered, callbacks));
    if !exact_composed
        && (callbacks.len() > MAX_RESOLVED_CALLBACKS
            || callbacks
                .iter()
                .map(|callback| &callback.key)
                .collect::<BTreeSet<_>>()
                .len()
                != callbacks.len()
            || callbacks
                .iter()
                .filter(|callback| !published.owners.contains_key(&callback.key))
                .count()
                > world_callbacks::MAX_CALLBACKS)
    {
        let registered = match composed {
            Some(registered) => registered,
            None => world_callbacks::embedded_callbacks()?,
        };
        if registered != callbacks {
            return Err("resolved World source bounds".into());
        }
    }
    if published.owners.contains_key(&transition.key) {
        return validate_for_catalogue(catalogue, transition, world_context);
    }
    let mut authored_tracks = BTreeSet::new();
    if let Some(bindings) = &catalogue.authored_bindings {
        for quest in &bindings.source.quests {
            authored_tracks.extend(quest.tracks.iter().map(|track| &track.key));
            for stage in &quest.stages {
                if stage.owns_transition(&transition.key) {
                    return validate_for_catalogue(catalogue, transition, world_context);
                }
            }
        }
    }
    let derived;
    let operations = if let Some(bindings) = catalogue
        .authored_bindings
        .as_ref()
        .filter(|_| exact_composed)
    {
        // The immutable composed source only adds authored callbacks to the published set.
        &bindings.gated_world_operations
    } else {
        derived = gated_world_operations(
            callbacks
                .iter()
                .filter(|callback| !published.owners.contains_key(&callback.key)),
        )?;
        &derived
    };
    let mut owned = None;
    let mut protected = BTreeSet::new();
    for operation in operations {
        if published.owners.contains_key(&operation.key) {
            continue;
        }
        protected.extend(
            operation
                .effects
                .iter()
                .filter(|e| changes(e.effect))
                .map(|e| &e.track),
        );
        if operation.key == transition.key && owned.replace(operation).is_some() {
            return Err("ambiguous resolved World owner".into());
        }
    }
    if let Some(operation) = owned {
        if !world_context
            || operation != transition
            || transition.effects.iter().any(|e| {
                published.protected_tracks.contains(&e.track) || authored_tracks.contains(&e.track)
            })
        {
            return Err("resolved World operation or context mismatch".into());
        }
        return Ok(());
    }
    if transition
        .effects
        .iter()
        .any(|e| changes(e.effect) && protected.contains(&e.track))
    {
        return Err("renamed resolved World owner".into());
    }
    validate_for_catalogue(catalogue, transition, world_context)
}

#[cfg(test)]
#[path = "resolved_world_tests.rs"]
mod tests;
