//! Premium gates passage to Edron. The Hero Cave box itself is a once-only claim.
use super::{
    Dependencies, TestResult,
    fixture::{self, Harness, debug},
    npcfix_m38_travel_guards_fixtures::NoPremium,
    prepare_current_session, quest_catalogue_chests_fixtures as chests,
    quest_container_chests_fixtures::embedded_catalogue,
    quest_data_journey_fixtures as journey,
};
use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
use crate::durability::npc_travel::TravelRefusal;
use crate::gameplay_transport::NpcTalkBook;
use oteryn_gameplay_quests::quest::authored_bindings::compiled_quest_documents;
use serde_json::Value;
use std::time::Instant;

#[test]
fn edron_access_and_adorned_uh_rune_claim() -> TestResult {
    if fixture::configured_admin()?.is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run("adorned_uh", || {
        fixture::run(async |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "adorned_access", true, false).await?;
            let result = free_passage_refused(&h).await;
            h.cleanup().await?;
            result
        })?;
        premium_journey()
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED adorned_uh duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn free_passage_refused(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let owner = deps.owner(h, &authority);
    let fence = owner
        .current_quest_fence(deps.admitted.game_session_id)
        .await
        .map_err(|()| "current fence")?
        .ok_or("current fence")?;
    let catalogue = NpcDataCatalogue::load(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
        std::ffi::OsStr::new("world"),
        npc_catalogue_preproduction_limits(),
    )
    .map_err(debug)?;
    let book = NpcTalkBook::from_model(&catalogue.service_model_for_project().map_err(debug)?);
    let route = book
        .get("oteryn:npc.captain_bluebear")
        .and_then(|npc| npc.travel_routes.iter().find(|r| r.route.key == "edron"))
        .ok_or("Edron passage")?;
    assert_eq!(
        h.root
            .quote_npc_travel(&authority, &h.node, fence, route.clone(), &NoPremium)
            .await
            .map_err(debug)?,
        Err(TravelRefusal::PremiumRequired)
    );
    Ok(())
}

// A fresh Premium character starts on the final floor. Walk the pinned map,
// use the box and check the claimed track, completion and refusal after reload.
fn premium_journey() -> TestResult {
    let catalogue = embedded_catalogue()?;
    let cases = chests::cases()?;
    for (_, document) in compiled_quest_documents() {
        let shard: Value = serde_json::from_str(document)?;
        for record in shard["records"].as_array().ok_or("quest records")? {
            let definition = &record["definition"];
            if definition["display_name"] != "Adorned UH Rune Quest" {
                continue;
            }
            let key = definition["identity"]["key"].as_str().ok_or("quest key")?;
            let premium = definition["requirements"]["premium"]
                .as_bool()
                .ok_or("Premium requirement")?;
            assert!(premium);
            let (boxes, level) = journey::plan(definition, key, &catalogue, &cases)?;
            assert_eq!(level, 0);
            let [chest] = boxes.as_slice() else {
                return Err("expected one Hero Cave box".into());
            };
            // Crystal 201189f8 data-global/startup/tables/chest.lua:766-773.
            assert_eq!(chest.root, "oteryn:item.tibia.i11603");
            assert_eq!(chest.quantity, 1);
            assert!(chest.contents.is_empty());
            let plans = [(key.to_owned(), boxes, premium, level)];
            assert_eq!(journey::run_chests(&catalogue, &plans, 1, true)?, (1, 1));
            return Ok(());
        }
    }
    Err("missing Adorned UH Rune Quest".into())
}
