use super::*;
use crate::quest::{QuestComparison, QuestEffectKind};

#[test]
fn a_malformed_blood_herb_document_is_refused() {
    assert!(blood_herb_opening().is_some());
    assert!(occurrence::parse_blood_herb_opening("{").is_none());
}

#[test]
fn wyda_blood_herb_opening_is_offered_without_enabling_the_personal_event() -> Result<(), String> {
    use crate::quest::{loader, reward_callbacks};

    const QUEST: &str = "oteryn:quest.bored_mini_world_change";
    const CALLBACK: &str = "oteryn:quest-reward/r4-d06-bored-wyda-mission";

    let loaded =
        loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let offered = reward_callbacks::offered_for(catalogue)?;
    let wyda = offered
        .iter()
        .find(|callback| callback.key == CALLBACK)
        .ok_or("missing Wyda opening offer")?;
    assert_eq!(wyda.quest, QUEST);
    assert_eq!(wyda.npc, "oteryn:npc.wyda");
    assert_eq!(wyda.topic, 0);
    assert_eq!(wyda.keywords, ["mission", "quest"]);
    assert!(matches!(
        personal_event_profile(QUEST),
        Some(PersonalEventProfile::Unavailable { line: 1882, .. })
    ));

    let mut unrelated = wyda.clone();
    unrelated.key.push_str("-other");
    assert!(!personal_event_offered(&unrelated));
    let mut wrong_npc = wyda.clone();
    wrong_npc.npc = "oteryn:npc.carlos".into();
    assert!(!personal_event_offered(&wrong_npc));
    let mut altered_opening = wyda.clone();
    altered_opening.completes = true;
    assert!(!personal_event_offered(&altered_opening));
    let mut other_unavailable_event = wyda.clone();
    other_unavailable_event.quest = "oteryn:quest.authored.bank_robbery_mini_world_change".into();
    assert!(!personal_event_offered(&other_unavailable_event));
    Ok(())
}

fn document() -> Result<serde_json::Value, String> {
    let mut value: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/kill.json")).map_err(|e| e.to_string())?;
    let q = &mut value["quests"][0];
    let mut restart = q["stages"][0]["trigger"]["callback"].clone();
    restart["key"] = crate::quest::shared_world_progress::save_event_restart_key(
        q["quest"].as_str().ok_or("quest")?,
    )
    .into();
    restart["keywords"] = serde_json::json!(["restart"]);
    restart["storage"]=serde_json::Value::Array(q["tracks"].as_array().ok_or("tracks")?.iter().map(|t|serde_json::json!({"track":t["key"],"minimum":t["minimum"],"maximum":t["maximum"],"set":t["initial"]})).collect());
    q["tracks"].as_array_mut().ok_or("tracks")?.push(serde_json::json!({"key":"oteryn:quest-progress/authored-kills/private","initial":49,"minimum":0,"maximum":100}));
    q["occurrence"] =
        serde_json::json!({"kind":"server_save","world_change":"grimvale","restart":restart});
    Ok(value)
}

