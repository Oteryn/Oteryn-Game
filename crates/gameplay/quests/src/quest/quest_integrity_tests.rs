mod native;
mod supply;

use super::authored_bindings::{BoundQuest, compiled_quest_documents};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Definition {
    path: &'static str,
    pointer: String,
    value: Value,
}

fn definitions() -> TestResult<BTreeMap<String, Definition>> {
    let mut result = BTreeMap::new();
    for (path, text) in compiled_quest_documents() {
        let mut shard: Value = serde_json::from_str(text)?;
        let rows = shard["records"].as_array_mut().ok_or("quest records")?;
        for (index, row) in rows.iter_mut().enumerate() {
            let value = row["definition"].take();
            let key = text_field(&value, "/identity/key")?.to_owned();
            let definition = Definition {
                path,
                pointer: format!("/records/{index}/definition"),
                value,
            };
            if result.insert(key.clone(), definition).is_some() {
                return Err(format!("duplicate quest definition {key} at {path}:1").into());
            }
        }
    }
    assert!(!result.is_empty(), "compiled quest inventory is empty");
    Ok(result)
}

fn text_field<'a>(value: &'a Value, pointer: &str) -> TestResult<&'a str> {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("expected a string at {pointer}").into())
}

fn array_field<'a>(value: &'a Value, pointer: &str) -> TestResult<&'a [Value]> {
    value
        .pointer(pointer)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(|| format!("expected an array at {pointer}").into())
}

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn indexed_records(index: &str, mut visit: impl FnMut(&Value) -> TestResult) -> TestResult {
    let root = repository();
    let index: Value = serde_json::from_slice(&std::fs::read(root.join(index))?)?;
    for shard in array_field(&index, "/shards")? {
        let path = shard.as_str().ok_or("content shard path")?;
        let document: Value = serde_json::from_slice(&std::fs::read(root.join(path))?)?;
        for record in array_field(&document, "/records")? {
            visit(record)?;
        }
    }
    Ok(())
}

fn item_definitions() -> TestResult<BTreeSet<String>> {
    let mut keys = BTreeSet::new();
    indexed_records("content/items/index.json", |row| {
        keys.insert(text_field(row, "/definition/identity/key")?.to_owned());
        Ok(())
    })?;
    Ok(keys)
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Finding {
    class: &'static str,
    subject: String,
}

fn finding(class: &'static str, subject: impl Into<String>) -> Finding {
    Finding {
        class,
        subject: subject.into(),
    }
}

fn walk<'a>(
    starts: impl IntoIterator<Item = &'a str>,
    edges: &BTreeMap<&'a str, Vec<&'a str>>,
) -> BTreeSet<&'a str> {
    let mut todo: Vec<_> = starts.into_iter().collect();
    let mut seen = BTreeSet::new();
    while let Some(key) = todo.pop() {
        if seen.insert(key) {
            todo.extend(edges.get(key).into_iter().flatten().copied());
        }
    }
    seen
}

