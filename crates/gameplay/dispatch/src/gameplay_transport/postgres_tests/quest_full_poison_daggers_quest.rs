use super::{
    TestResult,
    explorer_brooch_journey_fixtures::{
        chest, claims, open_edron_orc_cave, rewards, use_expect, walk_to,
    },
    quest_catalogue_chests_fixtures::cases,
    source_map_walk_fixtures::{Place, Walk, tile, walk_premium},
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::FreshAdmissionAuthority as _;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1,
};
use serde_json::Value;
use std::time::Instant;

#[test]
fn poison_daggers_quest_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    // Edron Orc Cave, region x129-y124. Start on the surface east of the ramp.
    let place = Place {
        from: tile(33155, 31880, -11),
        to: tile(33175, 31932, -7),
        start: tile(33175, 31900, -7),
    };
    walk_premium("poison_daggers_quest", place, |walk| {
        Box::pin(journey(walk))
    })?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED poison_daggers_quest_full_journey duration={:?}",
        started.elapsed()
    );
    Ok(())
}

async fn journey(walk: &mut Walk<'_, '_, '_, '_>) -> TestResult {
    let definitions: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/definitions/quests-00000-00099.json"
    )))?;
    let quest = definitions["records"]
        .as_array()
        .ok_or("quest records")?
        .iter()
        .map(|row| &row["definition"])
        .find(|row| row["identity"]["key"] == "oteryn:quest.poison_daggers_quest")
        .ok_or("Poison Daggers Quest")?;
    assert_eq!(quest["kind"], "reward_only");
    assert_eq!(quest["requirements"]["premium"], true);
    assert_eq!(quest["requirements"]["min_level"], 0);
    let [binding] = quest["claims"].as_array().ok_or("claims")?.as_slice() else {
        return Err("expected one personal chest".into());
    };
    let key = binding["key"].as_str().ok_or("claim key")?;
    let case = cases()?
        .into_iter()
        .find(|case| case.claim == key && case.servable)
        .ok_or("served Poison Daggers chest")?;
    let target = chest(walk.owner, key)?;
    let (x, y, floor) = case.position;

    // The retained map has an open ramp and three open holes. Neither tool
    // is consumed on the descent. Prepare the guide's shovel and rope.
    for tool in ["oteryn:item.tibia.i3457", "oteryn:item.tibia.i3003"] {
        walk.give(tool, tile(33175, 31900, -7)).await?;
    }
    // The cave route has diagonal steps.
    walk.admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        walk.owner.offered_capabilities(),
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
    // Each waypoint is the landing below a source floor change. The helper
    // sends every intervening STEP and checks the actor after each move.
    for landing in [
        tile(33174, 31900, -8),
        tile(33164, 31932, -9),
        tile(33172, 31919, -10),
        tile(33171, 31883, -11),
    ] {
        walk_to(walk.owner, walk.admitted, landing).await?;
        if landing.floor == -8 {
            open_edron_orc_cave(walk.owner, walk.admitted).await?;
        }
        claims(walk.h, walk.admitted, &[], 0).await?;
    }
    walk_to(walk.owner, walk.admitted, tile(x + 2, y, floor)).await?;
    super::annihilator_route_fixtures::refuse_distant_use(walk.owner, walk.admitted, &target)
        .await?;
    claims(walk.h, walk.admitted, &[], 0).await?;
    assert!(rewards(walk.h, walk.admitted).await?.is_empty());

    walk_to(walk.owner, walk.admitted, tile(x + 1, y, floor)).await?;
    // Refuse the same adjacent USE when Premium cannot be verified.
    let fence = walk
        .owner
        .current_quest_fence(walk.admitted.game_session_id)
        .await
        .map_err(|_| "quest fence")?
        .ok_or("current session")?;
    let premium = walk
        .owner
        .premium_coordinator
        .take()
        .ok_or("Premium coordinator")?;
    let denied = walk
        .owner
        .use_world_object(
            walk.admitted.runtime_actor.ok_or("actor")?,
            crate::gameplay_transport::connection::UseCommand {
                game_session_id: walk.admitted.game_session_id,
                command_id: walk.admitted.continuity.next_command_id,
                item_fence: Some(fence.item_fence()),
            },
            target.clone(),
        )
        .await;
    walk.owner.premium_coordinator = Some(premium);
    assert_eq!(denied.disposition, UseDisposition::Rejected);
    claims(walk.h, walk.admitted, &[], 0).await?;
    assert!(rewards(walk.h, walk.admitted).await?.is_empty());

    let mut original = None;
    for expected in [UseDisposition::Committed, UseDisposition::NothingToUse] {
        use_expect(walk.owner, walk.admitted, &target, expected).await?;
        claims(walk.h, walk.admitted, &[key], 0).await?;
        let roots = rewards(walk.h, walk.admitted).await?;
        let [(claim, root, quantity, None, instance)] = roots.as_slice() else {
            return Err(format!("expected one reward backpack, got {roots:?}").into());
        };
        assert_eq!(claim, key);
        assert_eq!(root, &case.root);
        assert_eq!(*quantity, i64::from(case.quantity));
        assert_eq!(original.get_or_insert_with(|| instance.clone()), instance);
        // Fandom specifies two separate non-stackable daggers in the backpack.
        let children: Vec<(String, i64)> = sqlx::query_as(
            "SELECT i.definition_production_key, i.quantity::bigint
             FROM game_item_nested_entries e JOIN game_item_instances i USING(item_instance_id)
             WHERE e.parent_item_instance_id=encode($1,'hex')::uuid ORDER BY e.placement_ordinal",
        )
        .bind(instance)
        .fetch_all(&walk.h.pool)
        .await?;
        let contents: Vec<_> = case
            .contents
            .iter()
            .map(|(item, count, _)| (item.clone(), *count))
            .collect();
        assert_eq!(children, contents);
        let [arrows, first, second] = children.as_slice() else {
            return Err("expected arrows and two dagger instances".into());
        };
        assert_eq!(first, second);
        assert_eq!(first.1, 1);
        for intent in quest["oteryn_recipe"]["payload"]["recipe"]["reward_intents"]
            .as_array()
            .ok_or("reward intents")?
        {
            let item = intent["item"]["key"].as_str().ok_or("reward item")?;
            let count = children
                .iter()
                .filter(|(key, _)| key == item)
                .map(|(_, quantity)| quantity)
                .sum::<i64>();
            assert_eq!(count, intent["count"].as_i64().ok_or("reward count")?);
        }
        assert_ne!(arrows.0, first.0);
    }
    Ok(())
}
