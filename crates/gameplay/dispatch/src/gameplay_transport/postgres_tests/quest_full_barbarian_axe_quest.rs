use super::{
    TestResult,
    explorer_brooch_journey_fixtures::{
        assert_progress, claims, open_edron_orc_cave, rewards, use_expect, walk_to,
    },
    fixture::debug,
    npcfix_m38_travel_guards_fixtures::NoPremium,
    quest_catalogue_chests_fixtures::{CatalogueChest, cases},
    source_map_walk_fixtures::{Place, Walk, tile, walk_premium},
};
use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
use crate::durability::npc_travel::TravelRefusal;
use crate::gameplay_transport::NpcTalkBook;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::map::view::MapFacts;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1,
};
use serde_json::Value;
use std::time::Instant;

// Fandom Barbarian Axe Quest/Spoiler. Start on the Edron peninsula by the open ramp.
const CAVE: Place = Place {
    start: tile(33175, 31900, -7),
    from: tile(33150, 31894, -11),
    to: tile(33186, 31946, -7),
};

#[test]
fn barbarian_axe_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    walk_premium("barbarian_axe", CAVE, |w| Box::pin(play(w, false)))?;
    walk_premium("scimitar", CAVE, |w| Box::pin(play(w, true)))?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED barbarian_axe_full_journey duration={:?}",
        started.elapsed()
    );
    Ok(())
}

async fn play(w: &mut Walk<'_, '_, '_, '_>, choose_scimitar: bool) -> TestResult {
    refuse_free_passage(w).await?;
    let definitions: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/definitions/quests-00000-00099.json"
    )))?;
    let quest = definitions["records"]
        .as_array()
        .ok_or("quest records")?
        .iter()
        .map(|row| &row["definition"])
        .find(|q| q["display_name"] == "Barbarian Axe Quest")
        .ok_or("Barbarian Axe Quest")?;
    let key = quest["identity"]["key"].as_str().ok_or("quest key")?;
    assert_eq!(quest["kind"], "reward_only");
    assert_eq!(
        quest["requirements"],
        serde_json::json!({"min_level":0,"premium":true})
    );
    assert!(
        w.owner
            .session_premium_gate(w.admitted.game_session_id)
            .await
            .premium_current()
    );
    let [binding] = quest["claims"].as_array().ok_or("claims")?.as_slice() else {
        return Err("expected one shared claim".into());
    };
    let claim = binding["key"].as_str().ok_or("claim key")?;
    let mut choices: Vec<_> = cases()?.into_iter().filter(|c| c.claim == claim).collect();
    choices.sort_by_key(|c| c.position);
    let [axe, scimitar] = choices.as_slice() else {
        return Err("expected the axe and scimitar boxes".into());
    };
    // Crystal 201189f8 data-global/startup/tables/chest.lua:774-788, west to east.
    assert_eq!(
        (axe.root.as_str(), axe.quantity),
        ("oteryn:item.tibia.i3317", 1)
    );
    assert_eq!(
        (scimitar.root.as_str(), scimitar.quantity),
        ("oteryn:item.tibia.i3307", 1)
    );
    let (chosen, other) = if choose_scimitar {
        (scimitar, axe)
    } else {
        (axe, scimitar)
    };
    let target = chest(w, chosen)?;
    let alternative = chest(w, other)?;
    let track = "oteryn:quest-progress/kv/barbarianaxe1/claimed";

    // Prepare the guide's shovel and rope. The source holes are open on descent.
    for tool in ["oteryn:item.tibia.i3457", "oteryn:item.tibia.i3003"] {
        w.give(tool, CAVE.start).await?;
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
    use_expect(w.owner, w.admitted, &target, UseDisposition::TooFar).await?;
    claims(w.h, w.admitted, &[], 0).await?;
    assert_progress(w.owner, w.h, w.admitted, key, false, &[(track, None)]).await?;
    // Region x129-y124, open pit 605 then three holes 385. Take the southern branch.
    for landing in [
        tile(33174, 31900, -8),
        tile(33164, 31932, -9),
        tile(33153, 31930, -10),
        tile(33165, 31930, -11),
    ] {
        walk_to(w.owner, w.admitted, landing).await?;
        if landing.floor == -8 {
            open_edron_orc_cave(w.owner, w.admitted).await?;
        }
        claims(w.h, w.admitted, &[], 0).await?;
    }
    let (x, y, floor) = axe.position;
    walk_to(w.owner, w.admitted, tile(x, y - 1, floor)).await?;
    assert!(rewards(w.h, w.admitted).await?.is_empty());
    assert_progress(w.owner, w.h, w.admitted, key, false, &[(track, None)]).await?;
    use_expect(w.owner, w.admitted, &target, UseDisposition::Committed).await?;
    let awarded = rewards(w.h, w.admitted).await?;
    let [(paid, root, count, None, _)] = awarded.as_slice() else {
        return Err(format!("expected one weapon, got {awarded:?}").into());
    };
    assert_eq!(paid, claim);
    assert_eq!((root, *count), (&chosen.root, i64::from(chosen.quantity)));
    claims(w.h, w.admitted, &[claim], 1).await?;
    assert_progress(w.owner, w.h, w.admitted, key, true, &[(track, Some(1))]).await?;
    for replay in [&target, &alternative] {
        use_expect(w.owner, w.admitted, replay, UseDisposition::NothingToUse).await?;
        claims(w.h, w.admitted, &[claim], 1).await?;
        assert_eq!(rewards(w.h, w.admitted).await?, awarded);
        assert_progress(w.owner, w.h, w.admitted, key, true, &[(track, Some(1))]).await?;
    }
    Ok(())
}

fn chest(w: &Walk<'_, '_, '_, '_>, case: &CatalogueChest) -> TestResult<WorldObjectTarget> {
    let map = w.owner.bundle_map().ok_or("cave map")?;
    let report = crate::content::world_reward_claims::bind_embedded_reward_claims(
        map.overlay.base().as_ref(),
        &|_| true,
    )?;
    let row = report
        .served
        .iter()
        .find(|row| row.key.as_str() == case.claim)
        .ok_or("shared claim")?;
    let placement = row
        .placements
        .iter()
        .find(|p| (p.cell.x, p.cell.y, p.cell.floor) == case.position)
        .ok_or("box position")?;
    let key = placement.bundle_placement_key;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Ok(WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    })
}

// Exercise the Edron entry requirement separately from the prepared Premium walk.
async fn refuse_free_passage(w: &Walk<'_, '_, '_, '_>) -> TestResult {
    let h = w.h;
    let fence = w
        .owner
        .current_quest_fence(w.admitted.game_session_id)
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
            .quote_npc_travel(w.owner.character, &h.node, fence, route.clone(), &NoPremium)
            .await
            .map_err(debug)?,
        Err(TravelRefusal::PremiumRequired)
    );
    Ok(())
}
