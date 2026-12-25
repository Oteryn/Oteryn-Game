use super::*;
use serde_json::{Value, json};

const NPC: &str = "oteryn:npc.entry_test";
const NAME: &str = "r4_entry_test.json";
/// Authored bindings name both. Atui has no dialogue, so the model generates his replies;
/// Wyda has one greeting line of her own.
const ATUI: &str = "oteryn:npc.atui";
const WYDA: &str = "oteryn:npc.wyda";
/// The boot admits her for her carried demand.
const DEMON_MOTHER: &str = "oteryn:npc.demon_mother";

fn greeting() -> Value {
    json!({"schema": 1, "npcs": [{
        "npc": NPC,
        "greet": "Hello, |PLAYERNAME|.",
        "farewell": "Bye.",
        "walkaway": "Off you go.",
        "sources": ["oteryn-authored:content/quests/authored-recipes/entry-test.json"]
    }]})
}

fn catalogue() -> Result<crate::content::NpcDataCatalogue, String> {
    crate::content::NpcDataCatalogue::load(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
        std::ffi::OsStr::new("world"),
        crate::content::npc_catalogue_preproduction_limits(),
    )
    .map_err(|error| format!("{error:?}"))
}

fn model() -> Result<NpcServiceModel, String> {
    catalogue()?
        .service_model_for_project()
        .map_err(|error| format!("{error:?}"))
}

fn book(
    model: &NpcServiceModel,
    native_npcs: &[&str],
    document: &Value,
) -> Result<NpcTalkBook, String> {
    let greetings = load_reward_messages(&[(NAME, &document.to_string())])?;
    Ok(NpcTalkBook::from_model_with_sources(
        model,
        native_npcs,
        world_change_journals::SOURCE,
        &greetings,
    ))
}

/// NPCs of the conversation triggers in the authored binding documents. A carried-use
/// callback admits no contact, as at the boot.
fn bound_npcs() -> Result<std::collections::BTreeSet<String>, String> {
    let root = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/authored-bindings"
    );
    let mut npcs = std::collections::BTreeSet::new();
    for file in std::fs::read_dir(root).map_err(|error| error.to_string())? {
        let path = file.map_err(|error| error.to_string())?.path();
        if path.extension().is_none_or(|extension| extension != "json") {
            continue;
        }
        let text = std::fs::read_to_string(&path).map_err(|error| error.to_string())?;
        let document: Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
        for quest in document["quests"].as_array().into_iter().flatten() {
            for stage in quest["stages"].as_array().into_iter().flatten() {
                let trigger = &stage["trigger"];
                if trigger["kind"] != "npc_dialogue" {
                    continue;
                }
                let alternatives = trigger["alternatives"].as_array().into_iter().flatten();
                for npc in alternatives
                    .chain([&trigger["callback"]])
                    .filter_map(|callback| callback["npc"].as_str())
                {
                    npcs.insert(npc.to_owned());
                }
            }
        }
    }
    Ok(npcs)
}

#[test]
fn entry_greeting_opens_an_npc_known_only_through_a_binding() -> Result<(), String> {
    let bound = bound_npcs()?;
    let model = model()?;
    let mut document = greeting();
    let mut wyda = document["npcs"][0].clone();
    document["npcs"][0]["npc"] = json!(ATUI);
    document["npcs"][0]["greeting_words"] = json!(["ashari", "well met"]);
    wyda["npc"] = json!(WYDA);
    document["npcs"].as_array_mut().ok_or("npcs")?.push(wyda);

    let native = book(&model, &[ATUI, WYDA], &document)?;
    for key in [ATUI, WYDA] {
        assert!(bound.contains(key), "{key}");
        let entry = native.get(key).ok_or(key)?;
        assert_eq!(entry.farewell(), "Bye.", "{key}");
        assert_eq!(entry.walkaway(), "Off you go.", "{key}");
    }
    let atui = native.get(ATUI).ok_or(ATUI)?;
    assert_eq!(atui.greeting_reply, "Hello, |PLAYERNAME|.");
    assert!(atui.matches_greeting("Well met!") && atui.matches_greeting("ashari"));
    assert!(!atui.matches_greeting("hi"));
    // Her own focus line keeps its precedence over quest contact copy.
    let wyda = native.get(WYDA).ok_or(WYDA)?;
    assert_eq!(
        wyda.greeting_reply,
        "What? A mundane talking to me? Amusing."
    );
    assert!(wyda.matches_greeting("hi"));

    let mut document = greeting();
    document["npcs"][0]["npc"] = json!(DEMON_MOTHER);
    let demand = book(&model, &[DEMON_MOTHER], &document)?;
    assert_eq!(
        demand.get(DEMON_MOTHER).ok_or(DEMON_MOTHER)?.farewell(),
        "Bye."
    );

    // Another NPC's greeting changes nothing for a contact without dialogue: he keeps the
    // replies that the model generates.
    let generated = model
        .npcs()
        .iter()
        .find(|(reference, _)| reference.key == ATUI)
        .and_then(|(_, npc)| npc.generated_replies.as_ref())
        .ok_or("generated replies")?;
    let other = book(&model, &[ATUI], &greeting())?;
    let atui = other.get(ATUI).ok_or(ATUI)?;
    assert_eq!(atui.greeting_reply, generated.greeting.text);
    assert_ne!(atui.greeting_reply, "Hello, |PLAYERNAME|.");
    assert!(atui.matches_greeting("hi") && !atui.matches_greeting("ashari"));
    // An NPC that no document names: a greeting alone admits nobody, and a hand-listed
    // greeting still needs its own native reward contact.
    let mut rows = load_reward_messages(&[(NAME, &greeting().to_string())])?;
    assert!(admitted_messages(&rows, NPC, &[NPC]).is_some());
    assert!(admitted_messages(&rows, NPC, &[]).is_none());
    for row in &mut rows {
        row.entry = false;
    }
    assert!(admitted_messages(&rows, NPC, &[NPC]).is_none());
    Ok(())
}

