//! Fandom Maze of Lost Souls entrance and Griffin Shield Quest/Spoiler.
//! A free character brings a shovel and rope. Skip long walks between caves and
//! through the maze, never the level gate. Demona itself is beyond the loot.
use super::{
    Dependencies, TestResult,
    classic_quest_native_fixtures::{expect_step, p, reward, use_object, walk_to},
    fixture::{Harness, debug},
    kill_reward_e2e_fixtures::scenario_thread,
    l6_native_signs_fixtures::relocate,
    l6_paradox_native_fixtures::at,
    quest_catalogue_chests_fixtures::cases_including,
    quest_world_callbacks_fixtures::{callback, input_item},
    questpc6_fibula_route_fixtures::level,
    reward_journey_fixtures::admit,
    stealth_ring_quest_journey_fixtures::tile,
    tibia_tales_fixtures::use_tool_at,
};
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities, connection::FreshAdmissionAuthority,
    last_position::AdmissionPosition,
};
use crate::map::view::compose_tile;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state,
    world_callbacks::{Offering, Position},
};
use oteryn_protocol_oteryn::{
    world_object::UseDisposition,
    world_spatial::{
        CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1,
        StepDirection::{East, North, South},
        StepDisposition,
    },
};
use std::{sync::Arc, time::Instant};

