//! W16 coverage inventory checked against the authored quest and creature inputs.
use super::TestResult;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
struct Manifest {
    quests: Vec<Quest>,
    encounters: Vec<Encounter>,
}

#[derive(Deserialize)]
struct Quest {
    key: String,
    title: String,
    shard: String,
    sources: Vec<String>,
    tasks: Vec<Task>,
}

#[derive(Deserialize)]
struct Task {
    stage: String,
    kind: String,
    task: String,
    coverage: String,
}

#[derive(Deserialize)]
struct Encounter {
    creature: String,
    quest: Option<String>,
    stage: Option<String>,
    coverage: String,
}

#[test]
fn summer_2026_manifest_matches_authored_tasks_and_encounter_roster() -> TestResult {
    let manifest: Manifest = serde_json::from_str(include_str!("summer_2026/manifest.json"))?;
    let shards = [
        (
            "quests-00200-00299.json",
            include_str!("../../../../../../content/quests/definitions/quests-00200-00299.json"),
        ),
        (
            "quests-00300-00351.json",
            include_str!("../../../../../../content/quests/definitions/quests-00300-00351.json"),
        ),
    ]
    .into_iter()
    .map(|(name, text)| Ok((name, serde_json::from_str::<Value>(text)?)))
    .collect::<Result<BTreeMap<_, _>, serde_json::Error>>()?;

    let mut quest_keys = BTreeSet::new();
    let mut tasks = BTreeSet::new();
    for quest in &manifest.quests {
        assert!(quest_keys.insert(quest.key.as_str()), "duplicate quest");
        let shard = shards.get(quest.shard.as_str()).ok_or("quest shard")?;
        let source = records(shard)?
            .iter()
            .map(|record| &record["definition"])
            .find(|record| record["identity"]["key"] == quest.key)
            .ok_or_else(|| format!("missing quest {}", quest.key))?;
        assert_eq!(source["display_name"], quest.title);
        let recipe = &source["recipe"];
        let expected_urls = recipe["source_refs"]
            .as_array()
            .ok_or("recipe sources")?
            .iter()
            .filter(|source| source["provider"] == "tibia_fandom")
            .map(|source| source["url"].as_str().ok_or("Fandom URL"))
            .collect::<Result<Vec<_>, _>>()?;
        assert!(!expected_urls.is_empty());
        assert_eq!(quest.sources, expected_urls);
        let source_tasks = recipe["stages"].as_array().ok_or("recipe stages")?;
        assert_eq!(quest.tasks.len(), source_tasks.len(), "{}", quest.key);
        for (task, source) in quest.tasks.iter().zip(source_tasks) {
            assert_eq!(source["key"], task.stage, "{}", quest.key);
            assert_eq!(source["kind"], task.kind, "{} {}", quest.key, task.stage);
            assert!(!task.task.is_empty() && !task.coverage.is_empty());
            assert!(tasks.insert((quest.key.as_str(), task.stage.as_str())));
        }
    }
    assert_eq!(
        quest_keys,
        BTreeSet::from([
            "oteryn:quest.authored.illuminated_warrior_outfits_quest",
            "oteryn:quest.authored.make_believe_quest",
            "oteryn:quest.authored.shards_of_a_broken_moon_quest",
        ])
    );

    let mut creatures = BTreeSet::new();
    for encounter in &manifest.encounters {
        assert!(creatures.insert(encounter.creature.as_str()));
        assert!(!encounter.coverage.is_empty());
        match (encounter.quest.as_deref(), encounter.stage.as_deref()) {
            (Some(quest), Some(stage)) => assert!(tasks.contains(&(quest, stage))),
            (None, None) => assert!(encounter.creature.starts_with("oteryn:creature.radiant_")),
            _ => return Err(format!("incomplete task link for {}", encounter.creature).into()),
        }
    }

    let profiles: Value = serde_json::from_str(include_str!(
        "../../../../../../content/creatures/definitions/spell-native-profiles.json"
    ))?;
    let mut expected_creatures = BTreeSet::new();
    for record in records(&profiles)? {
        let key = record["profile"]["target"]["key"]
            .as_str()
            .ok_or("creature profile key")?;
        if record["source_qualification"]
            .as_str()
            .is_some_and(|note| note.contains("W16_ADMISSION_AND_PHASE_SOURCE_MISSING"))
            || key == "oteryn:creature.moonspawn_juggernaut"
        {
            expected_creatures.insert(key.to_owned());
        }
    }
    for shard in [
        include_str!("../../../../../../content/world/spawns/spawns-00000-01999.json"),
        include_str!("../../../../../../content/world/spawns/spawns-02000-03999.json"),
    ] {
        let shard: Value = serde_json::from_str(shard)?;
        for spawn in records(&shard)?
            .iter()
            .filter_map(|record| record["declaration"]["points"].as_array())
            .flatten()
        {
            if let Some(key) = spawn["creature"]
                .as_str()
                .filter(|key| key.starts_with("oteryn:creature.radiant_"))
            {
                expected_creatures.insert(key.to_owned());
            }
        }
    }
    assert_eq!(
        creatures,
        expected_creatures.iter().map(String::as_str).collect()
    );
    Ok(())
}

fn records(shard: &Value) -> TestResult<&[Value]> {
    shard["records"]
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| "shard records".into())
}
