use super::*;
use serde_json::{Value, json};

const NPC: &str = "oteryn:npc.entry_test";
const NAME: &str = "r4_entry_test.json";
/// Authored bindings name both, and no reward document of this crate does. Atui has no
/// dialogue; Wyda has one greeting line of her own.
const ATUI: &str = "oteryn:npc.atui";
const WYDA: &str = "oteryn:npc.wyda";

fn greeting() -> Value {
    json!({"schema": 1, "npcs": [{
        "npc": NPC,
        "greet": "Hello, |PLAYERNAME|.",
        "farewell": "Bye.",
        "walkaway": "Off you go.",
        "sources": ["oteryn-authored:content/quests/authored-recipes/entry-test.json"]
    }]})
}

fn model() -> Result<NpcServiceModel, String> {
    crate::content::NpcDataCatalogue::load(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
        std::ffi::OsStr::new("world"),
        crate::content::npc_catalogue_preproduction_limits(),
    )
    .map_err(|error| format!("{error:?}"))?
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

/// NPCs of the conversation triggers in the authored binding documents.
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
        assert!(bound.contains(key) && !reward_callback_npc(key), "{key}");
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

    // A greeting alone admits nobody, and a contact without a greeting stays closed.
    assert!(book(&model, &[], &document)?.get(ATUI).is_none());
    assert!(book(&model, &[ATUI], &greeting())?.get(ATUI).is_none());
    // A hand-listed greeting still needs its own native reward contact.
    let mut listed = load_reward_messages(&[(NAME, &document.to_string())])?;
    for row in &mut listed {
        row.entry = false;
    }
    assert!(admitted_messages(&listed, ATUI, &[ATUI]).is_none());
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
    let listed = load_reward_callback_npcs(&[]).ok_or("listed callbacks")?;
    assert!(!listed.contains(NPC));
    let mut contacts = load_reward_callback_npcs(&[(NAME, &callbacks)]).ok_or("entry callbacks")?;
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
fn embedded_entries_load_and_every_greeting_has_a_contact() -> Result<(), String> {
    load_reward_callback_npcs(R4_NPC_CALLBACKS).ok_or("embedded callback entries")?;
    let bound = bound_npcs()?;
    for row in load_reward_messages(R4_DIALOGUES_QUESTS)? {
        assert!(
            !row.entry || reward_messages(&row.npc).is_some() || bound.contains(&row.npc),
            "{}",
            row.npc
        );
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
