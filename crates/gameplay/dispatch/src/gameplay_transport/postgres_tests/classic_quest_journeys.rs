use super::fixture::{Harness, debug, id, run};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::l6_world_pickups_fixtures::{NativeCrop, native_crop};
use super::m39_bone_journey_fixtures::{stage, use_at};
use super::quest_catalogue_chests_fixtures::{cases_including, execute_committed};
use super::quest_world_callbacks_fixtures::{callback, local, wire};
use super::questpc7_native_deaths_fixtures::{lethal_creature, prepare_native_hunter};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::{ChannelRuntimeV1, NodeId};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use oteryn_gameplay_quests::quest::{death_objectives, world_callbacks::Position};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::{
    COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition, decode_step_result,
    encode_step_intent,
};

#[test]
fn q008_berserker_approach_kills_and_treasure() -> TestResult {
    hunt(
        "berserker-treasure",
        "m01b/berserker-treasure/s1/white_pearls",
    )
}

#[test]
fn q009_black_knight_chamber_spawns_and_credits_the_knight() -> TestResult {
    hunt("black-knight", "black-knight-chamber")
}

#[test]
fn q041_griffin_shield_source_rewards() -> TestResult {
    source_rewards(&[
        "oteryn:reward-claim.kv.griffinshield1",
        "oteryn:reward-claim.kv.griffinshield2",
        "oteryn:reward-claim.kv.griffinshield3",
    ])
}

#[test]
fn q042_heaven_blossom_barrel_reward() -> TestResult {
    source_rewards(&["oteryn:reward-claim.kv.heavenblossom"])
}

#[test]
fn q043_hidden_threats_selectors_grant_both_fragments_and_the_file() -> TestResult {
    source_rewards(&[
        "oteryn:reward-claim.quest.u11_50.hidden_threats.rewards.key_fragment01",
        "oteryn:reward-claim.quest.u11_50.hidden_threats.rewards.key_fragment02",
        "oteryn:reward-claim.quest.u11_50.hidden_threats.rewards.metal_file",
    ])
}

fn source_rewards(claims: &[&str]) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let cases = cases_including(|key| claims.contains(&key))?;
    for claim in claims {
        assert_eq!(
            cases
                .iter()
                .filter(|case| case.claim == *claim && case.servable)
                .count(),
            1,
            "{claim}"
        );
    }
    execute_committed(cases)
}

fn hunt(name: &'static str, entry: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run(name, move || {
        run(async |admin| {
            let objective = death_objectives::load()?
                .iter()
                .find(|rule| rule.key == format!("oteryn:quest-death/{name}"))
                .ok_or("hunt objective")?;
            let entry = callback(entry)?
                .selector
                .position
                .ok_or("hunt entry tile")?;
            let at = Position {
                x: entry.x - 1,
                ..entry
            };
            let world_region = match name {
                "berserker-treasure" => include_bytes!(
                    "../../../../../../content/world/placements/region-z11-x129-y124.b3"
                )
                .as_slice(),
                "black-knight" => include_bytes!(
                    "../../../../../../content/world/placements/region-z11-x128-y124.b3"
                )
                .as_slice(),
                _ => return Err("unknown hunt".into()),
            };
            let h = Harness::create_with_admission_seed(admin, "classic_quest_hunt", true, false)
                .await?;
            prepare_current_session(&h).await?;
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
            let world = native_crop(
                native,
                NativeCrop {
                    bytes: world_region,
                    region: ((-entry.floor).try_into()?, entry.x / 256, entry.y / 256),
                    bounds: (entry.x - 3, entry.y - 3, entry.x + 3, entry.y + 2),
                    start: (at.x, at.y),
                    expected: Vec::new(),
                },
            )?;
            let cells = world
                .movement_cells(activated.qualified_room().movement_cells())
                .map_err(debug)?;
            let start = local(at);
            deps.combat_room = Some(
                activated
                    .qualified_room()
                    .bundle_view(
                        cells.clone(),
                        activated.frame_binding().digest(),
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
                activated.frame_binding().digest(),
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
            .bind(activated.frame_binding().digest().as_slice()).execute(&h.pool).await?;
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
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(generation);
            owner.movement_cells = (&cells).into();
            owner.quest_catalogue = Some(catalogue);
            owner.premium_coordinator = Some(&premium);
            owner.admit_premium(id(40), admitted.game_session_id);
            owner.admit_progression_session(&mut admitted).await;
            owner.admit_quest_session(&admitted).await;
            deps.initialize(&owner).await;
            prepare_native_hunter(&owner, &admitted).await?;
            assert_eq!(stage(&h, &objective.stage).await?, None);
            let command = admitted.continuity.next_command_id;
            let result = wire(
                &owner,
                &mut admitted,
                command,
                COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                encode_step_intent(StepDirection::East),
            )
            .await?;
            assert_eq!(
                decode_step_result(&result).map_err(debug)?,
                StepDisposition::Moved
            );
            assert_eq!(
                stage(&h, &objective.stage).await?,
                Some(objective.stage_value)
            );

            for count in 1..=objective.required {
                let target = if objective.guardian.is_some() {
                    owner
                        .refresh_quest_session(admitted.game_session_id, false)
                        .await;
                    owner
                        .quest_guardian_for_test(&objective.key)
                        .await
                        .ok_or("Black Knight guardian")?
                } else {
                    // The player just vacated this walkable cell inside the death bounds.
                    let position = start;
                    let mut runtime = owner.runtime.lock().await;
                    let policy = runtime
                        .companion_policy(&objective.creature)
                        .map_err(debug)?;
                    let target = runtime
                        .admit_encounter_actor(&objective.creature, policy.maximum_health, position)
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
                assert_eq!(stage(&h, &objective.counter).await?, Some(i64::from(count)));
            }
            if objective.guardian.is_none() {
                let treasure = Position {
                    x: entry.x + 1,
                    ..entry
                };
                assert_eq!(
                    use_at(&mut owner, &mut admitted, treasure).await?.0,
                    UseDisposition::Committed
                );
                let completed: bool = sqlx::query_scalar(
                "SELECT completed_character_revision IS NOT NULL FROM game_character_quest_states WHERE quest_key=$1",
            ).bind(&objective.quest).fetch_one(&h.pool).await?;
                assert!(completed, "the treasure claim closes the six-kill journey");
            }
            Ok(())
        })
    })
}
