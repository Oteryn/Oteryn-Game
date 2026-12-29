//! Fandom Dark Armor Quest/Spoiler permits running past the Giant Spider.
//! Prepare Premium, a backpack, shovel and rope at the open Edron Orc Cave entrance.
use super::{
    Dependencies, TestResult, classic_quest_native_fixtures,
    explorer_brooch_journey_fixtures::{
        chest, claims, open_edron_orc_cave, rewards, use_expect, walk_to,
    },
    fixture::{self, Harness, debug},
    npcfix_m38_travel_guards_fixtures::NoPremium,
    prepare_current_session, quest_catalogue_chests_fixtures,
    source_map_walk_fixtures::{Place, Walk, tile, walk_premium},
};
use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
use crate::durability::npc_travel::TravelRefusal;
use crate::gameplay_transport::NpcTalkBook;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1,
};
use serde_json::Value;
use std::time::Instant;

#[test]
fn dark_armor_edron_access_to_once_only_claim() -> TestResult {
    if fixture::configured_admin()?.is_none() {
        return Ok(());
    }
    let start = Instant::now();
    super::kill_reward_e2e_fixtures::scenario_thread::run("dark_armor_access", || {
        // Premium gates the passage to Edron. The corpse has no separate key or kill gate.
        fixture::run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "dark_armor_access", true, false)
                .await?;
            let result = refuse_free_passage(&h).await;
            h.cleanup().await?;
            result
        })
    })?;
    // Fandom entrance 129.149,124.156 in the retained x129-y124 region.
    let place = Place {
        start: START,
        from: tile(33120, 31855, -12),
        to: tile(33190, 31933, -7),
    };
    walk_premium("dark_armor_quest", place, |w| Box::pin(journey(w)))?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED dark_armor_edron_access duration={:?}",
        start.elapsed()
    );
    Ok(())
}

const START: crate::map::overlay::TilePos = tile(33172, 31900, -7);

async fn journey(w: &mut Walk<'_, '_, '_, '_>) -> TestResult {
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
    assert_eq!(definition["kind"], "reward_only");
    assert_eq!(
        definition["requirements"],
        serde_json::json!({"min_level":0,"premium":true})
    );
    let [binding] = definition["claims"].as_array().ok_or("claims")?.as_slice() else {
        return Err("expected one Dark Armor claim".into());
    };
    let key = binding["key"].as_str().ok_or("claim key")?;
    let cases = quest_catalogue_chests_fixtures::cases()?;
    let mut bodies = cases.iter().filter(|case| case.claim == key);
    let body = bodies.next().ok_or("dead body")?;
    assert!(body.servable && bodies.next().is_none());
    // Crystal 201189f8 data-global/startup/tables/chest.lua:789-796.
    assert_eq!((body.unique, body.appearance), (6028, 4311));
    assert_eq!(
        (body.root.as_str(), body.quantity),
        ("oteryn:item.tibia.i3383", 1)
    );
    assert!(body.contents.is_empty());

    assert!(
        w.owner
            .session_premium_gate(w.admitted.game_session_id)
            .await
            .premium_current()
    );
    for tool in ["oteryn:item.tibia.i3457", "oteryn:item.tibia.i3003"] {
        w.give(tool, START).await?;
    }
    w.admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        w.owner.offered_capabilities(),
        &[
            4,
            6,
            11,
            CAPABILITY_PACED_MOVEMENT_V1,
            15,
            18,
            CAPABILITY_DIAGONAL_MOVEMENT_V1,
        ],
    )
    .ok_or("cave movement capabilities")?;
    let target = chest(w.owner, &body.claim)?;
    super::annihilator_route_fixtures::refuse_distant_use(w.owner, w.admitted, &target).await?;
    claims(w.h, w.admitted, &[], 0).await?;

    // Landings shared with Shaman Treasure and Poison Daggers. The lever
    // opens the west passage. The remaining floor changes are open holes.
    for landing in [
        tile(33173, 31900, -8),
        tile(33164, 31932, -9),
        tile(33172, 31919, -10),
        tile(33171, 31883, -11),
    ] {
        walk_to(w.owner, w.admitted, landing).await?;
        if landing.floor == -8 {
            open_edron_orc_cave(w.owner, w.admitted).await?;
        }
        claims(w.h, w.admitted, &[], 0).await?;
    }
    // Descend into the Giant Spider pit and stop within USE range of the body.
    let (x, y, floor) = body.position;
    classic_quest_native_fixtures::walk_to(w.owner, w.admitted, Position { x, y, floor }, 1)
        .await?;
    assert!(rewards(w.h, w.admitted).await?.is_empty());
    use_expect(w.owner, w.admitted, &target, UseDisposition::Committed).await?;
    claims(w.h, w.admitted, &[&body.claim], 0).await?;
    let awarded = rewards(w.h, w.admitted).await?;
    let [(claim, item, quantity, None, _)] = awarded.as_slice() else {
        return Err(format!("expected exactly one Dark Armor, got {awarded:?}").into());
    };
    assert_eq!(
        (claim, item, *quantity),
        (&body.claim, &body.root, i64::from(body.quantity))
    );
    use_expect(w.owner, w.admitted, &target, UseDisposition::NothingToUse).await?;
    claims(w.h, w.admitted, &[&body.claim], 0).await?;
    assert_eq!(rewards(w.h, w.admitted).await?, awarded);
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
