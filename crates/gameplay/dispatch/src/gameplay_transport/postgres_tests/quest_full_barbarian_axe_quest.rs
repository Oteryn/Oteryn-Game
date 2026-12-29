use super::{
    Dependencies, TestResult,
    fixture::{self, Harness, debug},
    npcfix_m38_travel_guards_fixtures::NoPremium,
    prepare_current_session, quest_catalogue_chests_fixtures as chests,
    quest_container_chests_fixtures::embedded_catalogue,
    quest_data_journey_fixtures::run_chests,
};
use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
use crate::durability::npc_travel::TravelRefusal;
use crate::gameplay_transport::NpcTalkBook;
use oteryn_gameplay_quests::quest::authored_bindings::compiled_quest_documents;
use serde_json::Value;
use std::time::Instant;

#[test]
fn barbarian_axe_full_journey() -> TestResult {
    if fixture::configured_admin()?.is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "barbarian_axe_full_journey",
        256 << 20,
        journey,
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED barbarian_axe_full_journey duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn journey() -> TestResult {
    fixture::run(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "barbarian_axe_access", true, false).await?;
        let result = refuse_free_passage(&h).await;
        h.cleanup().await?;
        result
    })?;

    // Fandom page 3784 and Crystal 201189f8, data-global/startup/tables/chest.lua:774-788.
    // Prepare Premium and a local start in the final cave for each independent character.
    // The two boxes share one entitlement. Each walk ends in USE, replay and reload.
    for (_, shard) in compiled_quest_documents() {
        let shard: Value = serde_json::from_str(shard)?;
        for record in shard["records"].as_array().ok_or("quest records")? {
            let definition = &record["definition"];
            if definition["display_name"] != "Barbarian Axe Quest" {
                continue;
            }
            let key = chests::string(&definition["identity"]["key"])?;
            let requirements = &definition["requirements"];
            assert_eq!(requirements["premium"], true);
            assert_eq!(requirements["min_level"], 0);
            let [claim] = definition["claims"].as_array().ok_or("claims")?.as_slice() else {
                return Err("expected one shared claim".into());
            };
            let cases = chests::cases()?;
            let mut choices: Vec<_> = cases
                .iter()
                .filter(|c| claim["key"] == c.claim.as_str())
                .collect();
            choices.sort_by_key(|c| c.position);
            let [axe, scimitar] = choices.as_slice() else {
                return Err("expected the axe and scimitar boxes".into());
            };
            assert_eq!(
                (axe.root.as_str(), axe.quantity),
                ("oteryn:item.tibia.i3317", 1)
            );
            assert_eq!(
                (scimitar.root.as_str(), scimitar.quantity),
                ("oteryn:item.tibia.i3307", 1)
            );
            let plans = choices
                .into_iter()
                .map(|c| (key.clone(), vec![c], true, 0))
                .collect::<Vec<_>>();
            assert_eq!(
                run_chests(&embedded_catalogue()?, &plans, plans.len(), true)?,
                (plans.len(), plans.len())
            );
            return Ok(());
        }
    }
    Err("missing Barbarian Axe Quest".into())
}

// Premium gates passage to Edron. The boxes themselves only check the shared claim.
async fn refuse_free_passage(h: &Harness) -> TestResult {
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
        .and_then(|entry| entry.travel_routes.iter().find(|r| r.route.key == "edron"))
        .ok_or("missing passage to Edron")?;
    assert_eq!(
        h.root
            .quote_npc_travel(&authority, &h.node, fence, route.clone(), &NoPremium)
            .await
            .map_err(debug)?,
        Err(TravelRefusal::PremiumRequired)
    );
    Ok(())
}
