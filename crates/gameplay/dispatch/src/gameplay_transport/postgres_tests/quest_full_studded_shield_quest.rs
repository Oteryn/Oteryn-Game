//! Studded Shield Quest/Spoiler, Crystal 201189f8 chest.lua:700-716 and willie.lua:257-286.
//! Prepare distant approaches (below the Premium platform) and Premium only.
//! Each banana must come from the actual palm and survive a backpack reload.
use super::{
    Dependencies, TestResult,
    classic_quest_native_fixtures::{use_object, walk_to},
    classic_quests_fixtures::{install_positions, talk, talk_expecting},
    explorer_society_journey_fixtures::relocate,
    fixture::{Harness, debug, id},
    kill_reward_e2e_fixtures::scenario_thread::{run_async_with_stack, with_fixture},
    quest_catalogue_chests_fixtures::cases_including,
    quest_world_callbacks_fixtures::local,
    source_quest_rewards_fixtures::{free_account, premium_claim_snapshot, reward_premium},
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
};
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, reward_callbacks, world_callbacks::Position,
};
use oteryn_protocol_oteryn::{
    npc_service::NpcIntentDisposition,
    world_object::UseDisposition,
    world_spatial::{CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1},
};
use std::{sync::Arc, time::Instant};

const BANANA: &str = "oteryn:item.tibia.i3587";
const SHIELD: &str = "oteryn:item.tibia.i3426";

