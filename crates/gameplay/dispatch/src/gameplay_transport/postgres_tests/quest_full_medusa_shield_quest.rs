//! Drefia's paired gates, Premium exploration credit, chosen guardians and personal coffin.
use super::{
    TestResult,
    explorer_brooch_journey_fixtures::{chest, claims, rewards, use_expect, walk_to},
    fixture::debug,
    quest_catalogue_chests_fixtures::cases,
    quest_world_callbacks_fixtures::callback,
    questpc6_fibula_route_fixtures::level,
    questpc7_ferumbras_fixtures::admit_room_boss,
    questpc7_native_deaths_fixtures::{lethal_creature, prepare_native_hunter},
    source_map_walk_fixtures::{Place, Walk, tile, walk_premium},
};
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities, connection::FreshAdmissionAuthority as _,
};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::{
    world_object::UseDisposition,
    world_spatial::{CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1},
};
use serde_json::Value;
use std::time::Instant;

#[test]
fn medusa_shield_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    // The two action-1060 doors are in region-z11-x129-y126.b3.
    let place = Place {
        from: tile(32986, 32388, -12),
        to: tile(33060, 32414, -10),
        start: tile(33031, 32398, -11),
    };
    walk_premium("medusa_shield_full", place, |w| Box::pin(play(w)))?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED medusa_shield_full duration={:?}",
        started.elapsed()
    );
    Ok(())
}

async fn play(w: &mut Walk<'_, '_, '_, '_>) -> TestResult {
    let entry = callback("m01b/medusa-shield/s1/the_medusa_quest")?;
    let minimum = entry.minimum_level.ok_or("expertise level")?;
    assert_eq!(minimum, 60);
    assert!(entry.admission.as_ref().is_some_and(|a| a.premium));
    let definitions: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/definitions/quests-00000-00099.json"
    )))?;
    let quest = definitions["records"]
        .as_array()
        .ok_or("quests")?
        .iter()
        .map(|r| &r["definition"])
        .find(|q| q["identity"]["key"] == entry.quest)
        .ok_or("Medusa definition")?;
    let key = quest["claims"][0]["key"].as_str().ok_or("coffin claim")?;
    let case = cases()?
        .into_iter()
        .find(|c| c.claim == key && c.servable)
        .ok_or("served coffin")?;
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
    .ok_or("movement capabilities")?;
    let west = tile(33032, 32398, -11);
    let east = tile(33037, 32398, -11);
    level(w.owner, w.admitted, minimum - 1).await?;
    assert_eq!(w.use_object(west, 2).await?, UseDisposition::Locked);
    claims(w.h, w.admitted, &[], 0).await?;
    level(w.owner, w.admitted, minimum).await?;
    assert_eq!(w.use_object(west, 2).await?, UseDisposition::Committed);
    assert!(w.is_at(west).await?);
    walk_to(w.owner, w.admitted, tile(east.x - 1, east.y, east.floor)).await?;
    assert_eq!(w.use_object(east, 1).await?, UseDisposition::Committed);
    assert!(w.is_at(east).await?);
    let approach = entry
        .selector
        .native
        .as_ref()
        .ok_or("crypt approach")?
        .position;
    walk_to(
        w.owner,
        w.admitted,
        tile(approach.x, approach.y, approach.floor),
    )
    .await?;
    for credit in &entry.storage {
        assert_eq!(w.track(&credit.track).await?, Some(1), "{}", credit.track);
    }
    // The chosen encounter spans three floors. Place each actor at its source
    // spawn point and shorten the walk between fights, never the kill settlement.
    prepare_native_hunter(w.owner, w.admitted).await?;
    for (shard, group, index, creature, command) in [
        (
            "42000-43999",
            "oteryn:spawn.x32987_y32406_z12",
            0,
            "oteryn:creature.vampire",
            631,
        ),
        (
            "34000-35999",
            "oteryn:spawn.x33057_y32413_z10",
            2,
            "oteryn:creature.vampire",
            632,
        ),
        (
            "38000-39999",
            "oteryn:spawn.x33021_y32388_z11",
            2,
            "oteryn:creature.demon_skeleton",
            633,
        ),
    ] {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../../content/world/spawns/spawns-{shard}.json"));
        let data: Value = serde_json::from_slice(&std::fs::read(file)?)?;
        let spawn = data["records"]
            .as_array()
            .ok_or("spawns")?
            .iter()
            .map(|r| &r["declaration"])
            .find(|d| d["identity"]["key"] == group)
            .ok_or(group)?;
        let point = &spawn["points"][index as usize];
        assert_eq!(point["creature"], creature);
        let mut at: Position = serde_json::from_value(point["cell"].clone())?;
        at.floor = -at.floor;
        w.stand(tile(at.x + 1, at.y, at.floor)).await?;
        let actor = admit_room_boss(w.owner, creature, at).await?;
        lethal_creature(w.owner, w.admitted, actor, command, creature).await?;
        w.owner
            .runtime
            .lock()
            .await
            .remove_encounter_actor(actor)
            .map_err(debug)?;
    }
    claims(w.h, w.admitted, &[], 0).await?;
    w.stand(tile(approach.x, approach.y, approach.floor))
        .await?;
    let target = chest(w.owner, key)?;
    let mut original = None;
    for expected in [UseDisposition::Committed, UseDisposition::NothingToUse] {
        use_expect(w.owner, w.admitted, &target, expected).await?;
        claims(w.h, w.admitted, &[key], 0).await?;
        let roots = rewards(w.h, w.admitted).await?;
        let [(claim, bag, 1, None, instance)] = roots.as_slice() else {
            return Err(format!("expected a single reward bag: {roots:?}").into());
        };
        assert_eq!(claim, key);
        assert_eq!(bag, &case.root);
        assert_eq!(original.get_or_insert_with(|| instance.clone()), instance);
        let children:Vec<(String,i64)>=sqlx::query_as("SELECT i.definition_production_key, i.quantity::bigint
             FROM game_item_nested_entries e JOIN game_item_instances i USING(item_instance_id)
             WHERE e.parent_item_instance_id=encode($1,'hex')::uuid ORDER BY i.definition_production_key LIMIT 4")
            .bind(instance).fetch_all(&w.h.pool).await?;
        // Crystal 201189f8 data-global/startup/tables/chest.lua:2017-2024.
        assert_eq!(
            children,
            [3324, 3436, 3567].map(|id| (format!("oteryn:item.tibia.i{id}"), 1))
        );
    }
    Ok(())
}
