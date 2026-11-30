#![allow(clippy::expect_used)]

#[path = "../../examples/support/item_fx_audio_raw_import.rs"]
mod raw;
use oteryn_game_server::content::*;
use serde_json::Value;

fn limits() -> ProjectEvidenceLimits {
    ProjectEvidenceLimits {
        max_documents: 11,
        max_document_bytes: 96_000_000,
        max_total_bytes: 160_000_000,
        max_json_depth: 24,
        max_decoded_fields: 10_000,
        max_string_bytes: 7_000_000,
        max_locator_bytes: 160,
        max_locator_segments: 8,
        max_reference_records: 1,
        max_import_records: 1,
        max_reimport_states: raw::STATE_COUNT,
    }
}
fn draft() -> ProjectV2Draft {
    let mut imports = Vec::new();
    assert_eq!(raw::append(&mut imports), Ok(296));
    ProjectV2Draft {
        core: ProjectDraft {
            project_revision: "raw-intake-r1".into(),
            package_key: "oteryn:content.world-project".into(),
            semantic_schema_version: "reference-schema-v1".into(),
            licensing_metadata: "PENDING".into(),
            world_id: "0123456789ab70cd8ef0123456789abc".into(),
            coordinate_frame: "global-target-2026-09-27".into(),
            records: vec![],
            imports,
            metadata: vec![],
        },
        state: ProjectV2State::default(),
    }
}
#[test]
fn raw_evidence_is_typed_inert_lossless_and_canonical_roundtrip() {
    let candidate = draft();
    let states = &candidate.core.imports[0].reimport_states;
    assert_eq!(states.len(), 296);
    assert_eq!(
        states
            .iter()
            .filter(|s| s.field_path.ends_with("raw-contextual-frame"))
            .count(),
        1
    );
    assert!(states.iter().all(|s| s.baseline.is_none()
        && s.local.is_none()
        && matches!(&s.upstream, Some(CandidateValue::Text(_)))
        && s.decision == decide_reimport(&s.baseline, &s.upstream, &s.local)));
    let docs = CanonicalProjectDocuments::from_v2_draft(candidate, limits())
        .expect("raw canonical writer");
    let parsed = ProjectSnapshot::new(docs.documents().clone(), limits())
        .expect("bounded snapshot")
        .parse(limits())
        .expect("strict source parser");
    assert_eq!(
        parsed
            .canonical_documents(limits())
            .expect("rewrite")
            .documents(),
        docs.documents()
    );
    assert!(parsed.migrate_to_v2().core.records.is_empty());
    assert!(parsed.v2().expect("v2 state").item_authoring.is_empty());
}
#[test]
fn existing_all_twenty_six_batches_preserved_idempotently_and_conflict_atomic() {
    let value: Value = serde_json::from_slice(include_bytes!(
        "../../../../content/world/provenance/imports.json"
    ))
    .expect("repository imports");
    let mut batches: Vec<ImportBatch> =
        serde_json::from_value(value["batches"].clone()).expect("typed repository imports");
    batches.retain(|b| b.batch_id != raw::BATCH_ID);
    // #1807 adds 4 monster-full-mechanics batches and 4 crystal reimport states, measured.
    // #2546 adds the official creature-balance batch without reimport states.
    // #2673 adds the drown-protection item batch without reimport states.
    // E06 adds the client market mint and the Crystal market parity batches, without states.
    // This count is refreshed by the normal repin_rust_inventory source tool.
    assert_eq!(batches.len(), 41);
    let cake = batches
        .iter()
        .filter(|batch| batch.batch_id == "seasonal-cake-creature-crystal-201189f-r1")
        .collect::<Vec<_>>();
    assert_eq!(cake.len(), 1, "one separately qualified Cake source batch");
    let thaian = batches
        .iter()
        .filter(|batch| batch.batch_id == "questpc7-thaian-wiki-chosen-r1")
        .collect::<Vec<_>>();
    assert_eq!(
        thaian.len(),
        1,
        "one separately qualified Thaian source batch"
    );
    let raid_spawn = batches
        .iter()
        .filter(|batch| batch.batch_id == "crystal-spawn-creatures-201189f-r1")
        .collect::<Vec<_>>();
    assert_eq!(
        raid_spawn.len(),
        1,
        "one Crystal spawn Creature source batch"
    );
    let parity: Vec<_> = batches
        .iter()
        .filter(|batch| batch.batch_id == "creature-parity-crystal-201189f-r1")
        .collect();
    assert_eq!(parity.len(), 1, "one Crystal creature parity source batch");
    assert_eq!(
        parity[0].source_artifact_sha256,
        world_project_sha256(include_bytes!(
            "../../../../imports/crystalserver/creature-parity-201189f.json"
        ))
    );
    assert!(parity[0].candidates.is_empty());
    assert!(parity[0].reimport_states.is_empty());
    let delta_spawn = batches
        .iter()
        .filter(|batch| batch.batch_id == "crystal-spawn-delta-creatures-201189f8-r1")
        .collect::<Vec<_>>();
    assert_eq!(
        delta_spawn.len(),
        1,
        "one Crystal spawn delta Creature source batch"
    );
    let cyclopedia = batches
        .iter()
        .filter(|batch| batch.batch_id == "cyclopedia-creatures-crystal-201189f-r1")
        .collect::<Vec<_>>();
    assert_eq!(
        cyclopedia.len(),
        1,
        "one separately qualified Cyclopedia source batch"
    );
    assert_eq!(
        cyclopedia[0].source_artifact_sha256,
        world_project_sha256(include_bytes!(
            "../../../../imports/crystalserver/cyclopedia-creatures-201189f.json"
        ))
    );
    let jester: Vec<_> = batches
        .iter()
        .filter(|batch| batch.batch_id == "forgottenserver-undead-jester-r1")
        .collect();
    assert_eq!(
        jester.len(),
        1,
        "one separately qualified Jester source batch"
    );
    assert_eq!(
        jester[0].source_artifact_sha256,
        world_project_sha256(include_bytes!(
            "../../../../docs/reference/content-prep/prey-content-1/creature-source-profiles/undead_jester.json"
        ))
    );
    assert_eq!(
        batches.len()
            - cake.len()
            - thaian.len()
            - delta_spawn.len()
            - cyclopedia.len()
            - jester.len()
            - parity.len()
            - raid_spawn.len(),
        34,
        "all historical source batches retained"
    );
    assert_eq!(
        delta_spawn[0].source_artifact_sha256,
        world_project_sha256(include_bytes!(
            "../../../../imports/crystalserver/spawn-delta-creatures-201189f8.json"
        ))
    );
    let cake = cake[0];
    assert_eq!(cake.source_repository, "zimbadev/crystalserver");
    assert_eq!(
        cake.source_generation_profile,
        "OTERYN_SEASONAL_CREATURE_ADMISSION/v1"
    );
    assert_eq!(
        cake.source_revision,
        "crystalserver-creature-1530:201189f871d23597b82caf88fd611454a2ddefb8"
    );
    assert_eq!(
        cake.mapper_revision,
        "201189f871d23597b82caf88fd611454a2ddefb8"
    );
    assert_eq!(
        cake.source_artifact_sha256,
        world_project_sha256(include_bytes!(
            "../../../../tools/content-schema/native-gameplay/cake-creature-admission.json"
        ))
    );
    assert!(cake.candidates.is_empty());
    assert!(cake.reimport_states.is_empty());
    let thaian = thaian[0];
    assert_eq!(thaian.source_repository, "tibiawiki.com.br");
    assert_eq!(
        thaian.source_generation_profile,
        "OTERYN_QUESTPC7_THAIAN_AUTHORING/v1"
    );
    assert_eq!(
        thaian.source_revision,
        "questpc7-thaian-wiki-445240-chosen-r1"
    );
    assert_eq!(thaian.mapper_revision, "creature-admission-r1");
    assert_eq!(
        thaian.source_artifact_sha256,
        world_project_sha256(include_bytes!(
            "../../../../tools/content-schema/quest-authoring/questpc7-thaian-authoring.json"
        ))
    );
    assert!(thaian.candidates.is_empty());
    assert!(thaian.reimport_states.is_empty());
    let raid_spawn = raid_spawn[0];
    assert_eq!(raid_spawn.source_repository, "zimbadev/crystalserver");
    assert_eq!(
        raid_spawn.source_artifact_sha256,
        world_project_sha256(include_bytes!(
            "../../../../imports/crystalserver/spawn-delta-creatures-201189f.json"
        ))
    );
    assert!(raid_spawn.candidates.is_empty());
    assert!(raid_spawn.reimport_states.is_empty());
    assert_eq!(
        batches
            .iter()
            .map(|b| b.reimport_states.len())
            .sum::<usize>(),
        108
    );
    let prior = batches.clone();
    assert_eq!(raw::append(&mut batches), Ok(296));
    assert_eq!(&batches[..prior.len()], prior.as_slice());
    let once = batches.clone();
    assert_eq!(raw::append(&mut batches), Ok(0));
    assert_eq!(batches, once);
    batches
        .last_mut()
        .expect("raw batch")
        .mapper_revision
        .push_str("-opposed");
    let opposed = batches.clone();
    assert!(raw::append(&mut batches).is_err());
    assert_eq!(batches, opposed);
    batches.push(once.last().expect("raw batch").clone());
    let duplicate = batches.clone();
    assert!(raw::append(&mut batches).is_err());
    assert_eq!(batches, duplicate);
}
#[test]
fn strict_unknown_duplicate_malformed_text_and_false_decision_reject() {
    assert!(CanonicalProjectDocuments::from_v2_draft(draft(), limits()).is_ok());
    let text = std::str::from_utf8(raw::PAYLOAD).expect("payload utf8");
    let unknown = text.replacen("{", "{\"unowned\":true,", 1);
    let duplicate = text.replacen("{", "{\"batch_id\":\"duplicate\",", 1);
    for malformed in [unknown, duplicate] {
        assert!(serde_json::from_str::<ImportBatch>(&malformed).is_err());
    }
    let mut malformed: Value = serde_json::from_slice(raw::PAYLOAD).expect("payload");
    malformed["reimport_states"][0]["upstream"]["value"] = Value::Bool(true);
    assert!(serde_json::from_value::<ImportBatch>(malformed).is_err());
    let mut false_decision = draft();
    false_decision.core.imports[0].reimport_states[295].decision = ReimportDecision::Unchanged;
    assert!(CanonicalProjectDocuments::from_v2_draft(false_decision, limits()).is_err());
    let mut finite = limits();
    finite.max_reimport_states = 295;
    assert!(CanonicalProjectDocuments::from_v2_draft(draft(), finite).is_err());
}
