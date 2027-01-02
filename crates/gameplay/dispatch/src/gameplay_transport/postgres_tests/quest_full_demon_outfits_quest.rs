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
    let assert_stage = async |expected: Option<i64>| -> TestResult {
        let state = h
            .root
            .read_character_quest_state(&authority, fence.character_id)
            .await
            .map_err(debug)?;
        assert_eq!(
            state.tracks().get(&gate.track),
            expected.as_ref(),
            "Annihilator claim and outfit handoff"
        );
        TestResult::Ok(())
    };
    assert_stage(None).await?;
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
    assert_stage(Some(gate.minimum)).await?;
    let explanation = [
        "I'm tired of all these young unskilled wannabe heroes. Every Tibian can show his skills or actions by wearing a special outfit. To prove oneself worthy of the demon outfit, this is how it goes: ...",
        "The base outfit will be granted for completing the annihilator quest, which isn't much of a challenge nowadays, in my opinion. Anyway ...",
        "The shield however will only be granted to those adventurers who have finished the demon helmet quest. ...",
        "Well, the helmet is for those who really are tenacious and have hunted down all 6666 demons and finished the demon oak as well. ...",
        "Are you interested?",
    ];
    let outfit = base.outfit.as_ref().ok_or("base outfit")?;
    assert_eq!(outfit.addons, 0);
    let base_key = outfit.grant_key(0);
    for (id, prompt, word) in [
        (2600, "outfits", "shield"),
        (2605, "outfit", "base"),
        (2610, "outfits", "base"),
        (2615, "outfit", "shield"),
        (2620, "outfits", "helmet"),
    ] {
        assert!(!talk(&mut owner, &admitted, npc, id, "hi").await?.is_empty());
        assert_eq!(
            talk(&mut owner, &admitted, npc, id + 1, prompt).await?,
            explanation
        );
        assert_eq!(
            talk(&mut owner, &admitted, npc, id + 2, "yes").await?,
            [
                "So you want to have the demon outfit, hah! Let's have a look first if you really deserve it. Tell me: {base}, {shield} or {helmet}?"
            ]
        );
        let reply = super::qengine_rewards_fixtures::talk_outcome(
            &mut owner,
            &mut admitted,
            npc,
            id + 3,
            word,
        )
        .await?;
        use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
        if id == 2605 {
            assert_eq!(reply.disposition, NpcIntentDisposition::Ok);
            let said = base
                .reply
                .iter()
                .map(|line| line.replace("|PLAYERNAME|", "Quest witness"));
            let lines = reply.conversation.ok_or("base response")?.lines;
            assert_eq!(lines, said.collect::<Vec<_>>());
        } else {
            assert_eq!(
                reply.disposition,
                NpcIntentDisposition::Rejected,
                "{word} prerequisite or replay"
            );
            assert!(!reply.inventory_changed);
        }
        let owns_base = id >= 2605;
        assert_stage(Some(if owns_base { gate.set } else { gate.minimum })).await?;
        let state = h
            .root
            .read_character_quest_state(&authority, fence.character_id)
            .await
            .map_err(debug)?;
        let [journey] = base.participants.as_slice() else {
            return Err("Demon Outfits progress".into());
        };
        assert_eq!(journey.quest, "oteryn:quest.demon_outfits_quest");
        assert_eq!(journey.storage.len(), 2);
        for stage in &journey.storage {
            assert_eq!(
                state.tracks().get(&stage.track).copied(),
                owns_base.then_some(stage.set)
            );
        }
        let grants: (i64, i64, i64) = sqlx::query_as(
            "SELECT
                (SELECT count(*) FROM game_account_appearance_unlocks WHERE unlock_key=$1),
                (SELECT count(*) FROM game_account_appearance_unlocks WHERE unlock_key LIKE 'oteryn:outfit.demon/quest-grant/%'),
                (SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/true_dedication')"
        ).bind(&base_key).fetch_one(&h.pool).await?;
        assert_eq!(grants, (i64::from(owns_base), i64::from(owns_base), 0));
        talk(&mut owner, &admitted, npc, id + 4, "bye").await?;
    }
    Ok(())
}
