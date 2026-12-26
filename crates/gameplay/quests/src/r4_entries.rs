use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, de::DeserializeOwned};

macro_rules! entries {
    ($(#[$attribute:meta])* $symbol:ident, $stem:literal) => {
        $(#[$attribute])*
        pub(crate) static $symbol: &[(&str, &str)] = {
            const INDEX: &[[u8; 8]] =
                include_bytes!(concat!(env!("OUT_DIR"), "/r4_", $stem, ".lengths"))
                    .as_chunks()
                    .0;
            const DATA: &str = include_str!(concat!(env!("OUT_DIR"), "/r4_", $stem, ".txt"));
            &unpack::<{ INDEX.len() }>(DATA, INDEX)
        };
    };
}

entries!(R4_AUTHORED_BINDINGS, "authored_bindings");
entries!(R4_CLAIM_SETS, "claim_sets");
entries!(R4_CLASSIC_TALK, "classic_talk");
entries!(R4_DEFINITION_PINS, "definition_pins");
entries!(R4_DEFINITION_PREDECESSORS, "definition_predecessors");
entries!(R4_HUNTING_TASKS, "hunting_tasks");
entries!(R4_JOURNALS, "journals");
entries!(R4_KILL_COUNTERS, "kill_counters");
entries!(R4_KILL_OBJECTIVES, "kill_objectives");
entries!(R4_MECHANIC_TABLES, "mechanic_tables");
entries!(R4_NATIVE_COUNTERPARTS, "native_counterparts");
entries!(R4_NATIVE_DEATH_BINDINGS, "native_death_bindings");
entries!(R4_NATIVE_REWARD_CALLBACKS, "native_reward_callbacks");
entries!(R4_NPC_CALLBACKS, "npc_callbacks");
entries!(R4_NPC_PROGRAMMES, "npc_programmes");
entries!(R4_NPC_SOURCE_CUSTODY, "npc_source_custody");
entries!(R4_PERSONAL_EVENTS, "personal_events");
entries!(R4_PERSONAL_WORLD_PROGRAMS, "personal_world_programs");
entries!(R4_PUBLISHED_PINS, "published_pins");
entries!(R4_SHARED_PROGRESS, "shared_progress");
entries!(R4_SHARED_WORLD_TRACKS, "shared_world_tracks");
entries!(R4_WORLD_CALLBACKS, "world_callbacks");
entries!(R4_WORLD_CONTRIBUTIONS, "world_contributions");

// Each index row holds the byte lengths of one filename and its JSON document.
const fn unpack<const N: usize>(
    mut data: &'static str,
    index: &[[u8; 8]],
) -> [(&'static str, &'static str); N] {
    let mut entries = [("", ""); N];
    let mut i = 0;
    while i < N {
        let [a, b, c, d, e, f, g, h] = index[i];
        let (name, rest) = data.split_at(u32::from_le_bytes([a, b, c, d]) as usize);
        let (document, rest) = rest.split_at(u32::from_le_bytes([e, f, g, h]) as usize);
        entries[i] = (name, document);
        data = rest;
        i += 1;
    }
    entries
}

/// Parse the rows of `{"schema": 1, "rows": [...]}` documents, each with the name of its file.
pub(crate) fn parse_rows<'a, T: DeserializeOwned>(
    documents: &[(&'a str, &str)],
) -> Result<Vec<(&'a str, T)>, String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Document<T> {
        schema: u32,
        rows: Vec<T>,
    }

    let mut rows = Vec::new();
    for &(name, text) in documents {
        let document: Document<T> =
            serde_json::from_str(text).map_err(|error| format!("{name}: {error}"))?;
        if document.schema != 1 || document.rows.is_empty() {
            return Err(format!("{name}: entry schema or empty rows"));
        }
        rows.extend(document.rows.into_iter().map(|row| (name, row)));
    }
    Ok(rows)
}

/// A written `null` is refused; only a field left out is `None`.
pub(crate) fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

/// Put the names of the entry files in front of an error that carries a key of one of their rows.
/// `owners` pairs each entry row's key with its file name.
pub(crate) fn name_entries(error: String, owners: &[(String, &str)]) -> String {
    let names: BTreeSet<&str> = owners
        .iter()
        .filter(|(key, _)| {
            error
                .split(' ')
                .any(|word| word.trim_end_matches(':') == key)
        })
        .map(|(_, name)| *name)
        .collect();
    if names.is_empty() {
        return error;
    }
    let names: Vec<_> = names.into_iter().collect();
    format!("{}: {error}", names.join(", "))
}

/// The entry documents of one `content/quests` directory, read from disk so that a file the
/// packer lost still counts on the expected side of a test.
#[cfg(test)]
pub(crate) fn documents(directory: &str) -> Result<Vec<(String, String)>, String> {
    let path = format!(
        "{}/../../../content/quests/{directory}",
        env!("CARGO_MANIFEST_DIR")
    );
    let mut documents = Vec::new();
    for file in std::fs::read_dir(&path).map_err(|error| format!("{path}: {error}"))? {
        let file = file.map_err(|error| error.to_string())?;
        let name = file.file_name().to_string_lossy().into_owned();
        if name.starts_with("r4_") {
            let text =
                std::fs::read_to_string(file.path()).map_err(|error| format!("{name}: {error}"))?;
            documents.push((name, text));
        }
    }
    documents.sort();
    Ok(documents)
}

/// Rows of one array field of those documents.
#[cfg(test)]
pub(crate) fn rows(directory: &str, field: &str) -> Result<Vec<serde_json::Value>, String> {
    let mut rows = Vec::new();
    for (name, text) in documents(directory)? {
        let document: serde_json::Value =
            serde_json::from_str(&text).map_err(|error| format!("{name}: {error}"))?;
        rows.extend(document[field].as_array().into_iter().flatten().cloned());
    }
    Ok(rows)
}

/// Every track that a native-death, reward or World document declares, counts in, stores or
/// operates on. The loader registers each of these keys unless it already knows it, so a gate on
/// a registered track adds nothing: compare the union with the other known keys, never a sum.
#[cfg(test)]
pub(crate) fn document_tracks(document: &serde_json::Value) -> Vec<String> {
    let mut keys = Vec::new();
    for track in document["tracks"].as_array().into_iter().flatten() {
        keys.push(&track["key"]);
    }
    for callback in document["callbacks"].as_array().into_iter().flatten() {
        keys.push(&callback["counter"]["track"]);
        for field in ["storage", "state_ops", "state_operations"] {
            for state in callback[field].as_array().into_iter().flatten() {
                keys.push(&state["track"]);
            }
        }
    }
    keys.into_iter()
        .filter_map(|key| key.as_str().map(str::to_owned))
        .collect()
}

#[cfg(test)]
#[test]
fn embedded_entries_equal_their_directories() -> Result<(), String> {
    for (directory, embedded) in [
        ("authored-bindings", R4_AUTHORED_BINDINGS),
        ("claim-sets", R4_CLAIM_SETS),
        ("classic-talk", R4_CLASSIC_TALK),
        ("definition-pins", R4_DEFINITION_PINS),
        ("definition-predecessors", R4_DEFINITION_PREDECESSORS),
        ("hunting-tasks", R4_HUNTING_TASKS),
        ("journals", R4_JOURNALS),
        ("kill-counters", R4_KILL_COUNTERS),
        ("kill-objectives", R4_KILL_OBJECTIVES),
        ("mechanic-tables", R4_MECHANIC_TABLES),
        ("native-counterparts", R4_NATIVE_COUNTERPARTS),
        ("native-death-bindings", R4_NATIVE_DEATH_BINDINGS),
        ("native-reward-callbacks", R4_NATIVE_REWARD_CALLBACKS),
        ("npc-callbacks", R4_NPC_CALLBACKS),
        ("npc-programmes", R4_NPC_PROGRAMMES),
        ("npc-source-custody", R4_NPC_SOURCE_CUSTODY),
        ("personal-events", R4_PERSONAL_EVENTS),
        ("personal-world-programs", R4_PERSONAL_WORLD_PROGRAMS),
        ("published-pins", R4_PUBLISHED_PINS),
        ("shared-progress", R4_SHARED_PROGRESS),
        ("shared-world-tracks", R4_SHARED_WORLD_TRACKS),
        ("world-callbacks", R4_WORLD_CALLBACKS),
        ("world-contributions", R4_WORLD_CONTRIBUTIONS),
    ] {
        let embedded: Vec<_> = embedded
            .iter()
            .map(|(name, text)| ((*name).to_owned(), (*text).to_owned()))
            .collect();
        assert!(embedded == documents(directory)?, "{directory}");
    }
    Ok(())
}