#[test]
fn qm55_authored_daily_profile_binds_every_stage_and_resets_only_declared_missions()
-> Result<(), String> {
    let bindings = Bindings::parse(&serde_json::to_vec(&document()?).map_err(|e| e.to_string())?)?;
    let catalogue = bindings.attach(
        &QuestStateCatalogue::new("fixture", vec![], vec![]).map_err(|e| format!("{e:?}"))?,
    )?;
    let quest = &bindings.quests[0].quest;
    let restart = catalogue
        .save_event_restart(quest)
        .ok_or("daily restart transition")?;
    let callbacks = crate::quest::world_callbacks::load_for(&catalogue)?;
    let validate = |transition, world| {
        crate::quest::admission_binding::validate_resolved_world(
            &catalogue, transition, world, &callbacks,
        )
    };
    validate(restart, false)?;
    assert!(validate(restart, true).is_err());
    let mut renamed = restart.clone();
    renamed.key.push_str("-alias");
    assert!(validate(&renamed, false).is_err());
    let mut changed = restart.clone();
    changed.effects[0].effect = QuestEffectKind::Set(1);
    assert!(validate(&changed, false).is_err());
    assert_eq!(restart.world_change.as_deref(), Some("grimvale"));
    assert!(!restart.completes);
    assert_eq!(restart.effects.len(), 2);
    assert!(
        restart
            .effects
            .iter()
            .all(|effect| effect.from == QuestComparison::Any
                && effect.effect == QuestEffectKind::Set(0))
    );
    assert_eq!(
        catalogue
            .transition("oteryn:quest-reward/authored-kills-start")
            .ok_or("NPC stage")?
            .world_change
            .as_deref(),
        Some("grimvale")
    );
    assert_eq!(
        catalogue
            .transition("oteryn:quest-transition/native-kills/authored-engine-rat")
            .ok_or("kill stage")?
            .world_change
            .as_deref(),
        Some("grimvale")
    );
    let callbacks = crate::quest::reward_callbacks::load_for(&catalogue)?;
    assert!(callbacks.iter().any(|callback| callback.key == restart.key));
    let stored = std::collections::BTreeMap::from([
        ("oteryn:quest-progress/authored-kills/phase".into(), 5),
        ("oteryn:quest-progress/authored-kills/count".into(), 3),
        ("oteryn:quest-progress/authored-kills/private".into(), 49),
    ]);
    let changes = catalogue
        .evaluate(restart, &stored, 0)
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(changes.len(), 2);
    assert!(
        changes
            .iter()
            .all(|change| change.after == 0 && !change.track.ends_with("/private"))
    );
    Ok(())
}

#[test]
fn qm55_daily_restart_rejects_rewards_foreign_tracks_and_noninitial_resets() -> Result<(), String> {
    let original = document()?;
    for mutation in 0..12 {
        let mut value = original.clone();
        let profile = &mut value["quests"][0]["occurrence"];
        match mutation {
            0 => {
                profile["restart"]["key"] =
                    "oteryn:quest-transition/save-event-restart/foreign".into()
            }
            1 => profile["restart"]["quest"] = "oteryn:quest.foreign".into(),
            2 => profile["restart"]["storage"][0]["track"] = "oteryn:quest-progress/foreign".into(),
            3 => profile["restart"]["storage"][0]["set"] = 1.into(),
            4 => profile["restart"]["storage"][0]["minimum"] = 1.into(),
            5 => profile["restart"]["storage"][0]["preserve"] = true.into(),
            6 => profile["restart"]["storage"][0]["increment"] = true.into(),
            7 => profile["restart"]["storage"][0]["at_least"] = true.into(),
            8 => {
                profile["restart"]["give"] =
                    serde_json::json!({"item":"oteryn:item.tibia.i3035","count":10})
            }
            9 => profile["restart"]["fee"] = serde_json::json!({"gold":1,"include_bank":false}),
            10 => profile["restart"]["completes"] = true.into(),
            _ => profile["world_change"] = "".into(),
        }
        assert!(
            Bindings::parse(&serde_json::to_vec(&value).map_err(|e| e.to_string())?).is_err(),
            "mutation {mutation} accepted"
        );
    }
    Ok(())
}