fn check_recipe(
    recipe: &Value,
    binding: Option<&BoundQuest>,
    items: &BTreeSet<String>,
) -> TestResult<Vec<Finding>> {
    let mut findings = Vec::new();
    let stages = array_field(recipe, "/stages")?;
    let rewards = array_field(recipe, "/reward_intents")?;
    let mut edges = BTreeMap::new();
    let mut reverse: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut completions = BTreeSet::new();
    for stage in stages {
        let key = text_field(stage, "/key")?;
        let next = array_field(stage, "/next")?
            .iter()
            .map(|value| value.as_str().ok_or("stage successor key"))
            .collect::<Result<Vec<_>, _>>()?;
        for &target in &next {
            reverse.entry(target).or_default().push(key);
        }
        if next.is_empty()
            && (stage["kind"] == "complete"
                || binding.is_some_and(|binding| {
                    binding
                        .stages
                        .iter()
                        .any(|stage| stage.key == key && stage.completes)
                }))
        {
            completions.insert(key);
        }
        if edges.insert(key, next).is_some() {
            findings.push(finding("duplicate-stage", key));
        }
        for input in stage["target_items"].as_array().into_iter().flatten() {
            check_item(input, key, items, &mut findings)?;
        }
    }
    let first = stages.first().ok_or("empty quest recipe")?;
    let reachable = walk([text_field(first, "/key")?], &edges);
    let can_complete = walk(completions.iter().copied(), &reverse);
    for (&key, successors) in &edges {
        for target in successors {
            if !edges.contains_key(target) {
                findings.push(finding("unknown-successor", format!("{key}/{target}")));
            }
        }
        if !reachable.contains(key) {
            findings.push(finding("unreachable-stage", key));
        }
        if !can_complete.contains(key) {
            findings.push(finding("dead-end-stage", key));
        }
        if !successors.is_empty()
            && stages
                .iter()
                .any(|stage| stage["key"] == key && stage["kind"] == "complete")
        {
            findings.push(finding("transition-after-completion", key));
        }
    }
    let mut reward_keys = BTreeSet::new();
    for reward in rewards {
        let kind = text_field(reward, "/kind")?;
        let name = text_field(reward, "/name")?;
        let key = reward
            .pointer("/item/key")
            .and_then(Value::as_str)
            .unwrap_or(name);
        if !reward_keys.insert((kind, key)) {
            findings.push(finding("duplicate-reward", format!("{kind}/{key}")));
        }
        if completions.is_disjoint(&reachable) {
            findings.push(finding("unreachable-reward", format!("{kind}/{key}")));
        }
        check_item(reward, name, items, &mut findings)?;
    }
    Ok(findings)
}

fn check_item(
    operand: &Value,
    owner: &str,
    items: &BTreeSet<String>,
    findings: &mut Vec<Finding>,
) -> TestResult {
    if let Some(item) = operand.get("item") {
        let key = text_field(item, "/key")?;
        if !items.contains(key) {
            findings.push(finding("unknown-item", format!("{owner}/{key}")));
        }
    }
    Ok(())
}

fn recipe(definition: &Value) -> Option<&Value> {
    definition
        .get("recipe")
        .or_else(|| definition.pointer("/oteryn_recipe/payload/recipe"))
}

fn compiled_findings() -> TestResult<BTreeMap<String, String>> {
    let definitions = definitions()?;
    let items = item_definitions()?;
    let loaded = super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let bindings: BTreeMap<_, _> = catalogue
        .authored_bindings()
        .into_iter()
        .flat_map(|bindings| &bindings.quests)
        .map(|binding| (binding.quest.as_str(), binding))
        .collect();
    let content = native::Content::load(items.clone())?;
    let callbacks = super::reward_callbacks::offered_for(catalogue)?;
    let supply = supply::Supply::load(catalogue, &callbacks)?;
    let mut declared_claims = BTreeSet::new();
    indexed_records("content/interactions/reward_claims/index.json", |row| {
        declared_claims.insert(text_field(row, "/definition/identity/key")?.to_owned());
        Ok(())
    })?;
    let mut all_findings = BTreeMap::new();
    for (quest, definition) in &definitions {
        let mut findings = Vec::new();
        let mut claims = BTreeSet::new();
        for claim in definition.value["claims"].as_array().into_iter().flatten() {
            let key = text_field(claim, "/key")?;
            if !declared_claims.contains(key) {
                findings.push(finding("unknown-claim", key));
            }
            if !claims.insert(key) {
                findings.push(finding("duplicate-claim", key));
            }
        }
        if let Some(recipe) = recipe(&definition.value) {
            findings.extend(check_recipe(
                recipe,
                bindings.get(quest.as_str()).copied(),
                &items,
            )?);
        } else if claims.is_empty() {
            findings.push(finding("missing-route", quest));
        }
        if let Some(binding) = bindings.get(quest.as_str()) {
            native::check_tracks(binding, catalogue, &mut findings);
            supply.check(binding, &mut findings);
            if let Some(recipe) = recipe(&definition.value) {
                native::check_admission_and_rewards(recipe, binding, catalogue, &mut findings)?;
            }
            native::check_stage_reachability(binding, catalogue, &mut findings)?;
            for stage in &binding.stages {
                content.check(
                    &stage.key,
                    &serde_json::to_value(&stage.trigger)?,
                    &mut findings,
                );
            }
        }
        for callback in callbacks.iter().filter(|callback| callback.quest == *quest) {
            content.check(
                &callback.key,
                &serde_json::to_value(callback)?,
                &mut findings,
            );
        }
        findings.sort();
        findings.dedup();
        let location = format!("{}:1#{}", definition.path, definition.pointer);
        for entry in &findings {
            let id = format!(
                "{}\t{quest}\t{}\t{}:1",
                entry.class, entry.subject, definition.path
            );
            assert!(
                all_findings
                    .insert(
                        id,
                        format!("{quest} {location} {} {}", entry.class, entry.subject)
                    )
                    .is_none(),
                "finding IDs must be unique within a source file"
            );
        }
        println!("{quest} {location} findings={}", findings.len());
    }
    Ok(all_findings)
}

