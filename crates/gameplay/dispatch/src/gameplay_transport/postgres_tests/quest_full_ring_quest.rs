//! Fandom Ring Quest/Spoiler starts in Edron. Premium gates passage to the island.
//! Crystal 201189f8 data-global/startup/tables/chest.lua:858-871 gives two independent claims.
use super::{
    Dependencies, TestResult,
    fixture::{self, Harness, debug},
    npcfix_m38_travel_guards_fixtures::NoPremium,
    prepare_current_session, quest_catalogue_chests_fixtures, quest_container_chests_fixtures,
    quest_data_journey_fixtures,
};
use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
use crate::durability::npc_travel::TravelRefusal;
use crate::gameplay_transport::NpcTalkBook;
use serde_json::Value;
use std::time::Instant;

#[test]
fn ring_quest_full_journey() -> TestResult {
    if fixture::configured_admin()?.is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "ring_quest",
        256 << 20,
        journey,
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED ring_quest_full_journey duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn journey() -> TestResult {
    let definitions: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/definitions/quests-00000-00099.json"
    )))?;
    let quest = definitions["records"]
        .as_array()
        .ok_or("quest records")?
        .iter()
        .map(|row| &row["definition"])
        .find(|row| row["display_name"] == "Ring Quest")
        .ok_or("Ring Quest definition")?;
    let key = quest["identity"]["key"].as_str().ok_or("quest key")?;
    assert_eq!(quest["kind"], "reward_only");
    assert_eq!(quest["requirements"]["premium"], true);
    assert_eq!(quest["requirements"]["min_level"], 0);
    let claims = quest["claims"].as_array().ok_or("ring claims")?;
    assert_eq!(claims.len(), 2);
    let cases = quest_catalogue_chests_fixtures::cases()?;
    let mut chests = Vec::new();
    for (uid, item) in [(6037, 3053), (6038, 3091)] {
        let chest = cases
            .iter()
            .find(|case| case.unique == uid && case.servable)
            .ok_or("missing ring chest")?;
        assert!(claims.iter().any(|row| row["key"] == chest.claim));
        assert_eq!(chest.root, format!("oteryn:item.tibia.i{item}"));
        assert_eq!(chest.quantity, 1);
        assert!(chest.contents.is_empty());
        chests.push(chest);
    }
    assert_ne!(chests[0].claim, chests[1].claim);

    fixture::run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "ring_passage", true, false).await?;
        let result = free_passage_refused(&h).await;
        h.cleanup().await?;
        result
    })?;

    // Prepare Premium and the distant cave position outside USE range. Walk both
    // legs on the pinned map, check each mint and replay, then reload at the last chest.
    let catalogue = quest_container_chests_fixtures::embedded_catalogue()?;
    assert_eq!(
        quest_data_journey_fixtures::run_chests(
            &catalogue,
            &[(key.to_owned(), chests, true, 0)],
            1,
            true,
        )?,
        (1, 1)
    );
    Ok(())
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
        .map_err(|()| "passage fence")?
        .ok_or("passage session")?;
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
