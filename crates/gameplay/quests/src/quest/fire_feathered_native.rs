//! Twenty Miles wiki69583@1149608 lines145/153/158/160/162: obtain Darkness,
//! Life and Light, then submit their energies to Guardian of the Deep Seas (NPC).
//! Inputs: one Mind Stone, one Seacrest Pearl, Bottle of Gloo (NOT consumed).
//! Geometry and receipt-backed orb entitlement are explicit Oteryn native choices;
//! no donor position, boss death or quest item reward quantity is invented.
use super::{
    QuestTrackChange,
    world_callbacks::{Callback, ItemOnTarget, Position, Selector, Storage, Trigger},
};
pub const QUEST: &str = "oteryn:quest.fire_feathered_native";
pub const COMPLETE: &str = "oteryn:quest-transition/fire-feathered/native-complete";
pub const PERSONAL_COMPLETION: &str = "oteryn:quest-progress/fire-feathered-native/completed";
pub const TRACKS: [&str; 3] = [
    "oteryn:quest-progress/fire-feathered-native/darkness",
    "oteryn:quest-progress/fire-feathered-native/life",
    "oteryn:quest-progress/fire-feathered-native/light",
];
type OrbSource = (&'static str, (u16, u16, i8), u16, u16, bool);
pub const SOURCES: [OrbSource; 3] = [
    (
        "oteryn:quest-callback/fire-feathered-native-darkness",
        (33552, 31623, -14),
        21804,
        3062,
        true,
    ),
    (
        "oteryn:quest-callback/fire-feathered-native-life",
        (33553, 31623, -14),
        21812,
        21747,
        true,
    ),
    (
        "oteryn:quest-callback/fire-feathered-native-light",
        (33554, 31623, -14),
        21805,
        21803,
        false,
    ),
];
pub const GUARDIAN_NATIVE_POSITION: (u16, u16, i8) = (33553, 31624, -14);
pub fn callbacks() -> Vec<Callback> {
    SOURCES.iter().enumerate().map(|(index,(key,pos,appearance,input,consume))|Callback{
        step_requirements: None,
        remote_teleport: None,
        state_operations: Vec::new(),
        failure_teleport: None,
        item_reward: None,
        reward_bundle: false,
        achievements: Vec::new(),
        activation: None,
        requirements: None,track_initials: Default::default(),required_completed_quests:Vec::new(),admission: None, requires_premium: false,actor_kind: Default::default(), opening_only: false, requires_world_admission: false, facing: None, state_ops: Vec::new(), world_requirements: Vec::new(),
        key:(*key).into(),quest:QUEST.into(),trigger:Trigger::Use,
use_range:1,disguise:None,completes:false,premium_required:false,present:vec![],required_travel:vec![],
        selector:Selector{ target_definition: None, position_aliases: Vec::new(),ordinal:None,native: None,position:Some(Position{x:pos.0,y:pos.1,floor:pos.2}),unique:None,action:None,appearance:Some(*appearance)},
        lever:None,reversible:false,passages:vec![],teleport:None,
        storage:vec![Storage{add: None, read_only: false, set_if: None, increment: false, at_least: false,track:TRACKS[index].into(),minimum:0,maximum:0,set:1,preserve:false}],
        minimum_level:None, character_requirements: None,experience: None, world_change: None,monk_reward:None,offerings:vec![],
        item_on_target:Some(ItemOnTarget{source_fluid_subtype:None,on_step: false, ingredients: Vec::new(), target_remove: false,selected_instance:false,alternatives: Vec::new(), reusable: false,item:format!("oteryn:item.tibia.i{input}"),count:1,replacement:(!consume).then(||format!("oteryn:item.tibia.i{input}")),target_replacement:None}),
        return_on_failure:false,failure_message:None,success_message:None,native_rule:None,effects:Default::default(),
        sources:vec!["crystalserver:9f5a72c64b87b222a0c8f7c130dadf8e2f125c6d:data-global/npc/guardian_of_the_deep_seas.lua:explicit-native-world-quest-adaptation;wiki69583@1149608:145,153,158,160,162;NOT_DONOR_GEOMETRY".into()],
    }).collect()
}
pub fn completed(changes: &[QuestTrackChange]) -> bool {
    changes.len() == TRACKS.len() + 1
        && changes.iter().any(|change| {
            change.track == PERSONAL_COMPLETION
                && matches!(change.before, 0 | 1)
                && change.after == 1
        })
        && TRACKS.iter().all(|track| {
            changes
                .iter()
                .filter(|change| change.track == *track && (change.before, change.after) == (1, 0))
                .count()
                == 1
        })
}
pub fn extend(catalogue: super::QuestStateCatalogue) -> Result<super::QuestStateCatalogue, String> {
    use super::{QuestComparison, QuestEffect, QuestEffectKind, QuestTrack, QuestTransition};
    let mut tracks = catalogue.tracks.clone();
    let mut transitions = catalogue.transitions.clone();
    for track in TRACKS.into_iter().chain([PERSONAL_COMPLETION]) {
        tracks.insert(
            track.into(),
            QuestTrack {
                key: track.into(),
                quest: QUEST.into(),
                initial: 0,
                min: 0,
                max: 1,
            },
        );
    }
    transitions.insert(
        COMPLETE.into(),
        QuestTransition {
            key: COMPLETE.into(),
            quest: QUEST.into(),
            effects: TRACKS
                .into_iter()
                .map(|track| QuestEffect {
                    track: track.into(),
                    from: QuestComparison::Between(1, 1),
                    effect: QuestEffectKind::Set(0),
                })
                .chain([QuestEffect {
                    track: PERSONAL_COMPLETION.into(),
                    from: QuestComparison::Between(0, 1),
                    effect: QuestEffectKind::Set(1),
                }])
                .collect(),
            completes: true,
            experience: None,
            world_change: None,
        },
    );
    super::QuestStateCatalogue::new(
        catalogue.content_revision,
        tracks.into_values().collect(),
        transitions.into_values().collect(),
    )
    .map_err(|e| format!("{e:?}"))
}
// Existing orb receipts pinned the repeatable world-credit transition.
pub(super) fn retain_predecessor(catalogue: &mut super::QuestStateCatalogue) -> Result<(), String> {
    let tracks = catalogue
        .declared_tracks()
        .filter(|track| track.quest == QUEST && track.key != PERSONAL_COMPLETION)
        .cloned()
        .collect();
    let transitions = catalogue
        .transitions
        .values()
        .filter(|transition| transition.quest == QUEST)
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

pub(super) fn journal() -> super::log::QuestLogQuest {
    use super::log::{JournalText, QuestJournal, QuestLogKind, QuestLogMission, QuestLogQuest};

    QuestLogQuest {
        key: QUEST.into(),
        title: "The Fire-Feathered Serpent World Change".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((PERSONAL_COMPLETION.into(), 1)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "The Fire-Feathered Sea Serpent".into(),
            track: PERSONAL_COMPLETION.into(),
            start_value: 1,
            end_value: 1,
            journal: QuestJournal::Fixed(JournalText::Text(
                "You returned the darkness, life and light energies to the Guardian of the Deep Seas."
                    .into(),
            )),
        }],
    }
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
