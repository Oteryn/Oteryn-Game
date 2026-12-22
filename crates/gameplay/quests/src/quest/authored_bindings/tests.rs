use super::*;

const QUEST: &str = "oteryn:quest.authored.draccoon_herald_outfits_quest";

fn fixture() -> Result<Bindings, String> {
    serde_json::from_value(serde_json::json!({
        "schema":1,"quests":[{
            "quest":QUEST,"recipe_sha256":"1".repeat(64),"sources":["engine fixture"],
            "tracks":[{"key":"oteryn:quest-progress/authored-engine/phase","initial":0,"minimum":0,"maximum":1}],
            "stages":[{"key":"delivery","completes":true,"trigger":{
                "kind":"npc_dialogue","callback":{
                    "key":"oteryn:quest-reward/authored-engine-unit","quest":QUEST,"npc":"oteryn:npc.cledwyn",
                    "keywords":["enginebinding"],"topic":0,"next_topic":0,
                    "storage":[{"track":"oteryn:quest-progress/authored-engine/phase","minimum":0,"maximum":0,"set":1}],
                    "take":[],"give":{"item":"oteryn:item.tibia.i3031","count":1,"contents":[]},
                    "outfit":null,"achievement":null,"reply":["Bound stage."],"sources":["engine fixture"]
                }
            }}]
        }]
    })).map_err(|error| error.to_string())
}

#[test]
fn closed_binding_document_rejects_unknown_fields_and_foreign_storage() -> Result<(), String> {
    let binding = fixture()?;
    let bytes = serde_json::to_vec(&binding).map_err(|error| error.to_string())?;
    assert_eq!(Bindings::parse(&bytes)?, binding);
    let mut unknown = serde_json::to_value(&binding).map_err(|error| error.to_string())?;
    unknown["quests"][0]["stages"][0]["trigger"]["guessed_target"] = true.into();
    assert!(
        Bindings::parse(&serde_json::to_vec(&unknown).map_err(|error| error.to_string())?).is_err()
    );
    let mut foreign = binding;
    if let Trigger::NpcDialogue { callback, .. } = &mut foreign.quests[0].stages[0].trigger {
        callback.storage[0].track = "oteryn:quest-progress/foreign".into();
    }
    assert!(foreign.validate().is_err());
    Ok(())
}

#[test]
fn dreamer_binding_retains_the_pre_offer_definition_defaults() -> Result<(), String> {
    use crate::quest::{dreamer_death_ring::ENTRANCE_TRACK, dreamer_fire_bug::QUEST, npc_rules};

    const TERMINAL: &str = "oteryn:quest-progress/chosen-source/dreamer_s_challenge_quest/s4";
    let terminal = QuestTrack {
        key: TERMINAL.into(),
        quest: QUEST.into(),
        initial: 0,
        min: 0,
        max: 1,
    };
    let shipped = QuestStateCatalogue::new("content-1", vec![terminal.clone()], vec![])
        .map_err(|error| format!("{error:?}"))?;
    let hash = shipped
        .definition_hash(QUEST)
        .ok_or("pre-offer Dreamer hash")?;
    let entrance = QuestTrack {
        key: ENTRANCE_TRACK.into(),
        ..terminal.clone()
    };
    let mut base = QuestStateCatalogue::new("content-1", vec![terminal, entrance], vec![])
        .map_err(|error| format!("{error:?}"))?;
    assert_ne!(base.definition_hash(QUEST), Some(hash));

    // The production offer catalogue retains exact older hashes and their absent defaults.
    base.npc_legacy
        .insert(QUEST.into(), (hash, [(ENTRANCE_TRACK.into(), 0)].into()));
    let binding = Bindings::parse(include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/authored-bindings/dreamers_challenge_journey.json"
    )))?;
    let active = binding.attach(&base)?;
    let defaults =
        npc_rules::legacy_defaults(&active, QUEST, &hash).ok_or("pre-offer Dreamer predecessor")?;
    assert_eq!(defaults.get(ENTRANCE_TRACK), Some(&0));
    assert!(!defaults.contains_key(TERMINAL));
    Ok(())
}

