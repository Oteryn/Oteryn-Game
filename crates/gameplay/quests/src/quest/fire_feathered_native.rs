//! Twenty Miles wiki69583@1149608 lines145/153/158/160/162: obtain Darkness,
//! Life and Light, then submit their energies to Guardian of the Deep Seas (NPC).
//! Inputs: one Mind Stone, one Seacrest Pearl, Bottle of Gloo (NOT consumed).
//! Geometry and receipt-backed orb entitlement are explicit Oteryn native choices;
//! no donor position, boss death or quest item reward quantity is invented.
use super::{
    QuestTrackChange,
    mechanic_tables::{self, Key, leaked},
    world_callbacks::{Callback, ItemOnTarget, Position, Selector, Storage, Trigger},
};
use crate::quest::native_facts::facts;
use serde::Deserialize;

facts! {
    "../../../../../content/quests/native-facts/fire-feathered-native.json",
    pub QUEST: text,
    pub CLAIM: text,
    pub COMPLETE: text,
    pub INTERRUPTED_REWARD: text,
    pub AWAKE_STAGE: u8,
    pub PERSONAL_COMPLETION: text,
    GUARDIAN_X: u16,
    GUARDIAN_Y: u16,
    GUARDIAN_FLOOR: i8,
    INPUT_COUNT: u16,
    EMPTY: i64,
    pub CHARGED: i64,
}

/// An orb, the item that it takes and the track that it sets.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Orb {
    #[serde(deserialize_with = "leaked")]
    pub(super) key: Key,
    #[serde(deserialize_with = "leaked")]
    pub(super) track: Key,
    position: Position,
    appearance: u16,
    #[serde(deserialize_with = "leaked")]
    pub(super) input: Key,
    consumed: bool,
    requires_premium: bool,
    #[serde(default)]
    achievements: Vec<String>,
}

fn orbs() -> &'static [Orb] {
    &mechanic_tables::get().fire_feathered_orbs
}

/// The energy tracks, in the order of the orbs.
pub fn tracks() -> Vec<&'static str> {
    orbs().iter().map(|orb| orb.track).collect()
}

pub const GUARDIAN_NATIVE_POSITION: (u16, u16, i8) = (GUARDIAN_X, GUARDIAN_Y, GUARDIAN_FLOOR);
pub fn callbacks() -> Vec<Callback> {
    orbs().iter().map(|orb|Callback{
        step_requirements: None,
        remote_teleport: None,
        state_operations: Vec::new(),
        failure_teleport: None,
        item_reward: None,
        reward_bundle: false,
        achievements: orb.achievements.clone(),
        activation: None,
        requirements: None,track_initials: Default::default(),required_completed_quests:Vec::new(),admission: None, requires_premium: orb.requires_premium,actor_kind: Default::default(), opening_only: false, requires_world_admission: false, facing: None, state_ops: Vec::new(), world_requirements: Vec::new(),
        key:orb.key.into(),quest:QUEST.into(),trigger:Trigger::Use,
use_range:1,disguise:None,completes:false,premium_required:false,present:vec![],required_travel:vec![],
        selector:Selector{ target_definition: None, position_aliases: Vec::new(),ordinal:None,native: None,position:Some(orb.position),unique:None,action:None,appearance:Some(orb.appearance)},
        lever:None,reversible:false,passages:vec![],teleport:None,
        storage:vec![Storage{add: None, read_only: false, set_if: None, increment: false, at_least: false,track:orb.track.into(),minimum:EMPTY,maximum:EMPTY,set:CHARGED,preserve:false}],
        minimum_level:None, character_requirements: None,experience: None, world_change: None,monk_reward:None,offerings:vec![],
        item_on_target:Some(ItemOnTarget{source_fluid_subtype:None,on_step: false, ingredients: Vec::new(), target_remove: false,selected_instance:false,alternatives: Vec::new(), reusable: false,item:orb.input.into(),count:INPUT_COUNT,replacement:(!orb.consumed).then(||orb.input.into()),target_replacement:None}),
        return_on_failure:false,failure_message:None,success_message:None,native_rule:None,effects:Default::default(),
        sources:vec!["crystalserver:9f5a72c64b87b222a0c8f7c130dadf8e2f125c6d:data-global/npc/guardian_of_the_deep_seas.lua:explicit-native-world-quest-adaptation;wiki69583@1149608:145,153,158,160,162;NOT_DONOR_GEOMETRY".into()],
    }).collect()
}
pub fn is_completion(key: &str) -> bool {
    matches!(key, CLAIM | COMPLETE)
}

