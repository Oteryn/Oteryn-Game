//! Through Norbert's Netherworld offer. The stump and ghostly water remain unbound.
use super::{
    Dependencies, TestResult,
    fixture::{Harness, debug, id, run},
    prepare_current_session,
    quest_world_callbacks_fixtures::{local, world_with_native_items},
    questpc7_feaster_fixtures as prefix,
    questpc7_ferumbras_fixtures::{guardian, step, value},
    reset,
};
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_quests::quest::{
    reward_callbacks,
    world_callbacks::{EncounterPhase, Position},
};
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::sync::Arc;

#[test]
fn norbert_to_brain_head_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "feaster-brain-head",
        256 << 20,
        journey,
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED feaster-brain-head duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

fn journey() -> TestResult {
    run(async |admin| {
        reset();
        let h = Harness::create_quest_reward(admin, "feaster_brain_head", true).await?;
        prepare_current_session(&h).await?;
        let rows = oteryn_gameplay_quests::quest::world_callbacks::load()?;
        let entry = rows
            .iter()
            .find(|c| c.key == "oteryn:quest-callback/questpc7-feaster-entry")
            .ok_or("Norbert entry")?;
        let callback = rows
            .iter()
            .find(|c| {
                c.quest == entry.quest && c.key == "oteryn:quest-callback/q115-feaster-brain-head"
            })
            .ok_or("Brain Head")?;
        let encounter = callback.effects.encounter.as_ref().ok_or("room")?;
        let trigger = callback.selector.position.ok_or("portal")?;
        let route = entry.selector.position.ok_or("entry")?;
        let start = Position {
            x: route.x - 1,
            ..route
        };
        let mut deps = Dependencies::new()?;
        let (controller, activated) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let generation = controller.active().ok_or("active generation")?;
        let native = generation.native_gameplay().ok_or("native profiles")?;
        let Some(EncounterPhase::RoomDeaths {
            exit,
            after_kill_ms,
            ..
        }) = encounter.phase
        else {
            return Err("Brain Head room timer".into());
        };
        let mut objects = prefix::objects()?;
        objects.push((exit, 100));
        let world = world_with_native_items(
            callback,
            trigger,
            &objects,
            native,
            &prefix::native_items()?,
        )?;
        let initial_level = encounter.minimum_level;
        let policy = native
            .progression()
            .ok_or("native progression")?
            .policy_for("profile-1", "ruleset-1", "content-1")
            .map_err(debug)?;
        let binding = crate::gameplay_transport::SessionProgressionBinding::from_content(policy);
        let xp = binding
            .policy
            .thresholds
            .iter()
            .find(|t| t.level == initial_level)
            .ok_or("native initial level threshold")?
            .minimum_experience
            .get();
        let inserted = sqlx::query("INSERT INTO game_character_progression_state VALUES(encode($1,'hex')::uuid,1,$2,$3,'profile-1','ruleset-1','content-1',$4,$5,$6,$7,$8)")
                .bind(id(41).as_slice()).bind(i64::from(initial_level)).bind(xp).bind(&binding.context.simulation).bind(&binding.context.evidence)
                .bind(&binding.context.declaration).bind(&binding.policy_revision).bind(&binding.reward_revision).execute(&h.pool).await?;
        assert_eq!(inserted.rows_affected(), 1);
        let cells = world
            .movement_cells(activated.qualified_room().movement_cells())
            .map_err(debug)?;
        let frame = world.frame_binding_digest(deps.admitted.world_id);
        let room = activated
            .qualified_room()
            .bundle_view(
                cells.clone(),
                frame,
                world.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: i32::from(start.x),
                    y: i32::from(start.y),
                    floor: -i16::from(start.floor),
                },
            )
            .ok_or("bundle room")?;
        let pin = crate::content::channel_content_pin::ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            frame,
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
            64,
            pin,
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(deps.actor, local(start))
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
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
        let mut owner = deps.owner(&h, &authority);
        owner.premium_coordinator = Some(&premium);
        owner.admit_premium(id(40), deps.admitted.game_session_id);
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        owner.rooms = crate::gameplay_transport::SeamRooms::new(Some(&room), Some(&room));
        owner.quest_catalogue = Some(Arc::new(
            oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                .map_err(debug)?
                .catalogue()
                .clone(),
        ));
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "fence")?
            .ok_or("fence")?;
        admitted.item_fence = Some(fence.item_fence());
        sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice()).bind(frame.as_slice()).execute(&h.pool).await?;
        let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
        h.root
            .initialize_admission_equipment(
                &authority,
                &h.node,
                &fence.item_fence(),
                generation.identity().server_artifact_digest(),
                fresh.operation(),
            )
            .await
            .map_err(debug)?;
        h.root
            .grant_starter_items(
                &authority,
                &h.node,
                &fence.item_fence(),
                &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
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
        super::questpc7_native_deaths_fixtures::prepare_native_hunter(&owner, &admitted).await?;
        owner.admit_progression_session(&mut admitted).await;
        super::questpc6_fibula_route_fixtures::level(&owner, &mut admitted, initial_level).await?;
        owner.admit_quest_session(&admitted).await;
        assert!(
            owner
                .refresh_source_party_presence(deps.actor, admitted.game_session_id)
                .await
        );

        // Premium, level, travel and ordinary supplies (skull, flower and backpack)
        // are prepared. Norbert, the three bells, potion and both hand-ins use dispatch.
        prefix::exercise(&mut owner, &mut admitted, &h).await?;
        let report = reward_callbacks::load()?
            .into_iter()
            .find(|r| r.quest == entry.quest && r.completes)
            .ok_or("Norbert final report")?;
        let npc = {
            let runtime = owner.runtime.lock().await;
            runtime
                .visible_entities()
                .npcs
                .into_iter()
                .find_map(|npc| {
                    (runtime.npc_key(npc.actor) == Some(report.npc.as_str())).then_some(EntityRef {
                        identity: npc.actor.placement_identity(),
                        generation: npc.generation,
                    })
                })
                .ok_or("Norbert")?
        };
        let greeting = admitted.continuity.next_command_id;
        let keyword = greeting.checked_add(1).ok_or("command exhaustion")?;
        super::grizzly_npc_fixtures::wire::talk_refused(
            &mut owner,
            &mut admitted,
            npc,
            &[
                (greeting, "hi"),
                (
                    keyword,
                    report.keywords.first().ok_or("report keyword")?.as_str(),
                ),
            ],
        )
        .await?;
        let credit = callback
            .storage
            .iter()
            .find(|row| row.track.ends_with("/brain-head-entry"))
            .ok_or("entry track")?;
        let programme = entry
            .storage
            .iter()
            .find(|row| row.track.ends_with("/programme"))
            .ok_or("programme")?;
        let nether = rows
            .iter()
            .find(|row| row.quest == entry.quest && row.key.contains("/q115-feaster-netherworld-"))
            .ok_or("Netherworld")?;
        let prerequisite = nether.storage.first().ok_or("Brain Head credit")?;
        assert_eq!(value(&owner, &admitted, &prerequisite.track).await?, -1);
        {
            let mut runtime = owner.runtime.lock().await;
            let expected = runtime.read_actor_position(deps.actor).map_err(debug)?;
            let doors = crate::map::floor::BundleDoors(world.facts().doors());
            let proof = crate::map::floor::prepare_quest_callback_teleport_facing(
                &runtime,
                owner.movement_cells(),
                deps.actor,
                admitted.game_session_id,
                expected,
                local(Position {
                    x: trigger.x - 1,
                    ..trigger
                }),
                false,
                &doors,
                None,
            )
            .map_err(debug)?;
            runtime.commit_source_step(proof).map_err(debug)?;
        }
        step(&owner, &mut admitted, StepDirection::East).await?;
        assert_eq!(value(&owner, &admitted, &credit.track).await?, credit.set);
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .read_actor_position(deps.actor)
                .map_err(debug)?
                .position(),
            local(encounter.players[0].to)
        );
        let (boss, guards) = encounter.monsters.split_first().ok_or("Brain Head")?;
        assert!(!guards.is_empty());
        for monster in guards.iter().chain(std::iter::once(boss)) {
            assert_eq!(value(&owner, &admitted, &prerequisite.track).await?, -1);
            let target = guardian(&owner, monster.position)
                .await?
                .ok_or("live room monster")?;
            assert!(
                owner
                    .runtime
                    .lock()
                    .await
                    .matches_live_creature_identity(target, monster.creature.as_bytes())
            );
            let command = admitted.continuity.next_command_id;
            super::cwarlock_fixtures::kill(&owner, &admitted, target, &monster.creature, command)
                .await?;
            admitted.continuity.next_command_id =
                command.checked_add(1).ok_or("command exhaustion")?;
            assert_eq!(
                owner.drain_kill_rewards(admitted.game_session_id).await,
                crate::gameplay_transport::kill_reward::DrainOutcome::Drained
            );
        }
        assert_eq!(
            value(&owner, &admitted, &prerequisite.track).await?,
            prerequisite.minimum
        );
        assert_eq!(value(&owner, &admitted, &programme.track).await?, 6);
        let due = owner.owner_now().get() + u64::from(after_kill_ms) * 1000;
        super::cwarlock_fixtures::tick(&owner, due).await;
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .read_actor_position(deps.actor)
                .map_err(debug)?
                .position(),
            local(exit)
        );
        // Travel back to Norbert after the timed room exit.
        super::l6_native_signs_fixtures::relocate(
            &owner,
            deps.actor,
            admitted.game_session_id,
            start,
        )
        .await?;
        let chapter = nether
            .storage
            .iter()
            .find(|row| row.track.ends_with("/chapter"))
            .ok_or("Netherworld chapter")?;
        assert_eq!(value(&owner, &admitted, &chapter.track).await?, -1);
        let greeting = admitted.continuity.next_command_id;
        let mission = greeting.checked_add(1).ok_or("command exhaustion")?;
        let yes = mission.checked_add(1).ok_or("command exhaustion")?;
        super::grizzly_npc_fixtures::wire::talk(
            &mut owner,
            &mut admitted,
            npc,
            &[(greeting, "hi"), (mission, "mission"), (yes, "yes")],
        )
        .await?;
        assert_eq!(value(&owner, &admitted, &chapter.track).await?, 0);
        assert_eq!(value(&owner, &admitted, &programme.track).await?, 6);
        let outfits: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_account_appearance_unlock_receipts")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(outfits, 0);
        let completed:i64=sqlx::query_scalar("SELECT count(*) FROM game_character_quest_states WHERE quest_key=$1 AND completed_character_revision IS NOT NULL").bind(&entry.quest).fetch_one(&h.pool).await?;
        assert_eq!(completed, 0);
        eprintln!("Brain Head credit verified after Norbert hand-ins");
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