#[test]
fn native_attach_validates_reward_receipt_ownership() -> Result<(), String> {
    use crate::quest::reward_callbacks::ReceiptPredicate;

    const PHASE: &str = "oteryn:quest-progress/authored-engine/phase";
    const START: &str = "oteryn:quest-reward/authored-engine-start";
    const FOREIGN: &str = "oteryn:quest-reward/authored-engine-foreign";

    let base = QuestStateCatalogue::empty("engine-fixture-r1").ok_or("base")?;
    let mut binding = fixture()?;
    let quest = &mut binding.quests[0];
    quest.tracks[0].maximum = 2;
    let mut start = quest.stages[0].clone();
    start.key = "start".into();
    start.completes = false;
    let Trigger::NpcDialogue { callback, .. } = &mut start.trigger else {
        return Err("start callback".into());
    };
    callback.key = START.into();
    quest.stages.insert(0, start);
    let Trigger::NpcDialogue { callback, .. } = &mut quest.stages[1].trigger else {
        return Err("delivery callback".into());
    };
    callback.storage[0].minimum = 1;
    callback.storage[0].maximum = 1;
    callback.storage[0].set = 2;

    // An ordinary authored callback needs no receipt prerequisites.
    binding.attach(&base)?;

    let add_predicate = |binding: &mut Bindings, transition: &str, track: &str, value| {
        let quest = binding
            .quests
            .last_mut()
            .ok_or_else(|| "receiver quest".to_owned())?;
        let Trigger::NpcDialogue { callback, .. } = &mut quest.stages[1].trigger else {
            return Err("delivery callback".to_owned());
        };
        callback.required_receipts = vec![ReceiptPredicate {
            transition: transition.into(),
            track: track.into(),
            value,
        }];
        Ok(())
    };
    add_predicate(&mut binding, START, PHASE, 1)?;
    binding.attach(&base)?;

    let mut foreign_quest = fixture()?.quests.remove(0);
    foreign_quest.quest = "oteryn:quest.authored.foreign_fixture".into();
    const FOREIGN_PHASE: &str = "oteryn:quest-progress/authored-engine/foreign";
    foreign_quest.tracks[0].key = FOREIGN_PHASE.into();
    let Trigger::NpcDialogue { callback, .. } = &mut foreign_quest.stages[0].trigger else {
        return Err("foreign callback".into());
    };
    callback.key = FOREIGN.into();
    callback.quest.clone_from(&foreign_quest.quest);
    callback.storage[0].track = FOREIGN_PHASE.into();
    binding.quests.insert(0, foreign_quest);

    // Check an unknown key, a transition owned by another quest, a track
    // owned by another quest, and an impossible value on the correct track.
    for (transition, track, value) in [
        ("oteryn:quest-reward/authored-engine-missing", PHASE, 1),
        (FOREIGN, PHASE, 1),
        (START, FOREIGN_PHASE, 1),
        (START, PHASE, 3),
    ] {
        let mut candidate = binding.clone();
        add_predicate(&mut candidate, transition, track, value)?;
        assert!(
            candidate
                .attach(&base)
                .is_err_and(|error| error.contains("invalid receipt predicate")),
            "{transition} {track} {value}"
        );
    }
    Ok(())
}

#[test]
fn native_binding_identity_and_recipe_digest_are_part_of_definition_hash() -> Result<(), String> {
    let base = QuestStateCatalogue::empty("engine-fixture-r1").ok_or("base")?;
    let binding = fixture()?;
    let catalogue = binding.attach(&base)?;
    let before = catalogue.definition_hash(QUEST).ok_or("hash")?;
    let mut changed = binding.clone();
    if let Trigger::NpcDialogue { callback, .. } = &mut changed.quests[0].stages[0].trigger {
        callback.npc = "oteryn:npc.benjamin".into();
    }
    assert_ne!(changed.attach(&base)?.definition_hash(QUEST), Some(before));
    changed = binding;
    changed.quests[0].recipe_sha256 = "2".repeat(64);
    assert_ne!(changed.attach(&base)?.definition_hash(QUEST), Some(before));
    Ok(())
}

