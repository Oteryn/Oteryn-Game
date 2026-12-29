//! Fandom Dark Armor Quest/Spoiler permits running past the Giant Spider.
//! Prepare Premium and the final pit position after checking Edron access.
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
fn dark_armor_edron_access_to_once_only_claim() -> TestResult {
    if fixture::configured_admin()?.is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "dark_armor_quest",
        256 << 20,
        journey,
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED dark_armor_edron_access duration={:?} success={}",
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
    let definition = definitions["records"]
        .as_array()
        .ok_or("quest records")?
        .iter()
        .map(|row| &row["definition"])
        .find(|row| row["display_name"] == "Dark Armor Quest")
        .ok_or("Dark Armor Quest")?;
    let key = definition["identity"]["key"].as_str().ok_or("quest key")?;
    let premium = definition["requirements"]["premium"]
        .as_bool()
        .ok_or("premium")?;
    assert!(premium);
    let catalogue = quest_container_chests_fixtures::embedded_catalogue()?;
    let cases = quest_catalogue_chests_fixtures::cases()?;
    let (chests, level) = quest_data_journey_fixtures::plan(definition, key, &catalogue, &cases)?;
    assert_eq!(level, 0);
    let [body] = chests.as_slice() else {
        return Err("expected one dead body".into());
    };
    // Crystal 201189f8 data-global/startup/tables/chest.lua:789-796.
    assert_eq!((body.unique, body.appearance), (6028, 4311));
    assert_eq!(
        (body.root.as_str(), body.quantity),
        ("oteryn:item.tibia.i3383", 1)
    );
    assert!(body.contents.is_empty());

    // Premium gates the passage to Edron. The corpse has no separate key or kill gate.
    fixture::run(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "dark_armor_access", true, false).await?;
        let result = refuse_free_passage(&h).await;
        h.cleanup().await?;
        result
    })?;
    let counts = quest_data_journey_fixtures::run_chests(
        &catalogue,
        &[(key.into(), chests, premium, level)],
        1,
        true,
    )?;
    assert_eq!(counts, (1, 1));
    Ok(())
}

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
    let passage = book
        .get("oteryn:npc.captain_bluebear")
        .and_then(|npc| npc.travel_routes.iter().find(|r| r.route.key == "edron"))
        .ok_or("Captain Bluebear's Edron passage")?;
    assert_eq!(
        h.root
            .quote_npc_travel(&authority, &h.node, fence, passage.clone(), &NoPremium)
            .await
            .map_err(debug)?,
        Err(TravelRefusal::PremiumRequired)
    );
    Ok(())
}
