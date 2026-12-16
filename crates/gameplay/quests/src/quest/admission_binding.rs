//! Registered bound transition ownership, including rejection of stripped/renamed aliases.
use super::{QuestEffectKind, QuestTransition, reward_callbacks, world_callbacks};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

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
            add(super::arena_completion::transition()?, false, true)?;
            for recipe in super::timers::RECIPES {
                add(recipe.transition(), false, true)?;
            }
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

fn shares_published_world_track(transition: &str, track: &str) -> bool {
    // These authored routes share progress with registered source programmes.
    // The caller still verifies the exact authored operation and its context.
    match transition {
        "oteryn:quest-callback/alawars-vault-cross-open-magic-wall" => {
            track == "oteryn:quest-progress/alawars-vault/lever"
        }
        "oteryn:quest-callback/paradox-tower/native-skulls" => matches!(
            track,
            "oteryn:quest-progress/first_paradox_access"
                | "oteryn:quest-progress/quest/u7_24/the_paradox_tower/the_feared_hugo"
                | "oteryn:quest-progress/quest/u7_24/the_paradox_tower/mathemagics"
        ),
        "oteryn:quest-callback/authored-bewitched/ward"
        | "oteryn:quest-callback/authored-bewitched/finish" => {
            track == "oteryn:quest-progress/authored/bewitched/defense"
        }
        "oteryn:quest-transition/native-kills/authored-bewitched-bane-bringer" => matches!(
            track,
            "oteryn:quest-progress/authored/bewitched/defense"
                | "oteryn:quest-progress/authored/bewitched/bane-bringer"
        ),
        super::koshei_amulet::TOMB_SEAL => track == super::koshei_amulet::TRACK,
        key if key.starts_with("oteryn:quest-reward/the-thieves-guild/")
            || key.starts_with("oteryn:quest-callback/the-thieves-guild/") =>
        {
            matches!(
                track.strip_prefix("oteryn:quest-progress/quest/u8_2/the_thieves_guild_quest/"),
                Some("mission02" | "mission06" | "mission08")
            )
        }
        key if key.starts_with("oteryn:quest-reward/explorer-society/")
            || key.starts_with("oteryn:quest-callback/explorer-society/") =>
        {
            matches!(
                track.strip_prefix("oteryn:quest-progress/quest/u7_6/explorer_society/"),
                Some(
                    "quest_line"
                        | "joining_the_explorers"
                        | "the_ice_delivery"
                        | "the_butterfly_hunt"
                        | "the_plant_collection"
                        | "the_lizard_urn"
                        | "the_elven_poetry"
                )
            )
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thieves_guild_journey_requires_exact_operations_and_context() -> Result<(), String> {
        use super::super::authored_bindings::Trigger;
        let source = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = source.catalogue();
        let guild = catalogue
            .authored_bindings()
            .and_then(|b| {
                b.quests
                    .iter()
                    .find(|q| q.quest == "oteryn:quest.the_thieves_guild_quest")
            })
            .ok_or("guild binding")?;
        let mut errors = Vec::new();
        for stage in &guild.stages {
            let world = matches!(
                &stage.trigger,
                Trigger::MapUse { .. } | Trigger::StepIn { .. }
            );
            for expected in stage.transitions(&guild.quest)? {
                let transition = catalogue
                    .transition(&expected.key)
                    .ok_or("guild transition")?;
                if let Err(error) = validate_for_catalogue(catalogue, transition, world) {
                    errors.push((expected.key, error));
                }
                assert!(validate_for_catalogue(catalogue, transition, !world).is_err());
            }
        }
        assert!(errors.is_empty(), "{errors:?}");
        Ok(())
    }

    #[test]
    fn koshei_tomb_seal_shares_the_active_reward_door_track_with_its_exact_owner()
    -> Result<(), String> {
        let source = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = source.catalogue();
        let seal = catalogue
            .transition(super::super::koshei_amulet::TOMB_SEAL)
            .ok_or("authored Koshei tomb seal")?;
        validate_for_catalogue(catalogue, seal, false)?;
        assert!(validate_for_catalogue(catalogue, seal, true).is_err());

        let mut alias = seal.clone();
        alias.key.push_str("-alias");
        assert!(validate_for_catalogue(catalogue, &alias, false).is_err());
        let mut changed = seal.clone();
        changed
            .effects
            .retain(|effect| effect.track == super::super::koshei_amulet::TRACK);
        assert!(validate_for_catalogue(catalogue, &changed, false).is_err());
        Ok(())
    }

    #[test]
    fn death_objectives_keep_their_exact_registered_operations() -> Result<(), String> {
        let source = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        for objective in super::super::death_objectives::load()? {
            let transition = source
                .catalogue()
                .transition(&objective.key)
                .ok_or("canonical death objective")?;
            assert_eq!(transition, &objective.transition());
            validate_for_catalogue(source.catalogue(), transition, false)?;
            let mut stripped = transition.clone();
            stripped.effects[0].from = super::super::QuestComparison::Any;
            assert!(validate_for_catalogue(source.catalogue(), &stripped, false).is_err());
        }
        Ok(())
    }

    #[test]
    fn embedded_reward_operations_match_their_registered_owners() -> Result<(), String> {
        let lowered = super::super::loader::load_embedded_quest_state("owner-consistency")
            .map_err(|error| format!("{error:?}"))?;
        for callback in reward_callbacks::load()? {
            let catalogue = lowered.catalogue();
            let transition = catalogue.transition(&callback.key);
            let expected = reward_callbacks::primary_transition(&callback)?;
            if reward_callbacks::phantom_army_source_only(&callback.key) {
                assert!(
                    transition.is_none(),
                    "held source callback {}",
                    callback.key
                );
                assert_eq!(
                    validate_for_catalogue(catalogue, &expected, false),
                    Err("Phantom Army source callback is held".into())
                );
                continue;
            }
            let transition =
                transition.ok_or_else(|| format!("missing reward {}", callback.key))?;
            assert_eq!(*transition, expected, "{}", callback.key);
            validate(transition, callback.world_claim.is_some())?;
            if callback.world_claim.is_some() {
                assert!(
                    validate(transition, false).is_err(),
                    "World claim requires its registered context: {}",
                    callback.key
                );
            }
        }
        Ok(())
    }

    #[test]
    fn kesar_final_report_keeps_exact_gate_and_rejects_stripped_aliases() -> Result<(), String> {
        let source = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let original = source
            .catalogue()
            .transition(super::super::hero_of_bounac::COMPLETE)
            .ok_or("canonical Kesar final report")?;
        assert_eq!(original, &super::super::hero_of_bounac::transition());
        validate_for_catalogue(source.catalogue(), original, false)?;

        let mut changed = original.clone();
        changed.effects[0].from = super::super::QuestComparison::Any;
        assert!(validate(&changed, false).is_err());
        let mut changed = original.clone();
        changed.effects[0].effect = QuestEffectKind::Set(6);
        assert!(validate(&changed, false).is_err());
        let mut changed = original.clone();
        changed.completes = false;
        assert!(validate(&changed, false).is_err());
        let mut changed = original.clone();
        changed.key.push_str("-alias");
        assert!(validate(&changed, false).is_err());
        changed.effects.remove(0);
        assert!(
            validate(&changed, false).is_err(),
            "stripping the mission gate cannot open Augustin's door"
        );
        Ok(())
    }

    #[test]
    fn specialized_altar_owner_preserves_the_registered_increment() -> Result<(), String> {
        let mut transition =
            world_callbacks::primary_transition(&super::super::rotten_blood::altar_callback())?;
        transition.effects[0].effect = QuestEffectKind::Add(1);
        validate(&transition, true)?;
        assert!(validate(&transition, false).is_err());
        transition.effects[0].effect = QuestEffectKind::Set(1);
        assert!(validate(&transition, true).is_err());
        Ok(())
    }

    #[test]
    fn canonical_trial_stages_can_reset_protected_native_counters() -> Result<(), String> {
        let callbacks = reward_callbacks::load()?;
        let mut checked = 0;
        for callback in callbacks
            .iter()
            .filter(|callback| callback.key.contains("l12-"))
        {
            let original = reward_callbacks::primary_transition(callback)?;
            validate(&original, false)?;
            let mut changed = original;
            changed.completes = !changed.completes;
            assert!(validate(&changed, false).is_err());
            checked += 1;
        }
        assert!(
            checked >= 3,
            "all chosen trial programmes retain exact owners"
        );
        Ok(())
    }

    #[test]
    fn native_deaths_keep_their_exact_registered_counter_operation() -> Result<(), String> {
        for counter in super::super::native_kills::counters() {
            let original = counter.transition();
            validate(&original, false)?;
            assert!(!original.effects.is_empty());
            // Terminal settlements can have one effect; every registered
            // operation, including the gate of an ordinary counter, is exact.
            for index in 0..original.effects.len() {
                let mut changed = original.clone();
                changed.effects[index].effect = QuestEffectKind::Add(2);
                assert_ne!(
                    changed.effects[index].effect,
                    original.effects[index].effect
                );
                assert!(validate(&changed, false).is_err());
            }
            let mut alias = original;
            alias.key.push_str("-shadow");
            assert!(validate(&alias, false).is_err());
        }
        Ok(())
    }

    #[test]
    fn monotone_effect_cannot_replace_or_strip_a_registered_physical_operation()
    -> Result<(), String> {
        let callback = world_callbacks::load()?
            .into_iter()
            .find(|c| c.key.ends_with("/paradox-food-four"))
            .ok_or("physical consumer")?;
        let original = world_callbacks::primary_transition(&callback)?;
        let QuestEffectKind::AddWithBinding { binding, .. } = original.effects[0].effect else {
            return Err("bound source operation".into());
        };
        let mut changed = original.clone();
        changed.effects[0].effect = QuestEffectKind::RaiseToWithBinding { value: 1, binding };
        assert!(
            validate(&changed, true).is_err(),
            "copied binding does not authorize a different effect"
        );
        changed.key.push_str("-shadow");
        assert!(
            validate(&changed, true).is_err(),
            "unregistered bound raise is refused"
        );
        changed.effects[0].effect = QuestEffectKind::RaiseTo(1);
        assert!(
            validate(&changed, true).is_err(),
            "stripping the raise binding cannot release track ownership"
        );
        Ok(())
    }

    #[test]
    fn physical_owner_checks_context_and_complete_operation() -> Result<(), String> {
        let callback = world_callbacks::load()?
            .into_iter()
            .find(|callback| callback.key.ends_with("/paradox-food-four"))
            .ok_or("physical consumer")?;
        let original = world_callbacks::primary_transition(&callback)?;
        assert!(matches!(
            original.effects[0].effect,
            QuestEffectKind::AddWithBinding { delta: 1, .. }
        ));
        assert!(validate(&original, false).is_err());
        validate(&original, true)?;
        let mut changed = original.clone();
        changed.completes = true;
        assert!(validate(&changed, true).is_err());
        let mut changed = original;
        changed.key.push_str("-shadow");
        changed.effects[0].effect = QuestEffectKind::Add(1);
        assert!(validate(&changed, true).is_err());
        Ok(())
    }

    #[test]
    fn registered_track_cannot_be_renamed_and_stripped() -> Result<(), String> {
        let callback = reward_callbacks::load()?
            .into_iter()
            .find(|callback| callback.key == "oteryn:quest-reward/l6-paradox-oldrak")
            .ok_or("gated consumer")?;
        let original = reward_callbacks::primary_transition(&callback)?;
        validate(&original, false)?;
        let mut changed = original.clone();
        changed.key = "oteryn:quest-transition/fixture-shadow".into();
        for effect in &mut changed.effects {
            if let QuestEffectKind::SetWithBinding { value, .. } = effect.effect {
                effect.effect = QuestEffectKind::Set(value);
            }
        }
        assert!(validate(&changed, false).is_err());
        changed.effects[0].effect = QuestEffectKind::Add(0);
        changed.completes = true;
        assert!(
            validate(&changed, false).is_err(),
            "an alias cannot pin or complete bound state through a no-op"
        );
        let mut changed = original;
        changed.effects[0].from = super::super::QuestComparison::Between(-10, 10);
        assert!(
            validate(&changed, false).is_err(),
            "bound bytes alone do not authorize altered conditions"
        );
        Ok(())
    }
    #[test]
    fn room_progress_is_bound_while_source_timer_keeps_its_owner() -> Result<(), String> {
        let callback = world_callbacks::load()?
            .into_iter()
            .find(|c| c.key == "oteryn:quest-callback/ancient-tombs-diprath-room")
            .ok_or("room owner")?;
        let room = world_callbacks::primary_transition(&callback)?;
        assert!(matches!(
            room.effects[0].effect,
            QuestEffectKind::RaiseToWithBinding { value: 3, .. }
        ));
        assert!(
            validate(&room, false).is_err(),
            "room progress requires physical context"
        );
        validate(&room, true)?;
        let mut shadow = room.clone();
        shadow.key.push_str("-shadow");
        shadow.effects[0].effect = QuestEffectKind::RaiseTo(3);
        assert!(
            validate(&shadow, true).is_err(),
            "renaming and stripping cannot release timer track ownership"
        );
        let timer =
            super::super::timers::recipe("oteryn:quest-timer/ancient-tombs-diprath-treasure")
                .ok_or("timer owner")?
                .transition();
        assert_eq!(room.effects[0].track, timer.effects[0].track);
        validate(&timer, false)?;
        Ok(())
    }
    #[test]
    fn collector_shared_world_operations_keep_their_canonical_owner() -> Result<(), String> {
        let empty =
            super::super::QuestStateCatalogue::new("collector-owner", Vec::new(), Vec::new())
                .map_err(|error| format!("{error:?}"))?;
        let source = super::super::shared_world_progress::extend(empty)?;
        let mut checked = 0;
        for callback in super::super::shared_world_progress::callbacks() {
            if let Some(operation) = source.transition(&callback.key) {
                checked += 1;
                validate(operation, true).map_err(|error| format!("{}: {error}", callback.key))?;
                assert!(validate(operation, false).is_err());
                let mut shadow = operation.clone();
                shadow.effects[0].effect = QuestEffectKind::Set(999);
                assert!(validate(&shadow, true).is_err());
            }
        }
        assert_eq!(
            checked, 6,
            "five tool objectives plus the hatchling counter"
        );
        let fluid = super::super::shared_world_progress::callbacks()
            .into_iter()
            .find(|callback| callback.key == "oteryn:quest-callback/hive-native-fluid-preparation")
            .ok_or("fluid source callback")?;
        // Fluid preparation keeps its ordinary Set(0), rather than a specialized increment.
        validate(&world_callbacks::primary_transition(&fluid)?, true)?;
        Ok(())
    }
    #[test]
    fn galthen_native_targets_stay_protected_without_owning_authored_predecessors()
    -> Result<(), String> {
        for stage in ["s5", "s8"] {
            let key = format!(
                "oteryn:quest-transition/chosen-source/adventures_of_galthen_quest/{stage}"
            );
            let counter =
                super::super::native_kills::counter(&key).ok_or("selected Galthen counter")?;
            let canonical = counter.transition();
            super::validate(&canonical, false)?;
            let mut setup = canonical.clone();
            setup.key = format!("oteryn:quest-transition/fixture/galthen-predecessor-{stage}");
            setup.effects = vec![super::super::QuestEffect {
                track: counter.gate.into(),
                from: super::super::QuestComparison::Eq(0),
                effect: super::super::QuestEffectKind::Set(1),
            }];
            super::validate(&setup, false)?;
            setup.effects[0].track = counter.track.into();
            assert!(
                super::validate(&setup, false).is_err(),
                "unbound aliases cannot write a native kill counter"
            );
            let mut stripped = canonical;
            stripped.effects.remove(0);
            assert!(
                super::validate(&stripped, false).is_err(),
                "canonical name cannot strip its predecessor proof"
            );
        }
        Ok(())
    }
}