#[test]
fn both_palms_to_willie_and_replay() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = run_async_with_stack(256 << 20, async |admin| {
        let h = Harness::create_with_admission_seed(admin, "studded_shield", false, false).await?;
        with_fixture(h, journey).await
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED studded_shield duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn journey(h: &Harness) -> TestResult {
    let trade = reward_callbacks::load()?
        .into_iter()
        .find(|c| c.key.ends_with("/classic-willie-banana"))
        .ok_or("Willie exchange")?;
    let definitions: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/definitions/quests-00000-00099.json"
    )))?;
    let quest = &definitions["records"]
        .as_array()
        .ok_or("quests")?
        .iter()
        .find(|r| r["definition"]["identity"]["key"] == trade.quest)
        .ok_or("shield quest")?["definition"];
    assert_eq!(
        quest["requirements"],
        serde_json::json!({"min_level":0,"premium":false})
    );
    let claims = quest["claims"].as_array().ok_or("claims")?;
    let belongs = |key: &str| claims.iter().any(|c| c["key"] == key);
    let mut palms = cases_including(belongs)?;
    palms.retain(|p| p.servable && belongs(&p.claim));
    palms.sort_by_key(|p| p.unique);
    assert_eq!(
        palms.iter().map(|p| p.unique).collect::<Vec<_>>(),
        [6016, 6017]
    );
    let placement =
        super::npc_placement_fixtures::published(&trade.npc)?.ok_or("Willie placement")?;
    let cell = &placement["cell"];
    let willie = Position {
        x: serde_json::from_value(cell["x"].clone())?,
        y: serde_json::from_value(cell["y"].clone())?,
        floor: -serde_json::from_value::<i8>(cell["floor"].clone())?,
    };
    let (east, north, z) = palms[0].position;
    let (west, south, _) = palms[1].position;
    let start = local(Position {
        x: east - 9,
        y: north - 9,
        floor: z,
    });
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
    let generation = controller.active().ok_or("active production generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let world = super::qc_pinned_world::world_near(
        native,
        &[(east, north), (west, south), (willie.x, willie.y)],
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
        (start.x, start.y, start.floor),
    );
    let deps = Dependencies::with_content_and_capacity(
        pin,
        activation.qualified_room().clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        8,
    )?;
    let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
    let premium = reward_premium(h, &palms[1].claim).await?.ok_or("Premium")?;
    let free = free_account(h);
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(loaded.catalogue().clone()));
    owner.premium_coordinator = Some(&free);
    let mut player = deps.admitted;
    let session = player.game_session_id;
    owner.admit_premium(id(40), session);
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("fresh fence")?;
    deps.bind_lease(fence.item_fence()).await?;
    deps.runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    player.first_entry = FirstEntryOutcome::Positioned;
    player.item_fence = Some(fence.item_fence());
    player.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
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
    .ok_or("USE capabilities")?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            request.operation(),
        )
        .await
        .map_err(debug)?;
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
            &crate::durability::starter_grant::StarterTemplate::main(),
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut player).await;
    owner.admit_quest_session(&player).await;
    deps.initialize(&owner).await;

    let check_pack = async |bananas, shields| -> TestResult {
        let bag = h
            .root
            .read_character_backpack(&authority, fence.item_fence().character_id)
            .await
            .map_err(debug)?
            .ok_or("backpack")?;
        let count = |key: &str| {
            bag.entries
                .iter()
                .filter(|e| e.item.definition.production_key == key)
                .map(|e| i64::from(e.item.quantity))
                .sum::<i64>()
        };
        assert_eq!((count(BANANA), count(SHIELD)), (bananas, shields));
        Ok(())
    };
    check_pack(0, 0).await?;
    for (index, palm) in palms.iter().enumerate() {
        let bananas = i64::try_from(index)? + 1;
        let (x, y, floor) = palm.position;
        let at = Position { x, y, floor };
        if palm.unique == 6017 {
            use super::classic_quest_native_fixtures::expect_step;
            use super::l6_paradox_native_fixtures::at as position;
            use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};
            let foot = Position {
                x: x - 1,
                y: y + 3,
                floor: floor - 1,
            };
            let landing = Position {
                x: x - 1,
                y: y + 2,
                floor,
            };
            relocate(&owner, &player, foot).await?;
            let wood = oteryn_gameplay_quests::quest::world_callbacks::Offering {
                position: foot,
                item: "oteryn:item.tibia.i2469".into(),
                count: 1,
            };
            for seed in 700..703 {
                super::quest_world_callbacks_fixtures::input_item(
                    &owner,
                    fence.item_fence(),
                    &wood,
                    seed,
                    false,
                )
                .await?;
                owner.states.loop_ground.invalidate();
                if seed == 701 {
                    expect_step(
                        &mut owner,
                        &mut player,
                        StepDirection::North,
                        StepDisposition::Blocked,
                    )
                    .await?;
                    assert_eq!(position(&owner, &player).await?, foot);
                }
            }
            for (direction, to) in [
                (StepDirection::North, landing),
                (StepDirection::South, foot),
                (StepDirection::North, landing),
            ] {
                expect_step(&mut owner, &mut player, direction, StepDisposition::Moved).await?;
                assert_eq!(position(&owner, &player).await?, to);
            }
        }
        walk_to(&mut owner, &mut player, at, 1).await?;
        let ordinal = super::qc_pinned_world::ordinal(
            world.base().tile(x, y, floor).ok_or("palm tile")?,
            palm.appearance,
            None,
        )?;
        assert!(!owner.session_premium_gate(session).await.premium_current());
        if palm.unique == 6017 {
            let before = premium_claim_snapshot(h).await?;
            assert_eq!(
                use_object(&mut owner, &mut player, at, ordinal).await?,
                UseDisposition::Rejected
            );
            assert_eq!(premium_claim_snapshot(h).await?, before);
            owner.release_premium(id(40), session);
            owner.premium_coordinator = Some(&premium);
            owner.admit_premium(id(40), session);
            assert!(owner.session_premium_gate(session).await.premium_current());
        }
        assert_eq!(
            use_object(&mut owner, &mut player, at, ordinal).await?,
            UseDisposition::Committed
        );
        check_pack(bananas, 0).await?;
        assert_eq!(
            use_object(&mut owner, &mut player, at, ordinal).await?,
            UseDisposition::NothingToUse
        );
        check_pack(bananas, 0).await?;
    }
    // Only the second palm requires Premium. Hand both bananas in as a free player.
    owner.release_premium(id(40), session);
    owner.premium_coordinator = Some(&free);
    owner.admit_premium(id(40), session);
    assert!(!owner.session_premium_gate(session).await.premium_current());
    let [npc] = install_positions(&owner, &player, [&trade.npc], [willie]).await?;
    relocate(
        &owner,
        &player,
        Position {
            x: willie.x + 1,
            ..willie
        },
    )
    .await?;
    let cmd = player.continuity.next_command_id;
    let greeting = talk(&mut owner, &player, npc, cmd, "hi").await?;
    assert!(
        greeting
            .iter()
            .any(|s| s.contains("Hiho") && s.contains("trade")),
        "{greeting:?}"
    );
    let prompt = ["Have you found a banana for me?"];
    assert_eq!(
        talk(&mut owner, &player, npc, cmd + 1, "banana").await?,
        prompt
    );
    assert_eq!(
        talk(&mut owner, &player, npc, cmd + 2, "no").await?,
        ["Too bad."]
    );
    check_pack(2, 0).await?;
    for (offset, remaining, shields) in [(3, 1, 1), (5, 0, 2)] {
        assert_eq!(
            talk(&mut owner, &player, npc, cmd + offset, "banana").await?,
            prompt
        );
        assert_eq!(
            talk(&mut owner, &player, npc, cmd + offset + 1, "yes").await?,
            ["A banana! Great. Here, take this shield, I don't need it anyway."]
        );
        check_pack(remaining, shields).await?;
    }
    assert_eq!(
        talk(&mut owner, &player, npc, cmd + 7, "banana").await?,
        prompt
    );
    talk_expecting(
        &mut owner,
        &player,
        npc,
        cmd + 8,
        "yes",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    check_pack(0, 2).await?;
    let claims: Vec<String> = sqlx::query_scalar(
        "SELECT claim_production_key FROM game_reward_claims
         WHERE character_id=encode($1,'hex')::uuid ORDER BY claim_production_key LIMIT 5",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_all(&h.pool)
    .await?;
    // Each accepted repeatable trade has its own durable claim alongside the palms.
    assert_eq!(claims.len(), 4);
    let (exchanges, sources) = claims.split_at(2);
    assert!(
        exchanges
            .iter()
            .all(|key| key.starts_with("oteryn:quest-exchange/"))
    );
    assert_ne!(exchanges[0], exchanges[1]);
    assert_eq!(sources, [palms[0].claim.as_str(), palms[1].claim.as_str()]);
    Ok(())
}