#[test]
fn extending_catalogue_preserves_bound_identity_and_runtime_callbacks() -> Result<(), String> {
    let base = QuestStateCatalogue::empty("engine-fixture-r1").ok_or("base")?;
    let binding = fixture()?;
    let catalogue = binding.attach(&base)?;
    let extended = catalogue
        .with_quest(
            vec![QuestTrack {
                key: "oteryn:quest-progress/another-engine-fixture/phase".into(),
                quest: "oteryn:quest.authored.rascoohan_outfits_quest".into(),
                initial: 0,
                min: 0,
                max: 1,
            }],
            vec![],
        )
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(
        extended.definition_hash(QUEST),
        catalogue.definition_hash(QUEST)
    );
    assert_eq!(extended.authored_bindings(), catalogue.authored_bindings());
    assert!(
        super::super::reward_callbacks::load_for(&extended)?
            .iter()
            .any(|callback| callback.key == "oteryn:quest-reward/authored-engine-unit")
    );
    Ok(())
}

#[test]
fn base_callback_collisions_are_refused_before_catalogue_admission() -> Result<(), String> {
    let base = QuestStateCatalogue::empty("engine-fixture-r1").ok_or("base")?;
    let existing = super::super::reward_callbacks::load()?
        .into_iter()
        .next()
        .ok_or("existing callback")?;
    let mut binding = fixture()?;
    if let Trigger::NpcDialogue { callback, .. } = &mut binding.quests[0].stages[0].trigger {
        callback.key = existing.key;
    }
    assert!(binding.attach(&base).is_err());
    Ok(())
}

#[test]
fn native_program_hashes_and_predecessors_survive_authored_attachment() -> Result<(), String> {
    let other = "oteryn:quest.authored.rascoohan_outfits_quest";
    let track = "oteryn:quest-progress/another-engine-fixture/phase";
    let mut base = QuestStateCatalogue::new(
        "engine-fixture-r1",
        vec![QuestTrack {
            key: track.into(),
            quest: other.into(),
            initial: 0,
            min: 0,
            max: 1,
        }],
        vec![],
    )
    .map_err(|error| format!("{error:?}"))?;
    let defaults = std::collections::BTreeMap::from([(track.into(), 0)]);
    base.hashes.insert(other.into(), [7; 32]);
    base.npc_legacy
        .insert(other.into(), ([1; 32], defaults.clone()));
    base.predecessors.insert(
        other.into(),
        vec![super::super::NpcDefinitionPredecessor {
            hash: [2; 32],
            defaults,
        }],
    );
    let attached = fixture()?.attach(&base)?;
    assert_eq!(
        attached.definition_hash(other),
        Some([7; 32]),
        "existing native-program binding remains part of its definition"
    );
    assert_eq!(attached.npc_legacy, base.npc_legacy);
    assert_eq!(attached.predecessors, base.predecessors);
    let extended = base
        .with_quest(
            vec![QuestTrack {
                key: "oteryn:quest-progress/third-engine-fixture/phase".into(),
                quest: QUEST.into(),
                initial: 0,
                min: 0,
                max: 1,
            }],
            vec![],
        )
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(extended.npc_legacy, base.npc_legacy);
    assert_eq!(extended.predecessors, base.predecessors);
    Ok(())
}

