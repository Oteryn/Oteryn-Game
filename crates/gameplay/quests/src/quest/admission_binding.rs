//! Registered bound transition ownership, including rejection of stripped/renamed aliases.
use super::{QuestEffectKind, QuestTransition, reward_callbacks, world_callbacks};
use crate::r4_entries::{R4_SHARED_WORLD_TRACKS, parse_rows};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{LazyLock, OnceLock};

mod resolved_world;
mod shared_world;
pub(super) use resolved_world::gated_world_operations;
pub use resolved_world::validate_resolved_world;

struct Owner {
    transition: QuestTransition,
    world: bool,
}
struct Registry {
    owners: BTreeMap<String, Owner>,
    protected_tracks: BTreeSet<String>,
}

fn changes(kind: QuestEffectKind) -> bool {
    !matches!(kind, QuestEffectKind::Add(0))
}

pub(super) fn check() -> Result<(), String> {
    registry().map(|_| ())
}

fn registry() -> Result<&'static Registry, String> {
    static REGISTRY: OnceLock<Result<Registry, String>> = OnceLock::new();
    REGISTRY
        .get_or_init(|| {
            let mut registry = Registry {
                owners: BTreeMap::new(),
                protected_tracks: BTreeSet::new(),
            };
            let mut add = |transition: QuestTransition, world, protect| -> Result<(), String> {
                if protect {
                    registry.protected_tracks.extend(
                        transition
                            .effects
                            .iter()
                            .filter(|effect| changes(effect.effect))
                            .map(|effect| effect.track.clone()),
                    );
                }
                if registry
                    .owners
                    .insert(transition.key.clone(), Owner { transition, world })
                    .is_some()
                {
                    return Err("duplicate bound owner".into());
                }
                Ok(())
            };
            for callback in reward_callbacks::load()? {
                // Reserve held source keys without assigning them writer authority.
                let protect = !reward_callbacks::phantom_army_source_only(&callback.key)
                    && reward_callbacks::gated_binding(&callback)?.is_some();
                add(
                    reward_callbacks::primary_transition(&callback)?,
                    callback.world_claim.is_some(),
                    protect,
                )?;
            }
            for transition in super::completion_sets::mint_transitions()? {
                add(transition, false, true)?;
            }
            let shared_world = shared_world::catalogue()?;
            for callback in world_callbacks::load()? {
                let protect = world_callbacks::gated_binding(&callback)?.is_some()
                    || callback.operation_count() > 0;
                let transition = if callback.key == super::rotten_blood::SACRIFICE {
                    super::rotten_blood::altar_transition()
                } else if let Some(operation) = shared_world.transition(&callback.key) {
                    operation.clone()
                } else {
                    world_callbacks::primary_transition(&callback)?
                };
                add(transition, true, protect)?;
            }
            // Native death writes share tracks with bound NPC trial stages.
            // Their specialised writer already requires an exact native-death proof.
            for counter in super::native_kills::registered_counters()? {
                // The complete exact transition still owns the gate proof.
                // Its EQ1/SET1 authored predecessor is a no-op, not a new
                // writer authority over the predecessor's own preparation.
                add(counter.transition(), false, false)?;
            }
            // M24 source deaths may share questline tracks with existing NPC
            // stages. Register the exact canonical operation; the writer also
            // requires its independently fenced native-death context.
            for rule in super::source_deaths::rules().map_err(str::to_owned)? {
                add(rule.transition()?, false, false)?;
            }
            // Death objectives also read NPC-owned predecessor tracks. Preserve
            // their exact canonical kill operation rather than treating it as
            // an unregistered alias of the NPC writer.
            for objective in super::death_objectives::load()? {
                add(objective.transition(), false, false)?;
            }
            // Kesar's real final report shares the mission track protected by
            // Fugue's native kill. Only its complete gated operation may finish it.
            add(super::hero_of_bounac::transition(), false, true)?;
            for transition in super::hero_of_bounac::siege_transitions() {
                add(transition, false, true)?;
            }
            // Rottin's accepted dialogue resets the counter protected by the wall actions.
            add(
                super::classic_dialogue::rottin_wall_reset_transition()?,
                false,
                false,
            )?;
            // These donor dialogue transitions open tracks used by the
            // authored animal and Fairy Treasure callbacks.
            for transition in super::threatened_dreams::shared_transitions()? {
                add(transition, false, false)?;
            }
            // Ezebeth's and Rapanaio's stages share mission tracks with World-bound callbacks.
            for transition in super::dark_trails::transitions(&super::dark_trails::load()?)? {
                add(transition, false, false)?;
            }
            for transition in super::isle_of_evil::transitions()? {
                add(transition, false, false)?;
            }
            // Scrutinon and Spectulus share the visitor track with the world shortcuts.
            let liquid = super::liquid_black::source_state("liquid-black")?;
            for key in [super::liquid_black::START, super::liquid_black::ACCESS] {
                let transition = liquid
                    .catalogue()
                    .transition(key)
                    .ok_or_else(|| format!("missing Liquid Black operation {key}"))?;
                add(transition.clone(), false, false)?;
            }
            // Jack's NPC writes share the questline with the bound Zelos passage.
            let grave_danger = super::grave_danger::source_state("grave-danger")?;
            for key in [super::grave_danger::START, super::grave_danger::ACCESS] {
                let transition = grave_danger
                    .catalogue()
                    .transition(key)
                    .ok_or_else(|| format!("missing Grave Danger operation {key}"))?;
                add(transition.clone(), false, false)?;
            }
            // Jerom's start shares the questline with his necklace reward.
            for transition in super::classic_dialogue::troll_sabotage_starts()? {
                add(transition, false, false)?;
            }
            // The Sleeping Dragon's last reply shares the Wrath tracks with its World callbacks.
            add(super::wrath_sleeping_dragon::completion(), false, false)?;
            // The repeat Guardian report consumes the same energies as the one-time reward.
            add(super::fire_feathered_native::completion(), false, false)?;
            // The level-gated reconciliation NPC protects the qualification track that the
            // two Makeshift item uses advance.
            for key in [
                reward_callbacks::MAKESHIFT_BASE_USE,
                reward_callbacks::MAKESHIFT_FINAL_USE,
            ] {
                let transition = reward_callbacks::makeshift_item_transition(key)
                    .ok_or_else(|| format!("missing Makeshift operation {key}"))?;
                add(transition, false, false)?;
            }
            add(super::arena_completion::transition()?, false, true)?;
            // The seasonal handover also checks an authored assignment. Its
            // dedicated writer supplies the World proof for these exact keys.
            for transition in super::autumn_vintage::transitions() {
                add(transition, false, false)?;
            }
            for recipe in super::timers::RECIPES {
                add(recipe.transition(), false, true)?;
            }
            registry
                .protected_tracks
                .insert(super::autumn_vintage::PROGRESS.into());
            registry.protected_tracks.extend(
                super::native_kills::registered_counters()?.map(|counter| counter.track.into()),
            );
            Ok(registry)
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// Bound owners must use their exact canonical operation. Removing the binding
/// does not release ownership of a protected track to the weaker generic writer.
pub fn validate(transition: &QuestTransition, world_context: bool) -> Result<(), String> {
    if reward_callbacks::phantom_army_source_only(&transition.key) {
        return Err("Phantom Army source callback is held".into());
    }
    if transition.quest == super::arena_completion::QUEST
        && transition.completes
        && transition != &super::arena_completion::transition()?
    {
        return Err("arena completion requires its native owner".into());
    }
    let registry = registry()?;
    if let Some(owner) = registry.owners.get(&transition.key) {
        if transition != &owner.transition || (owner.world && !world_context) {
            return Err("bound operation or physical context mismatch".into());
        }
    } else if transition.effects.iter().any(|effect| {
        matches!(
            effect.effect,
            QuestEffectKind::SetWithBinding { .. }
                | QuestEffectKind::AddWithBinding { .. }
                | QuestEffectKind::RaiseToWithBinding { .. }
                | QuestEffectKind::SetNowWithBinding { .. }
                | QuestEffectKind::AdvanceRewardClock { .. }
        ) || registry.protected_tracks.contains(&effect.track)
    }) {
        return Err("unregistered write to bound track".into());
    }
    Ok(())
}

/// Catalogue-scoped authored world owners remain immutable and cannot seize a
/// global owner's tracks or downgrade a registered native operation.
pub fn validate_for_catalogue(
    catalogue: &super::QuestStateCatalogue,
    transition: &QuestTransition,
    world_context: bool,
) -> Result<(), String> {
    let global = registry()?;
    if global.owners.contains_key(&transition.key) {
        return validate(transition, world_context);
    }
    let mut protected = BTreeSet::new();
    if let Some(bindings) = &catalogue.authored_bindings {
        for quest in &bindings.source.quests {
            if let Some(occurrence) = &quest.occurrence
                && transition.key
                    == super::shared_world_progress::save_event_restart_key(&quest.quest)
            {
                if world_context
                    || *transition != occurrence.transition()?
                    || transition.effects.iter().any(|effect| {
                        changes(effect.effect) && global.protected_tracks.contains(&effect.track)
                    })
                {
                    return Err("authored save restart or NPC context mismatch".into());
                }
                return Ok(());
            }
            for stage in &quest.stages {
                if stage.is_native_encounter() || !stage.owns_transition(&transition.key) {
                    continue;
                }
                if let Some(mut expected) = stage
                    .transitions(&quest.quest)?
                    .into_iter()
                    .find(|expected| expected.key == transition.key)
                {
                    let world = matches!(
                        stage.trigger,
                        super::authored_bindings::Trigger::MapUse { .. }
                            | super::authored_bindings::Trigger::StepIn { .. }
                    ) || match &stage.trigger {
                        super::authored_bindings::Trigger::NpcDialogue {
                            callback,
                            alternatives,
                        } => std::iter::once(callback.as_ref())
                            .chain(alternatives.iter())
                            .any(|reward| {
                                reward.key == transition.key && reward.world_claim.is_some()
                            }),
                        _ => false,
                    };
                    if let Some(occurrence) = &quest.occurrence {
                        occurrence.qualify(&mut expected);
                    }
                    if transition.effects.iter().any(|effect| {
                        changes(effect.effect)
                            && global.protected_tracks.contains(&effect.track)
                            && !shares_published_world_track(&transition.key, &effect.track)
                    }) {
                        return Err("authored operation changes a published owner's track".into());
                    }
                    return if world == world_context && transition == &expected {
                        Ok(())
                    } else {
                        Err("authored operation or physical context mismatch".into())
                    };
                }
            }
            protected.extend(quest.tracks.iter().map(|track| track.key.clone()));
        }
    }
    if transition
        .effects
        .iter()
        .any(|effect| protected.contains(effect.track.as_str()))
    {
        return Err("unregistered write to authored bound track".into());
    }
    validate(transition, world_context)
}

/// One row of `content/quests/shared-world-tracks`: authored routes and the tracks they share.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SharedRoute {
    #[serde(default)]
    transitions: Vec<String>,
    #[serde(default)]
    transition_prefixes: Vec<String>,
    tracks: Vec<String>,
}

static SHARED_ROUTES: LazyLock<Result<Vec<SharedRoute>, String>> = LazyLock::new(|| {
    let mut routes = Vec::new();
    let mut seen = BTreeSet::new();
    for (name, row) in parse_rows::<SharedRoute>(R4_SHARED_WORLD_TRACKS)? {
        if row.transitions.is_empty() == row.transition_prefixes.is_empty() || row.tracks.is_empty()
        {
            return Err(format!(
                "{name}: expected exact transitions or prefixes and tracks"
            ));
        }
        let prefixes = !row.transition_prefixes.is_empty();
        for key in row.transitions.iter().chain(&row.transition_prefixes) {
            for track in &row.tracks {
                if key.is_empty()
                    || track.is_empty()
                    || !seen.insert((prefixes, key.clone(), track.clone()))
                {
                    return Err(format!("{name}: empty or repeated shared route"));
                }
            }
        }
        routes.push(row);
    }
    Ok(routes)
});

/// The lookup cannot report an invalid document, so the loader refuses it first.
pub(super) fn check_shared_routes() -> Result<(), String> {
    SHARED_ROUTES.as_ref().map(|_| ()).map_err(Clone::clone)
}

fn shares_published_world_track(transition: &str, track: &str) -> bool {
    // These authored routes share progress with registered source programmes.
    // The caller still verifies the exact authored operation and its context.
    (transition == super::koshei_amulet::TOMB_SEAL && track == super::koshei_amulet::TRACK)
        || SHARED_ROUTES.as_ref().is_ok_and(|routes| {
            routes.iter().any(|route| {
                (route.transitions.iter().any(|key| key == transition)
                    || route
                        .transition_prefixes
                        .iter()
                        .any(|prefix| transition.starts_with(prefix)))
                    && route.tracks.iter().any(|key| key == track)
            })
        })
}

#[cfg(test)]
#[path = "admission_binding_tests.rs"]
mod tests;
