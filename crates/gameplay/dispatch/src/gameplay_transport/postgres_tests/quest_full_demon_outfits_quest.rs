//! Annihilator reward room to Avar Tar. The chest claim and NPC track are separate owners.
use super::{
    Dependencies, TestResult,
    annihilator_route_fixtures::{target, use_target, use_target_with_achievement_status},
    chest_quest_journey_fixtures::cell,
    classic_quests_fixtures::{install_positions, talk, talk_expecting},
    fixture::{Harness, debug, id},
};
use crate::{
    content::channel_content_pin::ChannelContentPin,
    foundation::ChannelRuntimeV1,
    gameplay_transport::{
        capabilities::SelectedCapabilities, connection::FirstEntryOutcome,
        item_ref_admission::NativeItemWeights, last_position::AdmissionPosition,
    },
};
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, reward_callbacks, world_callbacks::Position,
};
use oteryn_protocol_oteryn::{npc_service::NpcIntentDisposition, world_object::UseDisposition};
use std::{sync::Arc, time::Instant};

#[test]
fn demon_outfits_earned_claim_to_avar_tar() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_async_with_stack(
        256 << 20,
        async move |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "demon_outfits", false, false).await?;
            let result = play(&h).await;
            h.cleanup().await?;
            result
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED demon_outfits duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(h: &Harness) -> TestResult {
    let catalogue = Arc::new(
        load_embedded_quest_state("content-1")
            .map_err(debug)?
            .catalogue()
            .clone(),
    );
    let base = reward_callbacks::load_for(&catalogue)?
        .into_iter()
        .find(|r| r.key.ends_with("/l3-demon-base"))
        .ok_or("Demon base")?;
    let exit: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/annihilator-exit.json"
    ))?;
    let claim = exit["claim"].as_str().ok_or("Annihilator claim")?;
    let chest = super::quest_catalogue_chests_fixtures::cases_including(|k| k == claim)?
        .into_iter()
        .find(|c| c.servable && c.claim == claim && c.root == "oteryn:item.tibia.i3388")
        .ok_or("Demon Armor chest")?;
    let (x, y, floor) = chest.position;
    let start = cell(x, y + 1, floor);
    let placements: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/world/npc-placements/placements-00000-00055.json"
    ))?;
    let npc = &placements["records"]
        .as_array()
        .ok_or("NPC placements")?
        .iter()
        .map(|r| &r["declaration"])
        .find(|r| r["npc"] == base.npc)
        .ok_or("Avar Tar")?["cell"];
    let mut at: Position = serde_json::from_value(npc.clone())?;
    at.floor = -at.floor;
    let admission = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let generation = controller.active().ok_or("production generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let world = super::source_world_crop::compile_regions(
        cell(x, y, floor),
        cell(at.x + 1, at.y + 1, at.floor),
        start,
        native,
        |d| {
            (d.x == x && d.y == y && d.floor == floor)
                || (d.x == at.x && d.y == at.y && d.floor == at.floor)
        },
    )?;
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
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
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        4,
        pin,
    )
    .map_err(debug)?;
    let reserved = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
    runtime
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);

    use crate::gameplay_transport::spell_premium_coordinator::{
        SpellPremiumCoordinator, purchase_fixture,
    };
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(catalogue);
    let mut admitted = deps.admitted;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let caps: &[u32] = &[4, 6, 13, 15, 16];
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), caps)
            .ok_or("journey capabilities")?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "gameplay fence")?
        .ok_or("session")?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                    .map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    admitted.item_fence = Some(fence.item_fence());
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            admission.operation(),
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    let template = crate::durability::starter_grant::StarterTemplate {
        definition: crate::durability::item_mint::TypedDefinitionRef {
            family: "Item".into(),
            production_key: "oteryn:item.tibia.i2854".into(),
            revision_ref: "definition-r1".into(),
        },
        ..crate::durability::starter_grant::StarterTemplate::main()
    };
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &NativeItemWeights(native),
            &template,
        )
        .await
        .map_err(debug)?;
    owner.admit_quest_session(&admitted).await;
    deps.initialize(&owner).await;
    assert!(owner.track_restored(
        admitted.game_session_id,
        deps.actor,
        &AdmissionPosition::FirstLogin,
        fence
    ));
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), admitted.game_session_id);
    super::qengine_outfit_stories_fixtures::earn_level(&owner, &admitted, &authority, 100).await?;
    let armor = target(owner.bundle_map().ok_or("map")?, x, y)?;
    assert_eq!(
        use_target_with_achievement_status(
            &mut owner,
            &mut admitted,
            &armor,
            Some("Congratulations! You earned the achievement \"Annihilator\".")
        )
        .await?,
        UseDisposition::Committed
    );
    assert_eq!(
        use_target(&mut owner, &mut admitted, &armor).await?,
        UseDisposition::NothingToUse
    );
    let earned:(i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM game_reward_claims WHERE claim_production_key=$1),(SELECT count(*) FROM game_item_instances WHERE definition_production_key=$2),(SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/annihilator')").bind(claim).bind(&chest.root).fetch_one(&h.pool).await?;
    assert_eq!(earned, (1, 1, 1));
    {
        let mut runtime = owner.runtime.lock().await;
        let before = runtime.read_actor_position(deps.actor).map_err(debug)?;
        let beside = super::quest_world_callbacks_fixtures::local(Position { y: at.y + 1, ..at });
        let step = crate::map::floor::prepare_quest_callback_teleport(
            &runtime,
            &cells,
            deps.actor,
            admitted.game_session_id,
            before,
            beside,
            false,
            &Default::default(),
        )
        .map_err(debug)?;
        runtime.commit_source_step(step).map_err(debug)?;
    }
    let [avar] = install_positions(&owner, &admitted, [&base.npc], [at]).await?;
    let id = admitted.continuity.next_command_id;
    talk(&mut owner, &admitted, avar, id, "hi").await?;
    for (offset, word) in [(1, "outfit"), (2, "yes")] {
        assert_eq!(
            talk(&mut owner, &admitted, avar, id + offset, word).await?,
            ["Choose the base, shield or helmet."]
        );
    }
    // No base for the shield. Even base is currently unreachable because the
    // shared chest claim does not populate Avar Tar's required progress track.
    for (offset, word) in [(3, "shield"), (4, "base")] {
        talk_expecting(
            &mut owner,
            &admitted,
            avar,
            id + offset,
            word,
            NpcIntentDisposition::Rejected,
        )
        .await?;
    }
    let missing:(i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM game_character_quest_tracks WHERE track_key=$1 AND value>0),(SELECT count(*) FROM game_account_appearance_unlocks WHERE unlock_key LIKE 'oteryn:outfit.demon/%'),(SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/true_dedication')").bind(&base.storage[0].track).fetch_one(&h.pool).await?;
    assert_eq!(
        missing,
        (0, 0, 0),
        "replace this slice when chest credit reaches Avar Tar"
    );
    eprintln!("POSTGRES_CASE_OBSERVED Annihilator earned once, Demon base unavailable");
    Ok(())
}
