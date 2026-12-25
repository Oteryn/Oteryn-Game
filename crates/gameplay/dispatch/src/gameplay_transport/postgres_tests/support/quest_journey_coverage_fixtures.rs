use super::{TestResult, quest_catalogue_chests_fixtures, quest_container_chests_fixtures};
use super::{quest_data_journey_fixtures, quest_integrity_journey_fixtures};
use oteryn_gameplay_quests::quest::authored_bindings::compiled_quest_documents;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;

const REGISTERED: &str = include_str!("quest_journey_coverage/handwritten.tsv");
const ALLOWLIST: &str = include_str!("quest_journey_coverage/allowlist.tsv");

pub(super) fn coverage(check_vanished: bool) -> TestResult {
    let catalogue = quest_container_chests_fixtures::embedded_catalogue()?;
    let chests = quest_catalogue_chests_fixtures::cases()?;
    let authored = catalogue
        .authored_bindings()
        .ok_or("compiled authored bindings")?;
    let directory =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/gameplay_transport/postgres_tests");
    let mut handwritten = BTreeSet::new();
    for row in REGISTERED.lines().filter(|row| !row.starts_with('#')) {
        let [quest, file, test] = fields(row)?;
        let source = std::fs::read_to_string(directory.join(file))?;
        assert!(
            source.contains(&format!("#[test]\nfn {test}(")),
            "{quest} refers to missing mounted test {file}::{test}"
        );
        assert!(
            handwritten.insert(quest),
            "duplicate handwritten journey for {quest}"
        );
    }
    // A `slice` document proves only a part of its quest.
    let documented: BTreeSet<_> = super::quest_journey_document_fixtures::documents()?
        .into_iter()
        .filter(|document| document.journey)
        .map(|document| document.quest)
        .collect();
    let mut uncovered = BTreeSet::new();
    for (path, bytes) in compiled_quest_documents() {
        let shard: Value = serde_json::from_str(bytes)?;
        for row in shard["records"].as_array().ok_or("quest records")? {
            let definition = &row["definition"];
            let quest = definition["identity"]["key"].as_str().ok_or("quest key")?;
            let generic =
                authored.quests.iter().any(|bound| {
                    bound.quest == quest && quest_integrity_journey_fixtures::can_play(bound)
                }) || quest_data_journey_fixtures::plan(definition, quest, &catalogue, &chests)
                    .is_ok();
            if !handwritten.remove(quest) && !generic && !documented.contains(quest) {
                uncovered.insert(format!("journey-uncovered\t{quest}\t{path}:1"));
            }
        }
    }
    assert!(
        handwritten.is_empty(),
        "unknown quest in handwritten registry: {handwritten:?}"
    );

    let mut allowed = BTreeSet::new();
    for row in ALLOWLIST.lines().filter(|row| !row.starts_with('#')) {
        let [finding, quest, location, owner] = fields(row)?;
        assert!(!owner.is_empty(), "missing owning lane for {quest}");
        assert!(
            allowed.insert(format!("{finding}\t{quest}\t{location}")),
            "duplicate entry for {quest}"
        );
    }
    let unexpected: Vec<_> = if check_vanished {
        allowed.difference(&uncovered).collect()
    } else {
        uncovered.difference(&allowed).collect()
    };
    assert!(
        unexpected.is_empty(),
        "{} entries: {unexpected:#?}",
        if check_vanished {
            "remove covered"
        } else {
            "uncovered quest"
        }
    );
    Ok(())
}

fn fields<const N: usize>(row: &str) -> TestResult<[&str; N]> {
    row.split('\t')
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| format!("invalid quest journey coverage row {row:?}").into())
}