#[test]
fn changed_authored_quest_does_not_inherit_an_npc_only_revision_allowance() -> Result<(), String> {
    let mut base = QuestStateCatalogue::new(
        "engine-fixture-r1",
        vec![QuestTrack {
            key: "oteryn:quest-progress/existing-engine-fixture/phase".into(),
            quest: QUEST.into(),
            initial: 0,
            min: 0,
            max: 1,
        }],
        vec![],
    )
    .map_err(|error| format!("{error:?}"))?;
    base.hashes.insert(QUEST.into(), [7; 32]);
    base.npc_legacy
        .insert(QUEST.into(), ([1; 32], std::collections::BTreeMap::new()));
    base.predecessors.insert(
        QUEST.into(),
        vec![super::super::NpcDefinitionPredecessor {
            hash: [2; 32],
            defaults: std::collections::BTreeMap::new(),
        }],
    );
    let attached = fixture()?.attach(&base)?;
    assert!(!attached.npc_legacy.contains_key(QUEST));
    assert!(!attached.predecessors.contains_key(QUEST));
    let mut different_native_program = base;
    different_native_program
        .hashes
        .insert(QUEST.into(), [8; 32]);
    assert_ne!(
        attached.definition_hash(QUEST),
        fixture()?
            .attach(&different_native_program)?
            .definition_hash(QUEST),
        "the prior native program's binding remains part of the new authored definition"
    );
    Ok(())
}

#[test]
fn attached_stage_completion_matches_the_durable_callback_plan() -> Result<(), String> {
    let base = QuestStateCatalogue::empty("engine-fixture-r1").ok_or("base")?;
    let bindings = fixture()?;
    let raw = bindings.reward_callbacks().next().ok_or("raw callback")?;
    assert!(!raw.completes, "legacy authored callback omits completion");
    let catalogue = bindings.attach(&base)?;
    let attached = catalogue.authored_bindings().ok_or("attached bindings")?;
    let callback = attached
        .reward_callbacks()
        .next()
        .ok_or("attached callback")?;
    assert!(callback.completes);
    assert_eq!(
        catalogue.transition(&callback.key),
        Some(&super::super::reward_callbacks::primary_transition(
            callback
        )?)
    );
    assert_eq!(
        attached.attach(&base)?.definition_hash(QUEST),
        catalogue.definition_hash(QUEST)
    );
    Ok(())
}