#[test]
fn a_greeting_word_that_can_never_match_is_refused() -> Result<(), String> {
    let model = model()?;
    for alias in ["", "  ", "!?", "-"] {
        let mut document = greeting();
        document["npcs"][0]["npc"] = json!(ATUI);
        document["npcs"][0]["greeting_words"] = json!(["ashari", alias]);
        let error = book(&model, &[ATUI], &document).err().unwrap_or_default();
        assert!(
            error.starts_with(NAME) && error.contains("greeting word"),
            "{alias:?}: {error}"
        );
    }
    Ok(())
}

#[test]
fn quest_contact_and_greeting_register_from_their_documents_alone() -> Result<(), String> {
    let callbacks = json!({"schema": 1, "callbacks": [{"npc": NPC}]}).to_string();
    let listed = load_reward_callback_npcs(&[])?;
    assert!(!listed.contains(NPC));
    let mut contacts = load_reward_callback_npcs(&[(NAME, &callbacks)])?;
    assert!(contacts.remove(NPC));
    assert_eq!(contacts, listed);

    let listed = load_reward_messages(&[])?;
    let messages = load_reward_messages(&[(NAME, &greeting().to_string())])?;
    assert_eq!(messages.len(), listed.len() + 1);
    let added = messages.last().ok_or("entry greeting")?;
    assert_eq!(added.npc, NPC);
    assert_eq!(added.greet, "Hello, |PLAYERNAME|.");
    Ok(())
}

#[test]
fn invalid_greeting_entries_are_refused_with_their_file_name() -> Result<(), String> {
    let refused = |document: &Value, reason: &str| {
        let error = load_reward_messages(&[(NAME, &document.to_string())])
            .err()
            .unwrap_or_default();
        assert!(
            error.starts_with(NAME) && error.contains(reason),
            "{reason}: {error}"
        );
    };
    for pointer in ["", "/npcs/0"] {
        let mut bad = greeting();
        bad.pointer_mut(pointer).ok_or(pointer)?["unknown"] = json!(true);
        refused(&bad, "unknown field");
    }
    let mut bad = greeting();
    bad["schema"] = json!(2);
    refused(&bad, "schema");
    let mut bad = greeting();
    bad["npcs"][0]["npc"] = json!("oteryn:npc.rafzan");
    refused(&bad, "duplicate greeting");
    Ok(())
}

#[test]
fn an_invalid_document_fails_the_boot_binding_with_its_file_name() -> Result<(), String> {
    let catalogue = catalogue()?;
    let model = catalogue
        .service_model_for_project()
        .map_err(|error| format!("{error:?}"))?;
    let mut bad = greeting();
    bad["schema"] = json!(2);
    let greetings = load_reward_messages(&[(NAME, &bad.to_string())]).map(|_| ());
    let mut contacts = Vec::new();
    for text in [
        "{",
        r#"{"schema": 1, "callbacks": [{}]}"#,
        r#"{"schema": 2, "callbacks": []}"#,
    ] {
        contacts.push(load_reward_callback_npcs(&[(NAME, text)]).map(|_| ()));
    }
    let mut book = NpcTalkBook::from_model(&model);
    for documents in contacts.into_iter().chain([greetings]) {
        let error: &'static str = documents.err().ok_or("document was admitted")?.leak();
        assert!(error.starts_with(NAME), "{error}");
        assert_eq!(
            book.bind_with_documents(Err(error), &catalogue, &model, |_| None),
            Err(crate::npc_voice::VoiceError::QuestDocument(error))
        );
    }
    assert!(book.source_walks().is_none());
    Ok(())
}

#[test]
fn embedded_talk_documents_pass_the_boot_check() {
    assert_eq!(check_documents(), Ok(()));
    assert!(event_offers("{").is_none());
    assert!(world_change_journals::npc_keys("{").is_none());
}

/// The Quest crate checks that the boot admits a contact for each entry greeting
/// (`every_entry_greeting_has_a_contact`), because only it can see all of them.
#[test]
fn embedded_entries_load_and_equal_their_directories() -> Result<(), String> {
    reward_callback_npcs()?;
    reward_greetings()?;
    for (directory, embedded) in [
        ("quests/npc-callbacks", R4_NPC_CALLBACKS),
        ("dialogues/quests", R4_DIALOGUES_QUESTS),
    ] {
        let path = format!(
            "{}/../../../content/{directory}",
            env!("CARGO_MANIFEST_DIR")
        );
        let mut documents = Vec::new();
        for file in std::fs::read_dir(&path).map_err(|error| format!("{path}: {error}"))? {
            let file = file.map_err(|error| error.to_string())?;
            let name = file.file_name().to_string_lossy().into_owned();
            if name.starts_with("r4_") {
                let text = std::fs::read_to_string(file.path())
                    .map_err(|error| format!("{name}: {error}"))?;
                documents.push((name, text));
            }
        }
        documents.sort();
        let embedded: Vec<_> = embedded
            .iter()
            .map(|(name, text)| ((*name).to_owned(), (*text).to_owned()))
            .collect();
        assert!(embedded == documents, "{directory}");
    }
    Ok(())
}

#[test]
fn revision_material_is_unchanged_without_entries() {
    for listed in [REWARD_CALLBACKS, REWARD_GREETINGS] {
        assert_eq!(with_entries(listed, &[]).join("\0"), listed.join("\0"));
        assert_ne!(
            with_entries(listed, &[(NAME, "{}")]).join("\0"),
            listed.join("\0")
        );
    }
}
