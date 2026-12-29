use super::explorer_brooch_journey_fixtures::{claims, open_edron_orc_cave, walk_to};
use super::fixture::{Harness, debug, id, run};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::m39_bone_journey_fixtures::{stage, use_at};
use super::quest_world_callbacks_fixtures::{callback, local};
use super::questpc7_native_deaths_fixtures::{lethal_creature, prepare_native_hunter};
use super::source_map_walk_fixtures::tile;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::{ChannelRuntimeV1, NodeId};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use oteryn_gameplay_quests::quest::{death_objectives, world_callbacks::Position};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1,
};

const NAME: &str = "berserker-treasure";

#[test]
fn berserker_treasure_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    scenario_thread::run_with_stack(NAME, 256 << 20, move || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "classic_quest_hunt", true, false)
                .await?;
            scenario_thread::with_fixture(h, async |h| play(h).await).await
        })
    })?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?}",
        started.elapsed()
    );
    Ok(())
}

async fn play(h: &Harness) -> TestResult {
    let entry_key = "m01b/berserker-treasure/s1/white_pearls";
    let objective = death_objectives::load()?
        .iter()
        .find(|rule| rule.key == format!("oteryn:quest-death/{NAME}"))
        .ok_or("hunt objective")?;
    let entry = callback(entry_key)?
        .selector
        .position
        .ok_or("hunt entry tile")?;
    // Surface tile west of Edron Orc Cave's open ramp, as in Shaman Treasure.
    let at = Position {
        x: 33172,
        y: 31900,
        floor: -7,
    };
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("generation")?;
    let native = generation.native_gameplay().ok_or("native")?;
    let catalogue = super::quest_container_chests_fixtures::embedded_catalogue()?;
    let world = super::source_world_crop::node_regions(
        tile(33120, 31884, entry.floor),
        tile(entry.x + 2, 31940, at.floor),
        tile(at.x, at.y, at.floor),
        native,
    )?;
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let start = local(at);
    let frame = world.frame_binding_digest(deps.admitted.world_id);
    deps.combat_room = Some(
        activated
            .qualified_room()
            .bundle_view(
                cells.clone(),
                frame,
                world.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: start.x,
                    y: start.y,
                    floor: start.floor,
                },
            )
            .ok_or("hunt room")?,
    );
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        pin,
    )
    .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, start)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(deps.admitted.game_session_id)
            .await?
            .0;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                .bind(id(42).as_slice()).bind(id(43).as_slice())
                .bind(generation.identity().server_artifact_digest().as_slice())
                .bind(generation.identity().client_artifact_digest().as_slice())
                .bind(frame.as_slice()).execute(&h.pool).await?;
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence,
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence,
            &NativeItemWeights(native),
            &crate::durability::starter_grant::StarterTemplate {
                definition: crate::durability::item_mint::TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..crate::durability::starter_grant::StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;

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
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.runtime_actor = Some(deps.actor);
    admitted.item_fence = Some(fence);
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(catalogue);
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), admitted.game_session_id);
    // The harness row carries fixture revisions, which a progression binding refuses.
    super::qengine_outfit_stories_fixtures::seed_production_progression_context(
        h,
        &owner,
        admitted.game_session_id,
    )
    .await?;
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    deps.initialize(&owner).await;
    prepare_native_hunter(&owner, &admitted).await?;

    let mut chests = super::quest_catalogue_chests_fixtures::cases()?
        .into_iter()
        .filter(|case| {
            case.claim
                .ends_with(".berserker_treasure.rewards.white_pearls")
        });
    let chest = chests.next().ok_or("white pearls chest")?;
    assert!(chest.servable && chests.next().is_none());
    let (x, y, floor) = chest.position;
    let treasure = Position { x, y, floor };
    let completed = async || -> TestResult<bool> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_character_quest_states
                         WHERE quest_key=$1 AND completed_character_revision IS NOT NULL)",
        )
        .bind(&objective.quest)
        .fetch_one(&h.pool)
        .await?)
    };

    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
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
    .ok_or("cave movement capabilities")?;
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    // The shared cave lever removes the stone on floor 8. Follow the southern
    // crossing and eastern pit in the retained x129-y124 map region.
    walk_to(&mut owner, &mut admitted, tile(33174, 31900, -8)).await?;
    open_edron_orc_cave(&mut owner, &mut admitted).await?;
    for landing in [
        tile(33164, 31932, -9),
        tile(33153, 31930, -10),
        tile(33165, 31930, -11),
    ] {
        walk_to(&mut owner, &mut admitted, landing).await?;
        assert_eq!(stage(h, &objective.stage).await?, None);
    }
    let west = Position {
        x: entry.x - 1,
        ..entry
    };
    walk_to(&mut owner, &mut admitted, tile(west.x, west.y, west.floor)).await?;
    // A death in the correct room before STEP must earn no credit.
    for count in 0..=objective.required {
        let spawn = local(if count == 0 { entry } else { west });
        let target = {
            let mut runtime = owner.runtime.lock().await;
            let policy = runtime
                .companion_policy(&objective.creature)
                .map_err(debug)?;
            let target = runtime
                .admit_encounter_actor(&objective.creature, policy.maximum_health, spawn)
                .map_err(debug)?;
            runtime
                .install_creature_policy(target, &objective.creature)
                .map_err(debug)?;
            target
        };
        lethal_creature(
            &owner,
            &admitted,
            target,
            5000 + u64::from(count),
            &objective.creature,
        )
        .await?;
        // No encounter owns this fixture actor, so the fixture retires the
        // dead one; its slot is otherwise held and the next kill has none.
        owner
            .runtime
            .lock()
            .await
            .remove_encounter_actor(target)
            .map_err(debug)?;

        assert!(!completed().await?);
        if count != 0 {
            assert_eq!(stage(h, &objective.counter).await?, Some(i64::from(count)));
            continue;
        }
        assert_eq!(stage(h, &objective.counter).await?, None);
        assert_eq!(stage(h, &objective.stage).await?, None);
        walk_to(
            &mut owner,
            &mut admitted,
            tile(entry.x, entry.y, entry.floor),
        )
        .await?;
        assert_eq!(
            stage(h, &objective.stage).await?,
            Some(objective.stage_value)
        );
    }
    claims(h, &admitted, &[], 0).await?;
    assert_eq!(
        use_at(&mut owner, &mut admitted, treasure).await?.0,
        UseDisposition::Committed
    );
    assert!(completed().await?);
    assert_eq!(
        use_at(&mut owner, &mut admitted, treasure).await?.0,
        UseDisposition::NothingToUse
    );
    claims(h, &admitted, &[&chest.claim], 0).await?;
    let bag = h
        .root
        .read_character_backpack(&authority, fence.character_id)
        .await
        .map_err(debug)?
        .ok_or("backpack")?;
    let [entry] = bag.entries.as_slice() else {
        return Err("expected a single reward bag".into());
    };
    assert_eq!(entry.item.definition.production_key, chest.root);
    assert_eq!(entry.item.quantity, chest.quantity);
    let receipts: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT uuid_send(item_instance_id) FROM game_reward_claim_mint_receipts
                     WHERE claim_production_key=$1 LIMIT 2",
    )
    .bind(&chest.claim)
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(receipts, [entry.item.item_instance_id.to_vec()]);
    let rewards: Vec<(String, i64)> = sqlx::query_as(
        "SELECT i.definition_production_key,i.quantity
         FROM game_item_nested_entries e JOIN game_item_instances i USING(item_instance_id)
         WHERE e.parent_item_instance_id=encode($1,'hex')::uuid
         ORDER BY e.placement_ordinal",
    )
    .bind(entry.item.item_instance_id.as_slice())
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        rewards,
        chest
            .contents
            .into_iter()
            .map(|(key, count, _)| (key, count))
            .collect::<Vec<_>>()
    );
    Ok(())
}
