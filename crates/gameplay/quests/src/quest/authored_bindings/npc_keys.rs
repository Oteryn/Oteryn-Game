//! NPC greeting admission follows the same closed binding registry as the executor.
use super::*;

/// Canonical NPC keys with an admitted authored TALK executor at native boot.
/// Carried-use callbacks and world stages do not admit NPC greetings.
pub fn native_dialogue_npcs() -> Result<Vec<String>, String> {
    let Some(bindings) = embedded::load()? else {
        return Ok(Vec::new());
    };
    bindings.verify_embedded_recipe_evidence()?;
    Ok(bindings
        .reward_callbacks()
        .filter(|callback| callback.carried_item.is_none())
        .map(|callback| callback.npc.clone())
        .chain([crate::quest::carried_demand::LULLABY_NPC.to_owned()])
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_boot_admits_the_production_talk_npc_without_a_source_program() -> Result<(), String> {
        let keys = native_dialogue_npcs()?;
        assert!(keys.iter().any(|key| key == "oteryn:npc.smaralda"));
        assert!(keys.windows(2).all(|pair| pair[0] < pair[1]));
        let bindings = embedded::load()?.ok_or("production bindings")?;
        let expected = bindings
            .reward_callbacks()
            .filter(|callback| callback.carried_item.is_none())
            .map(|callback| callback.npc.clone())
            .chain([crate::quest::carried_demand::LULLABY_NPC.to_owned()])
            .collect::<BTreeSet<_>>();
        assert_eq!(keys.into_iter().collect::<BTreeSet<_>>(), expected);
        Ok(())
    }

    /// The NPCs that an entry greeting can open: the native contacts of the boot
    /// (`bundle_npcs.rs`), the contacts of the entry callbacks and the quest merchants.
    fn greeting_contacts() -> Result<BTreeSet<String>, String> {
        let programs = crate::quest::npc_rules::NpcRuleCatalog::runtime()
            .map_err(|error| format!("{error:?}"))?;
        let mut contacts: BTreeSet<String> = native_dialogue_npcs()?.into_iter().collect();
        for program in programs.programs() {
            contacts.extend(program.document.rules.iter().map(|rule| rule.npc.clone()));
        }
        for reward in crate::quest::reward_callbacks::load()? {
            if reward.carried_item.is_none() {
                contacts.insert(reward.npc);
            }
        }
        // The boot names Viola and Gruffy itself.
        contacts.extend(["oteryn:npc.viola", "oteryn:npc.gruffy"].map(str::to_owned));
        // The talk book opens every contact of an entry callback, carried use included.
        let mut rows = crate::r4_entries::rows("npc-callbacks", "callbacks")?;
        for source in [
            include_str!("../../../../../../content/quests/shared-quest-shops.json"),
            include_str!("../../../../../../content/npcs/farmine-quest-shops.json"),
        ] {
            let document: serde_json::Value =
                serde_json::from_str(source).map_err(|error| error.to_string())?;
            rows.extend(document["shops"].as_array().ok_or("shops")?.iter().cloned());
        }
        for row in rows {
            contacts.insert(row["npc"].as_str().ok_or("contact")?.to_owned());
        }
        Ok(contacts)
    }

    #[test]
    fn every_entry_greeting_has_a_contact() -> Result<(), String> {
        let contacts = greeting_contacts()?;
        for row in crate::r4_entries::rows("../dialogues/quests", "npcs")? {
            let npc = row["npc"].as_str().ok_or("greeting npc")?;
            assert!(contacts.contains(npc), "{npc}");
        }
        for npc in [
            crate::quest::carried_demand::LULLABY_NPC,
            // A program rule, a conversation binding and a merchant.
            "oteryn:npc.albinius",
            "oteryn:npc.smaralda",
            "oteryn:npc.yaman",
        ] {
            assert!(contacts.contains(npc), "{npc}");
        }
        assert!(!contacts.contains("oteryn:npc.unqualified"));
        // His only binding is a carried use, which admits no conversation.
        assert!(!native_dialogue_npcs()?.contains(&"oteryn:npc.albinius".to_owned()));
        Ok(())
    }
}
