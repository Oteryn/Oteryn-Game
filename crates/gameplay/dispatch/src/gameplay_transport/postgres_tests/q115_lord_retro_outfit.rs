//! Lord Retro's live kill queue awards the existing Formal Dress entitlement.
use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{
    ChannelRuntimeV1, CharacterId, CharacterLease, CommandId, CommandRef, MovementLocalPosition,
    NodeId, OwnerDamageCommand,
};
use crate::gameplay_transport::kill_reward::{
    DrainOutcome, KillSink, TakeOutcome, record_creature_kill,
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;

const CREATURE: &str = "oteryn:creature.lord_retro";
const GRANT: &str = "oteryn:outfit.formal_dress/quest-grant/0";

#[test]
fn lord_retro_grants_base_to_each_damaging_player_once() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("q115-lord-retro", || {
        super::fixture::run(async |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "q115_lord_retro", false, false).await?;
            let result = exercise(&h).await;
            h.cleanup().await?;
            result
        })
    })
}

async fn exercise(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let evidence = super::house_transfer_fixtures::RecoverySource::start(h).await?;
    let peer = super::boss_rewards_fixtures::privacy::admit_gameplay_peer(h, &evidence.evidence, 1)
        .await?;
    let spectator =
        super::boss_rewards_fixtures::privacy::admit_gameplay_peer(h, &evidence.evidence, 2)
            .await?;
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
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let candidate = crate::content::bosses::activity_template::captured_boss_levers()
        .map_err(debug)?
        .into_iter()
        .find(|row| row.creature_key.as_deref() == Some(CREATURE))
        .ok_or("Lord Retro lever")?;
    let [x, y, z] = candidate.boss_position.ok_or("Lord Retro spawn")?;
    let at = MovementLocalPosition {
        x,
        y,
        floor: -(i16::try_from(z)?),
    };
    let pin = crate::foundation::ChannelContentPin::from_activation(
        deps.admitted.world_id,
        activated.activation_sequence(),
        active.identity().server_artifact_digest(),
        active.identity().client_artifact_digest(),
        activated.frame_binding().digest(),
        [4; 32],
        (x, y, at.floor),
    );
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(pin.server_artifact_digest().as_slice()).bind(pin.client_artifact_digest().as_slice())
        .bind(pin.frame_binding_digest().as_slice()).execute(&h.pool).await?;
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        8,
        pin,
    )
    .map_err(debug)?;
    runtime.use_classic_creature_deaths().map_err(debug)?;
    native
        .install_companion_policies(&mut runtime)
        .map_err(debug)?;
    let session = deps.admitted.game_session_id;
    let sessions = [session, peer, spectator];
    let mut players = Vec::new();
    for (offset, player) in sessions.into_iter().enumerate() {
        let reservation = runtime.reserve_fresh_session(player).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(
                actor,
                MovementLocalPosition {
                    x: at.x + i32::try_from(offset)? + 1,
                    ..at
                },
            )
            .map_err(debug)?;
        players.push(actor);
    }
    deps.actor = players[0];
    deps.admitted.runtime_actor = Some(players[0]);
    deps.runtime = tokio::sync::Mutex::new(runtime);
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    let mut recipients = Vec::new();
    let mut primary_lease = None;
    for (player, actor) in sessions.into_iter().zip(players.iter().copied()) {
        let fence = owner
            .current_quest_fence(player)
            .await
            .map_err(debug)?
            .ok_or("player fence")?;
        let lease = CharacterLease::new(
            CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
            fence.character_lease_generation,
        )
        .map_err(debug)?;
        owner
            .runtime
            .lock()
            .await
            .bind_attacker_lease(actor, player, lease)
            .map_err(debug)?;
        if player == session {
            primary_lease = Some(lease);
        }
        if player != spectator {
            recipients.push(fence.character_id);
        }
    }
    let primary_lease = primary_lease.ok_or("primary lease")?;
    let queue = owner.states.attack.lock().await.kills().clone();
    // A missing ordinary loot binding must still queue the native outfit callback.
    let rewards = crate::content::creature_reward::CreatureRewardTable::default();
    let observed = owner.owner_now();
    let now = observed.get() / 1000;
    {
        let mut runtime = owner.runtime.lock().await;
        let health = runtime
            .companion_policy(CREATURE)
            .map_err(debug)?
            .maximum_health;
        let target = runtime
            .admit_encounter_actor(CREATURE, health, at)
            .map_err(debug)?;
        runtime
            .install_creature_policy(target, CREATURE)
            .map_err(debug)?;
        for (actor, player, damage) in [(players[1], peer, 1), (players[0], session, health - 1)] {
            runtime
                .borrow_exact_actor_commit_at(now)
                .commit_damage_for_bound_attacker(
                    target,
                    actor,
                    CommandRef::new(player, CommandId::new(10).map_err(debug)?),
                    0,
                    OwnerDamageCommand {
                        target: CREATURE.as_bytes(),
                        occurrence: player.as_bytes(),
                        binding: b"q115-lord-retro",
                        damage,
                    },
                )
                .map_err(debug)?;
        }
        record_creature_kill(
            &mut runtime,
            KillSink {
                prey: None,
                activity: &[],
                queue: &queue,
                rewards: &rewards,
                charms: None,
            },
            target,
            crate::combat::CapturedRewardPrincipal {
                character: primary_lease.character_id(),
                lease_generation: primary_lease.generation(),
                actor: players[0],
                session,
            },
            now,
            Some(observed),
        );
    }
    let TakeOutcome::Taken(captured) = queue.take(session, primary_lease.generation()) else {
        return Err("Lord Retro's death did not enter kill settlement".into());
    };
    let replay = captured.entry().ok_or("captured death")?.clone();
    captured.requeue();
    assert_eq!(
        owner.drain_kill_rewards(session).await,
        DrainOutcome::Drained
    );
    let mut expected: Vec<_> = recipients.iter().map(|id| id.as_bytes().to_vec()).collect();
    expected.sort();
    assert_eq!(receipt_characters(h).await?, expected);
    // Reprocessing the same captured death goes through the same queue and writer.
    assert_eq!(
        queue.append(replay),
        crate::gameplay_transport::kill_reward::AppendOutcome::Queued
    );
    assert_eq!(
        owner.drain_kill_rewards(session).await,
        DrainOutcome::Drained
    );
    assert_eq!(receipt_characters(h).await?, expected);
    Ok(())
}

async fn receipt_characters(h: &Harness) -> TestResult<Vec<Vec<u8>>> {
    Ok(sqlx::query_scalar(
        "SELECT uuid_send(granting_character_id) FROM game_account_appearance_unlock_receipts
         WHERE unlock_key=$1 AND source_kind='quest' ORDER BY granting_character_id",
    )
    .bind(GRANT)
    .fetch_all(&h.pool)
    .await?)
}
