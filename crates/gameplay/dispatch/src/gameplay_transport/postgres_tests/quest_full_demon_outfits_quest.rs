//! From the real Annihilator armour chest to Avar Tar, without importing any quest state.
use super::{
    Dependencies, TestResult,
    annihilator_route_fixtures::{use_target, use_target_with_achievement_status},
    classic_quests_fixtures::{install_positions, talk},
    fixture::{Harness, debug, id, run},
    quest_catalogue_chests_fixtures::cases_including,
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
    item_ref_admission::NativeItemWeights,
    last_position::AdmissionPosition,
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::{reward_callbacks, world_callbacks::Position};
use oteryn_protocol_oteryn::{
    tutorial_notices::CAPABILITY_TUTORIAL_NOTICES_V1,
    world_object::{CAPABILITY_WORLD_INTERACTION_V1, UseDisposition},
};
use std::time::Instant;

#[test]
fn annihilator_chest_to_avar_tar() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let name = "demon_outfits_quest";
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        name,
        256 << 20,
        move || {
            run(|admin| async move {
                let h = Harness::create_with_admission_seed(admin, name, false, false).await?;
                let result = play(&h).await;
                h.cleanup().await?;
                result
            })
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(h: &Harness) -> TestResult {
    let catalogue = super::quest_container_chests_fixtures::embedded_catalogue()?;
    let base = reward_callbacks::offered_rows(&catalogue)?
        .into_iter()
        .find(|c| c.key == "oteryn:quest-reward/l3-demon-base")
        .ok_or("Demon base callback")?;
    let [gate] = base.storage.as_slice() else {
        return Err("base prerequisite".into());
    };
    let exit: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/annihilator-exit.json"
    )))?;
    let claim = exit["claim"].as_str().ok_or("Annihilator claim")?;
    let chest = cases_including(|k| k == claim)?
        .into_iter()
        .find(|c| c.claim == claim && c.servable && c.root == "oteryn:item.tibia.i3388")
        .ok_or("Crystal Demon armor placement")?;
    let (x, y, floor) = chest.position;
    let at = TilePos { x, y, floor };
    let start = TilePos { y: y + 1, ..at };
    let placements: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/world/npc-placements/placements-00000-00055.json"
    )))?;
    let npc = placements["records"]
        .as_array()
        .ok_or("placements")?
        .iter()
        .map(|r| &r["declaration"])
        .find(|r| r["npc"] == base.npc)
        .ok_or("Avar Tar")?;
    let cell = &npc["cell"];
    let avar = Position {
        x: serde_json::from_value(cell["x"].clone())?,
        y: serde_json::from_value(cell["y"].clone())?,
        floor: -serde_json::from_value::<i8>(cell["floor"].clone())?,
    };
    let approach = Position {
        y: avar.y - 1,
        ..avar
    };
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
    let world = super::source_world_crop::compiled_step_passage(
        [
            start,
            at,
            TilePos {
                x: approach.x,
                y: approach.y,
                floor: approach.floor,
            },
        ],
        native,
    )?;
    let target =
        super::reward_journey_fixtures::object(&world, at, chest.appearance, Some(chest.unique))?;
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
        16,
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
    owner.quest_catalogue = Some(catalogue.clone());
    let mut admitted = deps.admitted;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    // The Annihilator achievement text is delivered on the tutorial notice channel.
    let offered = owner.offered_capabilities();
    let mut pending = vec![
        CAPABILITY_WORLD_INTERACTION_V1,
        CAPABILITY_TUTORIAL_NOTICES_V1,
    ];
    let mut supported = std::collections::BTreeSet::new();
    while let Some(id) = pending.pop() {
        if supported.insert(id) {
            let capability = offered
                .iter()
                .find(|cap| cap.id == id)
                .ok_or("missing journey capability")?;
            pending.extend_from_slice(capability.requires);
        }
    }
    let caps: Vec<_> = supported.into_iter().collect();
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(offered, &caps).ok_or("journey capabilities")?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_TUTORIAL_NOTICES_V1)
    );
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
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    super::qengine_outfit_stories_fixtures::earn_level(&owner, &admitted, &authority, 100).await?;
    let assert_unearned = || async {
        let state = h
            .root
            .read_character_quest_state(&authority, fence.character_id)
            .await
            .map_err(debug)?;
        assert_eq!(
            state.tracks().get(&gate.track),
            None,
            "no Annihilator storage despite the independent claim"
        );
        TestResult::Ok(())
    };
    assert_unearned().await?;
    assert_eq!(
        use_target_with_achievement_status(
            &mut owner,
            &mut admitted,
            &target,
            Some("Congratulations! You earned the achievement \"Annihilator\".")
        )
        .await?,
        UseDisposition::Committed
    );
    assert_eq!(
        use_target(&mut owner, &mut admitted, &target).await?,
        UseDisposition::NothingToUse
    );
    let earned:(i64,i64,i64) = sqlx::query_as("SELECT (SELECT count(*) FROM game_reward_claims WHERE claim_production_key=$1), (SELECT count(*) FROM game_item_instances WHERE definition_production_key=$2), (SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/annihilator')")
        .bind(claim).bind(&chest.root).fetch_one(&h.pool).await?;
    assert_eq!(earned, (1, 1, 1));
    super::explorer_society_journey_fixtures::relocate(&owner, &admitted, approach).await?;
    let [npc] = install_positions(&owner, &admitted, [base.npc.as_str()], [avar]).await?;
    // Check the Fandom plural separately before using Crystal's singular prompt.
    assert!(
        !talk(&mut owner, &admitted, npc, 2600, "hi")
            .await?
            .is_empty()
    );
    let plural = super::qengine_rewards_fixtures::talk_outcome(
        &mut owner,
        &mut admitted,
        npc,
        2601,
        "outfits",
    )
    .await?;
    eprintln!(
        "outfits {:?} {:?}",
        plural.disposition,
        plural.conversation.map(|c| c.lines)
    );
    // The chest claim does not advance the NPC's storage. Try base first, then
    // restart the conversation to exercise both addon gates independently.
    assert_unearned().await?;
    for (id, word) in [(2602, "base"), (2607, "shield"), (2612, "helmet")] {
        talk(&mut owner, &admitted, npc, id, "bye").await?;
        assert!(
            !talk(&mut owner, &admitted, npc, id + 1, "hi")
                .await?
                .is_empty()
        );
        for (command, prompt) in [(id + 2, "outfit"), (id + 3, "yes")] {
            assert_eq!(
                talk(&mut owner, &admitted, npc, command, prompt).await?,
                ["Choose the base, shield or helmet."]
            );
        }
        let reply = super::qengine_rewards_fixtures::talk_outcome(
            &mut owner,
            &mut admitted,
            npc,
            id + 4,
            word,
        )
        .await?;
        eprintln!(
            "Avar Tar {word} {:?} {:?}",
            reply.disposition,
            reply.conversation.map(|c| c.lines)
        );
        assert_eq!(
            reply.disposition,
            oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::Rejected,
            "{word} without prerequisite"
        );
        assert!(!reply.inventory_changed);
        assert_unearned().await?;
        let grants:(i64,i64) = sqlx::query_as("SELECT (SELECT count(*) FROM game_account_appearance_unlocks WHERE unlock_key LIKE 'oteryn:outfit.demon/quest-grant/%'), (SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/true_dedication')").fetch_one(&h.pool).await?;
        assert_eq!(grants, (0, 0));
    }
    Ok(())
}
