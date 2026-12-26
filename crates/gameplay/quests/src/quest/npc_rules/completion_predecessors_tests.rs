#[test]
fn qpkg3_edron_save_accepts_only_the_deployed_pin() -> Result<(), String> {
    let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let quest = "oteryn:quest.grave_danger_quest";
    let mut hash = [
        0x50, 0x54, 0x57, 0x5c, 0xd5, 0x5c, 0x76, 0x48, 0x05, 0x22, 0xbd, 0xc3, 0x1b, 0xab, 0x71,
        0x18, 0x73, 0xfc, 0x7d, 0xd8, 0x59, 0xb3, 0x83, 0x2d, 0x4b, 0xca, 0xcb, 0xee, 0xed, 0xe0,
        0x25, 0x9e,
    ];
    assert_ne!(loaded.catalogue().definition_hash(quest), Some(hash));
    assert!(
        super::super::legacy_defaults(loaded.catalogue(), quest, &hash)
            .ok_or("missing deployed Edron save pin")?
            .is_empty()
    );
    hash[0] ^= 1;
    assert!(super::super::legacy_defaults(loaded.catalogue(), quest, &hash).is_none());
    Ok(())
}

#[test]
fn m04_terminal_metadata_accepts_only_exact_previous_pins() -> Result<(), String> {
    let baseline: std::collections::BTreeMap<String, String> =
        serde_json::from_str(include_str!("fixtures/m04_pre_completion_hashes.json"))
            .map_err(|e| e.to_string())?;
    let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|e| format!("{e:?}"))?;
    for (quest, text) in baseline {
        let mut hash = [0u8; 32];
        for (i, byte) in hash.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).map_err(|e| e.to_string())?;
        }
        assert_ne!(loaded.catalogue().definition_hash(&quest), Some(hash));
        assert!(
            super::super::legacy_defaults(loaded.catalogue(), &quest, &hash)
                .ok_or("missing exact predecessor")?
                .is_empty()
        );
        hash[0] ^= 1;
        assert!(super::super::legacy_defaults(loaded.catalogue(), &quest, &hash).is_none());
        let source = super::super::NpcRuleCatalog::runtime().map_err(|e| e.to_string())?;
        assert_eq!(
            source
                .program(&quest)
                .ok_or("programme")?
                .document
                .rules
                .iter()
                .filter(|r| r.completes)
                .count(),
            1
        );
    }
    Ok(())
}