#[test]
fn northport_to_three_claims_at_level_thirty() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let result = scenario_thread::run_async_with_stack(256 << 20, async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "griffin_shield_maze", false, false).await?;
        scenario_thread::with_fixture(h, play).await
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED griffin_shield_maze duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(h: &Harness) -> TestResult {
    let lever = callback("l6/griffin-shield-maze-switch")?;
    let switch = lever.selector.position.ok_or("maze switch")?;
    let ordinal = u8::try_from(lever.selector.ordinal.ok_or("switch ordinal")?)?;
    let quest = &lever.quest;
    let definitions: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/definitions/quests-00000-00099.json"
    )))?;
    let definition = definitions["records"]
        .as_array()
        .ok_or("quests")?
        .iter()
        .map(|r| &r["definition"])
        .find(|d| d["identity"]["key"] == quest.as_str())
        .ok_or("Griffin Shield")?;
    let minimum: u32 = serde_json::from_value(definition["requirements"]["min_level"].clone())?;
    assert_eq!(minimum, 30);
    assert_eq!(definition["requirements"]["premium"], false);
    let claims = definition["claims"].as_array().ok_or("claims")?;
    let selected = |key: &str| claims.iter().any(|c| c["key"] == key);
    let mut chests = cases_including(selected)?;
    chests.retain(|c| selected(&c.claim));
    chests.sort_by_key(|c| c.unique);
    assert_eq!(chests.len(), 3);
    // Fandom Mapper 126.234,123.209. The shortcut portal downstairs is optional.
    let pile = p(32490, 31697, 7);
    let start = tile(pile.x - 1, pile.y, pile.floor);
    let request = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let generation = controller.active().ok_or("production generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;

    let world = super::source_world_crop::node_regions(
        tile(32478, 31628, -15),
        tile(switch.x + 2, switch.y + 3, start.floor),
        start,
        native,
    )?;
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        activation.activation_sequence(),
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        activation.frame_binding().digest(),
        world.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
        ),
    );
    let deps = Dependencies::with_content(
        pin,
        activation.qualified_room().clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    let source = load_embedded_quest_state("content-1").map_err(debug)?;
    owner.quest_catalogue = Some(Arc::new(source.catalogue().clone()));
    let mut admitted = deps.admitted;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[
            4,
            6,
            11,
            CAPABILITY_PACED_MOVEMENT_V1,
            15,
            16,
            18,
            CAPABILITY_DIAGONAL_MOVEMENT_V1,
        ],
    )
    .ok_or("journey capabilities")?;
    assert!(matches!(
        admit(&owner, &mut admitted, &request).await?,
        AdmissionPosition::FirstLogin
    ));
    let session = admitted.game_session_id;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let fence = admitted.item_fence.ok_or("items")?;
    for (index, id) in [3457, 3003].into_iter().enumerate() {
        input_item(
            &owner,
            fence,
            &Offering {
                position: pile,
                item: format!("oteryn:item.tibia.i{id}"),
                count: 1,
            },
            90000 + u64::try_from(index)?,
            true,
        )
        .await?;
    }
    level(&owner, &mut admitted, minimum - 1).await?;
    assert_eq!(
        use_tool_at(&mut owner, &mut admitted, pile, 0, 3457).await?,
        UseDisposition::Committed
    );
    expect_step(&mut owner, &mut admitted, East, StepDisposition::Moved).await?;
    assert_eq!(
        at(&owner, &admitted).await?,
        Position {
            floor: pile.floor - 1,
            ..pile
        }
    );
    // Second cave hole, then the hidden hole by the middle tree.
    walk_to(&mut owner, &mut admitted, p(32480, 31721, 9), 0).await?;
    let spot = Position {
        x: switch.x - 2,
        y: switch.y - 1,
        ..switch
    };
    relocate(
        &owner,
        actor,
        session,
        Position {
            floor: spot.floor + 1,
            y: spot.y + 1,
            ..spot
        },
    )
    .await?;
    expect_step(&mut owner, &mut admitted, North, StepDisposition::Moved).await?;
    assert_eq!(at(&owner, &admitted).await?, spot);
    walk_to(&mut owner, &mut admitted, switch, 1).await?;
    // Already right on the source map. Turn left and right again.
    for expected in lever.lever.ok_or("switch states")? {
        assert_eq!(
            use_object(&mut owner, &mut admitted, switch, ordinal).await?,
            UseDisposition::Committed
        );
        let map = owner.bundle_map().ok_or("map")?;
        let cell = compose_tile(
            &map.overlay,
            &map.facts,
            tile(switch.x, switch.y, switch.floor),
        )
        .map_err(debug)?
        .ok_or("switch tile")?;
        assert!(
            cell.entries
                .iter()
                .any(|e| e.facts.appearance_id == expected)
        );
    }
    walk_to(&mut owner, &mut admitted, spot, 1).await?;
    assert_eq!(
        use_tool_at(&mut owner, &mut admitted, spot, 1, 3003).await?,
        UseDisposition::Committed
    );
    assert_eq!(at(&owner, &admitted).await?.floor, spot.floor + 1);
    // The base map already has an open hole at Fandom 126.227,123.145.
    relocate(&owner, actor, session, p(32483, 31632, 9)).await?;
    expect_step(&mut owner, &mut admitted, South, StepDisposition::Moved).await?;
    assert_eq!(at(&owner, &admitted).await?, p(32483, 31633, 10));
    // Crystal door_level.lua:47-48, south exit of the maze lobby.
    let gate = p(32483, 31635, 10);
    walk_to(&mut owner, &mut admitted, gate, 1).await?;
    assert_eq!(
        use_object(&mut owner, &mut admitted, gate, 1).await?,
        UseDisposition::Locked
    );
    level(&owner, &mut admitted, minimum).await?;
    assert_eq!(
        use_object(&mut owner, &mut admitted, gate, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(at(&owner, &admitted).await?, gate);

    let (x, y, floor) = chests[0].position;
    relocate(
        &owner,
        actor,
        session,
        Position {
            x: x - 4,
            y: y + 1,
            floor,
        },
    )
    .await?;
    let state = async || {
        h.root
            .read_character_quest_state(&authority, fence.character_id)
            .await
            .map_err(debug)
    };
    assert!(!state().await?.states().contains_key(quest));
    // Crystal 201189f8 chest.lua:1873-1893, body and two bone piles.
    for (index, (c, id)) in chests.iter().zip([3433, 3313, 3323]).enumerate() {
        assert!(c.servable);
        let (x, y, floor) = c.position;
        let target = Position { x, y, floor };
        walk_to(&mut owner, &mut admitted, target, 1).await?;
        // A second USE on the same object must return NothingToUse.
        reward(&mut owner, &mut admitted, target, 1).await?;
        let after = state().await?;
        assert_eq!(
            after.states().get(quest).is_some_and(|s| s.completed),
            index + 1 == chests.len()
        );
        for (i, row) in chests.iter().enumerate() {
            let marker = row
                .claim
                .strip_prefix("oteryn:reward-claim.kv.")
                .ok_or("claim key")?;
            let track = format!("oteryn:quest-progress/kv/{marker}/claimed");
            assert_eq!(
                after.tracks().get(&track).copied(),
                (i <= index).then_some(1)
            );
        }
        let minted: Vec<(String, i64)> = sqlx::query_as(
            "SELECT i.definition_production_key,r.quantity FROM game_reward_claims c
             JOIN game_reward_claim_mint_receipts r ON r.transaction_id=c.claimed_transaction_id
             JOIN game_item_instances i USING(item_instance_id)
             WHERE c.character_id=encode($1,'hex')::uuid AND c.claim_production_key=$2 LIMIT 2",
        )
        .bind(fence.character_id.as_bytes().as_slice())
        .bind(&c.claim)
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(minted, vec![(format!("oteryn:item.tibia.i{id}"), 1)]);
    }
    Ok(())
}