pub fn completed(changes: &[QuestTrackChange]) -> bool {
    let tracks = tracks();
    changes.len() == tracks.len() + 1
        && changes.iter().any(|change| {
            change.track == PERSONAL_COMPLETION
                && matches!(change.before, EMPTY | CHARGED)
                && change.after == CHARGED
        })
        && tracks.iter().all(|track| {
            changes
                .iter()
                .filter(|change| {
                    change.track == *track && (change.before, change.after) == (CHARGED, EMPTY)
                })
                .count()
                == 1
        })
}
pub(super) fn completion() -> super::QuestTransition {
    use super::{QuestComparison, QuestEffect, QuestEffectKind, QuestTransition};
    let energies = tracks();
    QuestTransition {
        key: COMPLETE.into(),
        quest: QUEST.into(),
        effects: energies
            .into_iter()
            .map(|track| QuestEffect {
                track: track.into(),
                from: QuestComparison::Between(CHARGED, CHARGED),
                effect: QuestEffectKind::Set(EMPTY),
            })
            .chain([QuestEffect {
                track: PERSONAL_COMPLETION.into(),
                from: QuestComparison::Between(EMPTY, CHARGED),
                effect: QuestEffectKind::Set(CHARGED),
            }])
            .collect(),
        completes: true,
        experience: None,
        world_change: None,
    }
}

pub fn extend(catalogue: super::QuestStateCatalogue) -> Result<super::QuestStateCatalogue, String> {
    use super::QuestTrack;
    let energies = tracks();
    let mut tracks = catalogue.tracks.clone();
    let mut transitions = catalogue.transitions.clone();
    for track in energies.iter().copied().chain([PERSONAL_COMPLETION]) {
        tracks.insert(
            track.into(),
            QuestTrack {
                key: track.into(),
                quest: QUEST.into(),
                initial: EMPTY,
                min: EMPTY,
                max: CHARGED,
            },
        );
    }
    transitions.insert(COMPLETE.into(), completion());
    super::QuestStateCatalogue::new(
        catalogue.content_revision,
        tracks.into_values().collect(),
        transitions.into_values().collect(),
    )
    .map_err(|e| format!("{e:?}"))
}
// Existing orb receipts pinned the repeatable world-credit transition.
pub(super) fn retain_predecessor(catalogue: &mut super::QuestStateCatalogue) -> Result<(), String> {
    let claim = super::reward_callbacks::embedded_callbacks()?
        .iter()
        .find(|row| row.key == CLAIM)
        .ok_or("missing Guardian reward")?;
    let marker = super::reward_callbacks::reward_rule_key(claim)?;
    super::reward_callbacks::retain_additive_reward_predecessor(catalogue, QUEST, [claim.clone()])?;
    let tracks = catalogue
        .declared_tracks()
        .filter(|track| track.quest == QUEST && track.key != PERSONAL_COMPLETION)
        .cloned()
        .collect();
    let transitions = catalogue
        .transitions
        .values()
        .filter(|transition| {
            transition.quest == QUEST && transition.key != CLAIM && transition.key != marker
        })
        .cloned()
        .map(|mut transition| {
            if transition.key == COMPLETE {
                transition.completes = false;
                transition
                    .effects
                    .retain(|effect| effect.track != PERSONAL_COMPLETION);
            }
            transition
        })
        .collect();
    let previous =
        super::QuestStateCatalogue::new(catalogue.content_revision(), tracks, transitions)
            .map_err(|error| format!("{error:?}"))?;
    let hash = previous
        .definition_hash(QUEST)
        .ok_or("Fire-Feathered predecessor")?;
    catalogue
        .predecessors
        .entry(QUEST.into())
        .or_default()
        .push(super::NpcDefinitionPredecessor {
            hash,
            defaults: Default::default(),
        });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn worldchg_fire_feathered_requires_three_real_orb_receipts_and_preserves_gloo()
    -> Result<(), String> {
        let lowered = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        let catalogue = lowered.catalogue();
        let transition = catalogue
            .transition(COMPLETE)
            .ok_or("native Guardian receipt missing")?;
        assert!(transition.completes);
        let mut stored = std::collections::BTreeMap::new();
        for callback in callbacks() {
            assert!(catalogue.evaluate(transition, &stored, 0).is_err());
            let source = catalogue
                .transition(&callback.key)
                .ok_or("native orb callback missing")?;
            let changes = catalogue
                .evaluate(source, &stored, 0)
                .map_err(|e| format!("{e:?}"))?;
            stored.insert(changes[0].track.clone(), changes[0].after);
            assert!(catalogue.evaluate(source, &stored, 0).is_err());
        }
        assert!(completed(
            &catalogue
                .evaluate(transition, &stored, 0)
                .map_err(|e| format!("{e:?}"))?
        ));
        let light = callbacks()
            .pop()
            .ok_or("light")?
            .item_on_target
            .ok_or("gloo")?;
        assert_eq!(light.item, "oteryn:item.tibia.i21803");
        assert_eq!(light.replacement, Some(light.item));
        Ok(())
    }
}

#[cfg(test)]
#[path = "fire_feathered_rewards_tests.rs"]
mod reward_tests;
