use super::*;
use serde_json::{Value, json};

const NPC: &str = "oteryn:npc.entry_test";
const NAME: &str = "r4_entry_test.json";

fn greeting() -> Value {
    json!({"schema": 1, "npcs": [{
        "npc": NPC,
        "greet": "Hello, |PLAYERNAME|.",
        "farewell": "Bye.",
        "walkaway": "Off you go.",
        "sources": ["oteryn-authored:content/quests/authored-recipes/entry-test.json"]
    }]})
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
    let listed = load_reward_messages(&[])?.len();
    for row in &load_reward_messages(R4_DIALOGUES_QUESTS)?[listed..] {
        assert!(reward_messages(&row.npc).is_some(), "{}", row.npc);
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