#[test]
fn qm55_bank_daily_route_binds_real_recipe_and_orders_kill_custody_and_handin() -> Result<(), String>
{
    let bindings = embedded::load()?.ok_or("production authored bindings")?;
    bindings.verify_embedded_recipe_evidence()?;
    let quest = "oteryn:quest.authored.bank_robbery_mini_world_change";
    let bound = bindings
        .quests
        .iter()
        .find(|b| b.quest == quest)
        .ok_or("bank binding")?;
    let catalogue = bindings.attach(
        &QuestStateCatalogue::new("fixture", vec![], vec![]).map_err(|e| format!("{e:?}"))?,
    )?;
    let mut stored = std::collections::BTreeMap::new();
    let sequence = [
        crate::quest::shared_world_progress::save_event_restart_key(quest),
        "oteryn:quest-reward/qm55-bank-start".into(),
        "oteryn:quest-transition/native-kills/qm55-bank-jesse".into(),
        "oteryn:quest-collection/qm55-bank-stolen-gold".into(),
        "oteryn:quest-reward/qm55-bank-return".into(),
    ];
    let finish = catalogue.transition(&sequence[4]).ok_or("hand-in")?;
    assert!(catalogue.evaluate(finish, &stored, 0).is_err());
    for (index, key) in sequence.iter().enumerate() {
        let transition = catalogue.transition(key).ok_or("bound transition")?;
        assert_eq!(transition.world_change.as_deref(), Some("server_save"));
        assert_eq!(transition.completes, index == 4);
        for change in catalogue
            .evaluate(transition, &stored, 0)
            .map_err(|e| format!("{e:?}"))?
        {
            stored.insert(change.track, change.after);
        }
    }
    assert!(catalogue.evaluate(finish, &stored, 0).is_err());
    let callbacks: Vec<_> = bindings
        .reward_callbacks()
        .filter(|c| c.quest == quest)
        .collect();
    assert_eq!(callbacks.len(), 3);
    let reward = callbacks
        .iter()
        .find(|c| c.key == sequence[4])
        .ok_or("reward callback")?;
    assert_eq!(reward.npc, "oteryn:npc.naji");
    assert_eq!(reward.take.len(), 1);
    assert_eq!(reward.take[0].item, "oteryn:item.tibia.i13429");
    assert_eq!(reward.take[0].count, 1);
    assert_eq!(
        reward.achievement.as_deref(),
        Some("oteryn:achievement/honest_finder")
    );
    let restart = catalogue.save_event_restart(quest).ok_or("restart")?;
    for change in catalogue
        .evaluate(restart, &stored, 0)
        .map_err(|e| format!("{e:?}"))?
    {
        stored.insert(change.track, change.after);
    }
    assert!(
        bound
            .tracks
            .iter()
            .all(|track| stored.get(&track.key) == Some(&track.initial))
    );
    Ok(())
}

#[test]
fn wyda_blood_herb_exchange_binds_the_bored_occurrence_and_crystal_rewards() -> Result<(), String> {
    use crate::quest::{loader, reward_callbacks};

    let state =
        loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
    let catalogue = state.catalogue();
    let offers = reward_callbacks::offered_for(catalogue)?;
    let callback = offers
        .iter()
        .find(|callback| callback.key == "oteryn:quest-reward/r4-d06-bored-wyda-herb-exchange")
        .ok_or("Wyda's turn-in")?;
    assert_eq!(callback.npc, "oteryn:npc.wyda");
    assert_eq!(callback.keywords, ["yes"]);
    assert_eq!(callback.topic, 2);
    assert_eq!(callback.take.len(), 1);
    assert_eq!(callback.take[0].item, "oteryn:item.tibia.i3734");
    assert_eq!(callback.take[0].count, 1);
    let transition = catalogue
        .transition(&callback.key)
        .ok_or("Wyda's transition")?;
    assert_eq!(transition.world_change.as_deref(), Some("bored"));
    let exchange = callback
        .weighted_exchange
        .as_ref()
        .ok_or("weighted reward")?;
    assert_eq!(exchange.total_weight(), 100);
    for ticket in 1..=100 {
        let outcome = exchange.outcome(ticket).ok_or("valid reward ticket")?;
        assert_eq!(
            outcome.give.item,
            if ticket <= 70 {
                "oteryn:item.tibia.i3454"
            } else {
                "oteryn:item.tibia.i12617"
            }
        );
        assert_eq!(outcome.give.count, 1);
    }
    assert!(exchange.outcome(0).is_none());
    assert!(exchange.outcome(101).is_none());
    Ok(())
}
