//! Personal Stampede, including the native deaths and the Port Hope collector.
use super::fixture::{Harness, debug, id, run};
use super::m01c_stampede_entry_fixtures as trial;
use super::m39_bone_journey_fixtures::stage;
use super::qengine_kill_stories_fixtures::move_actor;
use super::qengine_rewards_fixtures::{talk, talk_outcome};
use super::quest_world_callbacks_fixtures::local;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_quests::quest::{
    authored_bindings::Trigger, loader::load_embedded_quest_state, world_callbacks::Position,
};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::{Ok as Accepted, Rejected};
use std::{sync::Arc, time::Instant};

#[test]
fn stampede_mini_world_change_full_journey() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    let start = Instant::now();
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "stampede",
        256 << 20,
        journey,
    )?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED stampede_mini_world_change_full_journey duration={:?}",
        start.elapsed()
    );
    Ok(())
}

async fn rewards(h: &Harness, quest: &str, achievement: &str) -> TestResult<(i64, i64)> {
    Ok(sqlx::query_as("SELECT (SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1), \
        (SELECT count(*) FROM game_character_quest_states WHERE quest_key=$2 AND completed_character_revision IS NOT NULL)")
        .bind(achievement).bind(quest).fetch_one(&h.pool).await?)
}

fn journey() -> TestResult {
    run(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "stampede_journey", false, false).await?;
        let result = play(&h).await;
        h.cleanup().await?;
        result
    })
}

async fn play(h: &Harness) -> TestResult {
    let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = Arc::new(loaded.catalogue().clone());
    let quest = catalogue
        .authored_bindings()
        .ok_or("bindings")?
        .quests
        .iter()
        .find(|q| q.quest == "oteryn:quest.stampede_mini_world_change")
        .ok_or("Stampede")?;
    let [entry, hunt, finish] = quest.stages.as_slice() else {
        return Err("Stampede stages".into());
    };
    let (
        Trigger::StepIn { callback },
        Trigger::Kill { counter },
        Trigger::NpcDialogue {
            callback: reward, ..
        },
    ) = (&entry.trigger, &hunt.trigger, &finish.trigger)
    else {
        return Err("Stampede order".into());
    };
    assert_eq!(callback.selector.position, Some(trial::SELECTOR));
    assert_eq!(counter.maximum, 5);
    assert!(
        finish.completes && reward.completes && reward.give.is_none() && reward.outfit.is_none()
    );
    let achievement = reward.achievement.as_deref().ok_or("achievement")?;
    assert_eq!(achievement, "oteryn:achievement/trail_of_the_ape_god");
    let keyword = reward.keywords.first().ok_or("keyword")?;
    let placement =
        super::npc_placement_fixtures::published(&reward.npc)?.ok_or("published Guide Tiko")?;
    let mut guide: Position = serde_json::from_value(placement["cell"].clone())?;
    guide.floor = -guide.floor;
    let beside = local(Position {
        x: guide.x + 1,
        ..guide
    });
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, activated_pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native generation")?;
    let world = trial::world(native)?;
    let cells = world
        .movement_cells(activated_pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let start = local(trial::start());
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        activated_pin.frame_binding().digest(),
        world.map_revision_digest(),
        (start.x, start.y, start.floor),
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
    deps.runtime
        .lock()
        .await
        .bind_attacker_lease(
            deps.actor,
            deps.admitted.game_session_id,
            current.current_character_lease(),
        )
        .map_err(debug)?;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
                .bind(id(42).as_slice()).bind(id(43).as_slice())
                .bind(generation.identity().server_artifact_digest().as_slice())
                .bind(generation.identity().client_artifact_digest().as_slice())
                .bind(activated_pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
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
    let mut admitted = deps.admitted;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence);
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
    owner.premium_coordinator = Some(&premium);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::clone(&catalogue));
    deps.initialize(&owner).await;
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    owner.admit_premium(id(40), admitted.game_session_id);
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    super::qd_world_fixtures::select_talk_capabilities(
        &owner,
        &mut admitted,
        &[3, 4, 6, 11, 15, 16, 18],
    )?;
    let npcs = super::classic_quests_fixtures::install_npcs(
        &owner,
        &admitted,
        &[&reward.npc],
        Some(&[guide]),
        |_| (0, 0),
    )
    .await?;
    let npc = npcs[0];
    let status = || rewards(h, &quest.quest, achievement);
    assert_eq!(status().await?, (0, 0));
    trial::exercise(&mut owner, &mut admitted, h).await?;
    assert_eq!(stage(h, &counter.gate).await?, Some(counter.gate_value));
    let targets =
        super::engworldchg_journals_fixtures::live_creatures(&owner, &counter.creature).await?;
    assert_eq!(targets.len(), usize::try_from(counter.maximum)?);
    let mut command = 100;
    for (index, target) in targets.into_iter().enumerate() {
        let kills = i64::try_from(index)? + 1;
        super::engworldchg_journals_fixtures::kill_actor(&owner, &admitted, target, command)
            .await?;
        command += 1;
        assert_eq!(stage(h, &counter.track).await?, Some(kills));
        let done = kills == counter.maximum;
        assert_eq!(
            stage(h, &counter.gate).await?,
            if done {
                counter.advance_gate_to
            } else {
                Some(counter.gate_value)
            }
        );
        assert_eq!(status().await?, (i64::from(done), 0));
        if kills == counter.maximum - 1 {
            // Travel to Port Hope one kill early, then return to the same live trial.
            move_actor(&owner, deps.actor, beside).await?;
            assert_eq!(
                talk(&mut owner, &mut admitted, npc, command, "hi").await?,
                Accepted
            );
            assert_eq!(
                talk(&mut owner, &mut admitted, npc, command + 1, keyword).await?,
                Rejected
            );
            assert_eq!(status().await?, (0, 0));
            command += 2;
            move_actor(&owner, deps.actor, local(trial::SELECTOR)).await?;
        }
    }
    move_actor(&owner, deps.actor, beside).await?;
    assert_eq!(
        talk(&mut owner, &mut admitted, npc, command, "hi").await?,
        Accepted
    );
    let outcome = talk_outcome(&mut owner, &mut admitted, npc, command + 1, keyword).await?;
    assert_eq!(outcome.disposition, Accepted);
    assert_eq!(
        super::npc_paid_travel_fixtures::line(&outcome),
        reward.reply.join(" ")
    );
    assert_eq!(status().await?, (1, 1));
    assert_eq!(
        talk(&mut owner, &mut admitted, npc, command + 2, keyword).await?,
        Rejected
    );
    assert_eq!(status().await?, (1, 1));
    assert_eq!(stage(h, &counter.gate).await?, Some(3));
    assert_eq!(stage(h, &counter.track).await?, Some(counter.maximum));
    Ok(())
}