#[test]
fn drift_watch_progress_and_reward_require_each_prior_stage_once() -> Result<(), String> {
    use crate::quest::{QuestRefusal, loader::load_embedded_quest_state, reward_callbacks};
    use std::collections::BTreeMap;

    const QUEST: &str = "oteryn:quest.authored.drift_watch";
    const WHISTLE: &str = "oteryn:item.tibia.i5786";
    const NERIS: &str = "oteryn:npc.neris_vale";
    let loaded = load_embedded_quest_state("drift-watch-test").map_err(|e| format!("{e:?}"))?;
    let catalogue = loaded.catalogue();
    let callbacks = reward_callbacks::resolved_callbacks(catalogue)?;
    let [start, observe, report] = ["start", "observe", "report"].map(|stage| {
        let key = format!("oteryn:quest-reward/drift-watch-{stage}");
        callbacks.iter().find(|callback| callback.key == key)
    });
    let (start, observe, report) = (
        start.ok_or("start")?,
        observe.ok_or("observation")?,
        report.ok_or("report")?,
    );
    assert!(native_dialogue_npcs()?.iter().any(|key| key == NERIS));
    assert_eq!(start.npc, NERIS);
    assert_eq!(start.keywords, ["survey"]);
    assert_eq!(
        start
            .give
            .as_ref()
            .map(|reward| (reward.item.as_str(), reward.count)),
        Some((WHISTLE, 1))
    );
    assert_eq!(observe.carried_item.as_deref(), Some(WHISTLE));
    assert_eq!(
        observe.creature_target.as_deref(),
        Some("oteryn:creature.rat")
    );
    assert!(!observe.fresh_corpse);
    assert!(!observe.capture_creature);
    assert_eq!(observe.take.len(), 1);
    assert_eq!(observe.take[0].item, WHISTLE);
    assert_eq!(observe.take[0].count, 1);
    assert_eq!(
        callbacks
            .iter()
            .filter(|callback| callback.carried_item.as_deref() == Some(WHISTLE))
            .count(),
        1
    );
    assert_eq!(report.npc, NERIS);
    assert_eq!(report.keywords, ["survey report"]);
    assert_eq!(
        report
            .give
            .as_ref()
            .map(|reward| (reward.item.as_str(), reward.count)),
        Some(("oteryn:item.tibia.i3031", 12))
    );
    assert!(catalogue.definition_hash(QUEST).is_some());

    let log = crate::quest::log::loader::load_embedded_quest_log(&loaded)?;
    let journal = log
        .content
        .active()
        .quests()
        .iter()
        .find(|quest| quest.key == QUEST)
        .ok_or("Drift Watch journal")?;
    assert_eq!(journal.title, "Drift Watch");
    assert_eq!(
        journal.start,
        Some(("oteryn:quest-progress/drift-watch/phase".into(), 1))
    );
    assert!(!journal.hide_when_completed);
    let [mission] = journal.missions.as_slice() else {
        return Err("Drift Watch mission".into());
    };
    assert_eq!(mission.end_value, 3);
    let crate::quest::log::QuestJournal::PerStage(lines) = &mission.journal else {
        return Err("Drift Watch stage text".into());
    };
    assert_eq!(lines.keys().copied().collect::<Vec<_>>(), [1, 2, 3]);

    let transitions = [start, observe, report].map(|callback| catalogue.transition(&callback.key));
    let [Some(start), Some(observe), Some(report)] = transitions else {
        return Err("unregistered Drift Watch transition".into());
    };
    let mut stored = BTreeMap::new();
    for (phase, transition) in [start, observe, report].into_iter().enumerate() {
        for other in [start, observe, report]
            .into_iter()
            .filter(|other| other.key != transition.key)
        {
            assert_eq!(
                catalogue.evaluate(other, &stored, 0),
                Err(QuestRefusal::StageMismatch)
            );
        }
        assert_eq!(transition.completes, phase == 2);
        let changes = catalogue
            .evaluate(transition, &stored, 0)
            .map_err(|e| format!("{e:?}"))?;
        let [change] = changes.as_slice() else {
            return Err("expected one phase write".into());
        };
        assert_eq!(change.after - change.before, 1);
        stored.insert(change.track.clone(), change.after);
        assert_eq!(
            catalogue.evaluate(transition, &stored, 0),
            Err(QuestRefusal::StageMismatch)
        );
    }
    assert_eq!(
        stored.get("oteryn:quest-progress/drift-watch/phase"),
        Some(&3)
    );
    Ok(())
}

#[test]
fn dreamer_published_predecessor_defaults_to_unentered_and_keeps_puzzle_progress()
-> Result<(), String> {
    use crate::quest::published_quest_pins::hash;
    use crate::quest::{dreamer_death_ring::ENTRANCE_TRACK, dreamer_fire_bug, loader, npc_rules};

    let quest = dreamer_fire_bug::QUEST;
    let previous = hash(b"4e701f2f9b66ca58b590d8a09ef2ee0025b2189c8d5f905d77869d215ea78f46");
    let terminal = "oteryn:quest-progress/chosen-source/dreamer_s_challenge_quest/s4";
    let loaded = loader::load_embedded_quest_state("content-1").map_err(|e| format!("{e:?}"))?;
    let active = loaded.catalogue();
    assert_ne!(active.definition_hash(quest), Some(previous));
    let defaults = npc_rules::legacy_defaults(active, quest, &previous)
        .ok_or("published Dreamer predecessor")?;
    let entrance = active
        .track(ENTRANCE_TRACK)
        .ok_or("Dreamer entrance track")?;
    // The predecessor's absent -1 is outside the new tracks. It must not come back as a
    // default, so the entrance starts at the new route's zero.
    assert_eq!((entrance.min, entrance.initial), (0, 0));
    assert_eq!(defaults.get(ENTRANCE_TRACK), None);
    assert!(active.track(terminal).is_some());
    assert_eq!(defaults.get(terminal), None);
    // No default can stand for another quest's track or a value the track refuses.
    for (key, value) in defaults {
        let track = active.track(key).ok_or("default without a track")?;
        assert_eq!(track.quest, quest, "{key}");
        assert!((track.min..=track.max).contains(value), "{key}");
    }
    Ok(())
}