fn static_allowlist() -> TestResult<BTreeSet<String>> {
    let mut result = BTreeSet::new();
    for line in include_str!("quest_integrity_tests/static_allowlist.tsv").lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let (id, owner) = line.rsplit_once('\t').ok_or("allowlist owner")?;
        assert!(!owner.is_empty(), "allowlist entry requires an owning lane");
        assert!(
            result.insert(id.to_owned()),
            "duplicate allowlist entry {id}"
        );
    }
    Ok(result)
}

#[test]
fn compiled_quest_graph_integrity() -> TestResult {
    let allowlist = static_allowlist()?;
    let unlisted: Vec<_> = compiled_findings()?
        .into_iter()
        .filter_map(|(id, message)| (!allowlist.contains(&id)).then_some(message))
        .collect();
    assert!(unlisted.is_empty(), "{}", unlisted.join("\n"));
    Ok(())
}

#[test]
fn quest_static_allowlist_entries_still_occur() -> TestResult {
    let findings = compiled_findings()?;
    for entry in static_allowlist()? {
        assert!(
            findings.contains_key(&entry),
            "remove resolved entry {entry}"
        );
    }
    Ok(())
}

#[test]
fn quest_graph_detector_rejects_in_memory_mutations() -> TestResult {
    let definitions = definitions()?;
    let items = item_definitions()?;
    let original = recipe(&definitions["oteryn:quest.alawar_s_vault_quest"].value)
        .ok_or("known-good quest recipe")?;
    assert!(check_recipe(original, None, &items)?.is_empty());
    let mut disconnected = original.clone();
    disconnected["stages"][0]["next"] = serde_json::json!([]);
    let findings = check_recipe(&disconnected, None, &items)?;
    assert!(findings.contains(&finding("dead-end-stage", "s1")));
    assert!(findings.contains(&finding("unreachable-stage", "s2")));
    assert!(
        findings
            .iter()
            .any(|entry| entry.class == "unreachable-reward")
    );

    let mut duplicate = original.clone();
    let rewards = duplicate["reward_intents"]
        .as_array_mut()
        .ok_or("rewards")?;
    rewards.push(rewards[0].clone());
    assert!(
        check_recipe(&duplicate, None, &items)?
            .iter()
            .any(|entry| entry.class == "duplicate-reward")
    );

    let mut missing = original.clone();
    missing["reward_intents"][0]["item"]["key"] = "oteryn:item.c6.missing".into();
    assert!(
        check_recipe(&missing, None, &items)?
            .iter()
            .any(|entry| entry.class == "unknown-item"
                && entry.subject.ends_with("oteryn:item.c6.missing"))
    );
    Ok(())
}
