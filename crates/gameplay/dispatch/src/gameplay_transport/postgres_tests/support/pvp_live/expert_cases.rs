//! Command 103 through the actual admitted serving loop, fenced SQL facts and combat owners.

use super::*;

use crate::foundation::ExactActorRef;

use attack::AttackIntentDisposition::{Ok as Accepted, Rejected};

use oteryn_protocol_oteryn::pvp_expert::{
    COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT, ExpertFightModes, ExpertMode,
    decode_expert_fight_modes, encode_expert_fight_modes,
};

pub(super) const MODE_DELTA_TIMEOUT: Duration = Duration::from_secs(30);
pub(super) const SWING_TIMEOUT: Duration = Duration::from_secs(45);

fn modes(expert: ExpertMode) -> ExpertFightModes {
    ExpertFightModes {
        modes: attack::FightModes {
            secure: false,
            ..attack::FightModes::DEFAULT
        },
        expert,
    }
}

async fn set(client: &mut LiveClient, id: u64, state: ExpertFightModes) -> TestResult {
    let result = command(
        client,
        id,
        COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT,
        &encode_expert_fight_modes(&state),
    )
    .await?;
    assert_eq!(
        attack::decode_attack_intent_result(&result).map_err(debug)?,
        Accepted
    );
    Ok(())
}

pub(super) async fn context_retry(
    client: &mut LiveClient,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    pool: &sqlx::PgPool,
    actor: ExactActorRef,
    session: GameSessionId,
) -> TestResult {
    use oteryn_protocol_oteryn::refusal_detail::split_command_refusal_detail;

    // The native fixture does not negotiate Command Refusal Detail.
    async fn assert_refusal(
        client: &mut LiveClient,
        id: u64,
        expert: ExpertMode,
        expected_base: &[u8],
    ) -> TestResult {
        let result = command_observing(
            client,
            id,
            COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT,
            &encode_expert_fight_modes(&modes(expert)),
            |frame| {
                if frame.message_type() == MessageType::CommandResult {
                    let result = decode_command_result(frame.payload()).map_err(debug)?;
                    assert_eq!(result.status, CommandStatus::Rejected);
                }
                Ok(())
            },
        )
        .await?;
        assert_eq!(
            split_command_refusal_detail(&result).map_err(debug)?,
            (expected_base, None),
        );
        Ok(())
    }

    let holder = crate::gameplay_transport::fixture_checkout(
        owner.root.checkout_background_semantic_pass(),
    )
    .map_err(debug)?;
    assert_refusal(
        client,
        1,
        ExpertMode::RedFist,
        &attack::encode_attack_intent_result(Rejected),
    )
    .await?;
    drop(holder);
    assert_eq!(
        owner.states.attack.lock().await.expert_modes(actor, session),
        ExpertFightModes::default()
    );

    set(client, 2, modes(ExpertMode::RedFist)).await?;
    delta(client, modes(ExpertMode::RedFist)).await?;

    // Block the policy read independently of the holder queue.
    let mut blocker = pool.begin().await?;
    sqlx::query("LOCK TABLE game_spell_field_world_policies IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *blocker)
        .await?;
    assert_refusal(client, 3, ExpertMode::WhiteHand, &[]).await?;
    blocker.rollback().await?;
    assert_eq!(
        owner.states.attack.lock().await.expert_modes(actor, session),
        modes(ExpertMode::RedFist)
    );
    set(client, 4, modes(ExpertMode::WhiteHand)).await?;
    delta(client, modes(ExpertMode::WhiteHand)).await?;

    let (target, target_session) = {
        let mut runtime = owner.runtime.lock().await;
        let peers = runtime
            .visible_entities()
            .players
            .into_iter()
            .filter(|peer| peer.actor != actor)
            .collect::<Vec<_>>();
        let [peer] = peers.as_slice() else {
            return Err("expert holder case requires exactly one visible PvP peer".into());
        };
        let (target_session, _) = runtime.present_player_lease(peer.actor).map_err(debug)?;
        // Keep the visible target outside melee reach. This case checks target
        // admission and the fixture still asserts zero harm receipts.
        let before = runtime.read_actor_position(peer.actor).map_err(debug)?;
        runtime
            .borrow_movement_position()
            .commit_cardinal(
                before,
                MovementLocalPosition {
                    x: peer.position.x.checked_sub(1).ok_or("PvP peer west tile")?,
                    ..peer.position
                },
            )
            .map_err(debug)?;
        (
            EntityRef {
                identity: peer.actor.placement_identity(),
                generation: peer.generation,
            },
            target_session,
        )
    };
    client
        .wait_for(wait_for_login_protection_to_expire(pool, session))
        .await?;
    client
        .wait_for(wait_for_login_protection_to_expire(pool, target_session))
        .await?;
    let red_fist = modes(ExpertMode::RedFist);
    accepted_after_holder_handoff(
        client,
        owner,
        5,
        COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT,
        &encode_expert_fight_modes(&red_fist),
    )
    .await?;
    delta(client, red_fist).await?;
    let target_intent = attack::encode_attack_target_intent(Some(&target)).map_err(debug)?;
    assert_eq!(
        owner
            .observe_actor_combat_state(actor, session)
            .await
            .ok_or("expert holder case omitted combat state")?
            .target,
        None,
    );

    accepted_after_holder_handoff(
        client,
        owner,
        6,
        attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
        &target_intent,
    )
    .await?;
    assert_eq!(
        owner
            .observe_actor_combat_state(actor, session)
            .await
            .ok_or("expert holder case omitted combat state")?
            .target,
        Some(target),
    );
    Ok(())
}

async fn accepted_after_holder_handoff(
    client: &mut LiveClient,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    id: u64,
    kind: u32,
    payload: &[u8],
) -> TestResult {
    let root = owner.root;
    root.maintain_ready_once().await?;
    root.await_ready().await?;
    let held =
        crate::gameplay_transport::fixture_checkout(root.checkout_background_semantic_pass())
            .map_err(debug)?;
    assert!(
        !root.has_ready_demand(),
        "holder already has pending demand"
    );
    let released = async {
        tokio::time::timeout(Duration::from_secs(2), async {
            while !root.has_ready_demand() {
                tokio::task::yield_now().await;
            }
        })
        .await?;
        if kind == attack::COMMAND_TYPE_ATTACK_TARGET_INTENT {
            assert!(
                owner.runtime.try_lock().is_ok(),
                "target selection must release the runtime while queued"
            );
        }
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    let command = command_observing(client, id, kind, payload, |frame| {
        if frame.message_type() == MessageType::CommandResult {
            let result = decode_command_result(frame.payload()).map_err(debug)?;
            assert_eq!(
                result.status,
                CommandStatus::Accepted,
                "command {id} of type {kind} returned {:?}",
                result.payload,
            );
        }
        Ok(())
    });
    let (result, released) = join_two(command, released).await;
    released?;
    assert_eq!(
        attack::decode_attack_intent_result(&result?).map_err(debug)?,
        Accepted,
    );
    Ok(())
}

async fn delta(client: &mut LiveClient, expected: ExpertFightModes) -> TestResult {
    // CommandResult precedes the domain 52 refresh. A contended observation
    // can be skipped here and published by a later combat turn.
    tokio::time::timeout(MODE_DELTA_TIMEOUT, async {
        loop {
            let f = client.read_frame().await?;
            let env = decode_wire_envelope(&f).map_err(debug)?;
            if env.message_type() == MessageType::LivenessProbe {
                ack(client, env.payload()).await?;
            }
            if env.message_type() == MessageType::StateDelta {
                let d = oteryn_protocol_oteryn::decode_state_delta(env.payload()).map_err(debug)?;
                if d.domain_id == 52 {
                    assert_eq!(d.new_revision, d.base_revision + 1);
                    assert_eq!(
                        decode_expert_fight_modes(d.payload).map_err(debug)?,
                        expected
                    );
                    return Ok::<_, Box<dyn std::error::Error>>(());
                }
            }
        }
    })
    .await
    .map_err(|_| format!("expert fight-mode delta did not publish {expected:?}"))?
}

async fn target(
    client: &mut LiveClient,
    id: u64,
    entity: Option<&EntityRef>,
    expected: attack::AttackIntentDisposition,
) -> TestResult {
    let result = command(
        client,
        id,
        attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
        &attack::encode_attack_target_intent(entity).map_err(debug)?,
    )
    .await?;
    assert_eq!(
        attack::decode_attack_intent_result(&result).map_err(debug)?,
        expected
    );
    Ok(())
}

async fn join_party(pool: &sqlx::PgPool) -> TestResult {
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_parties(party_id,world_id,leader_character_id,revision,next_seq) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,3)")
        .bind(id(80).as_slice()).bind(id(42).as_slice()).bind(id(41).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_party_members(character_id,party_id,seq,presence_state,presence_channel_id) VALUES(encode($1,'hex')::uuid,encode($3,'hex')::uuid,1,1,encode($4,'hex')::uuid),(encode($2,'hex')::uuid,encode($3,'hex')::uuid,2,1,encode($4,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(101).as_slice()).bind(id(80).as_slice()).bind(id(43).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn leave_party(pool: &sqlx::PgPool) -> TestResult {
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM game_party_members")
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM game_parties")
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

async fn summon_protection(
    client: &mut LiveClient,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    pool: &sqlx::PgPool,
    victim: ExactActorRef,
) -> TestResult {
    use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;

    join_party(pool).await?;
    wait_live(client, Duration::from_millis(10_100)).await?;
    set(client, 1, modes(ExpertMode::RedFist)).await?;
    delta(client, modes(ExpertMode::RedFist)).await?;
    let victim_session = GameSessionId::decode(&id(110)).map_err(debug)?;
    let (summon, at, health) = {
        let mut runtime = owner.runtime.lock().await;
        owner.active_generation
            .and_then(|generation| generation.native_gameplay())
            .ok_or("native generation")?
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        let mut at = runtime.read_actor_position(victim).map_err(debug)?.position();
        at.y += 1;
        let prepared = runtime
            .prepare_companion_spawn(
                victim, victim_session, "oteryn:creature.cyclops", at, None, None, 1, 0, true,
            )
            .map_err(debug)?;
        let summon = runtime.install_companion_spawn(prepared).map_err(debug)?;
        let health = runtime.companion_snapshot(summon).map_err(debug)?.health;
        (summon, at, health)
    };

    let spell = (1..=owner.spells.source_len())
        .find_map(|i| {
            std::num::NonZeroU32::new(u32::try_from(i).ok()?).filter(|index| {
                owner.spells.source_indexed(*index).is_some_and(|(s, active)| {
                    active && s.key == "candidate:spell/flame_strike"
                })
            })
        })
        .ok_or("flame strike")?;
    let cast = actor_spell::SpellCastIntent {
        spell,
        target: actor_spell::SpellTarget::Position(actor_spell::SpellTargetPosition {
            x: at.x,
            y: at.y,
            floor: at.floor.abs(),
        }),
        aim_at_target: true,
    };
    // The protected summon leaves no target, and a caster that has not turned yet has no front
    // tile to fall back to: `TargetRequired` (`ordinary_combat::lower`).
    for (command_id, expected) in [
        (2, actor_spell::SpellCastDisposition::TargetRequired),
        (3, actor_spell::SpellCastDisposition::Cast),
    ] {
        if command_id == 3 {
            leave_party(pool).await?;
        }
        let result = command(
            client,
            command_id,
            actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
            &actor_spell::encode_spell_cast_intent(&cast),
        )
        .await?;
        assert_eq!(actor_spell::decode_spell_cast_result(&result).map_err(debug)?, expected);
        let after = owner.runtime.lock().await.companion_snapshot(summon).map_err(debug)?.health;
        if expected == actor_spell::SpellCastDisposition::TargetRequired {
            assert_eq!(after, health);
        } else {
            assert!(after < health, "the unrelated summon takes damage");
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn drive(
    client: &mut LiveClient,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    pool: &sqlx::PgPool,
    actor: ExactActorRef,
    victim: ExactActorRef,
    session: GameSessionId,
    entity: EntityRef,
    scenario: i16,
) -> TestResult {
    if scenario == 28 {
        return summon_protection(client, owner, pool, victim).await;
    }
    if scenario == 27 {
        join_party(pool).await?;
        wait_live(client, Duration::from_millis(10_100)).await?;
        set(client, 1, modes(ExpertMode::RedFist)).await?;
        delta(client, modes(ExpertMode::RedFist)).await?;
        target(client, 2, Some(&entity), Rejected).await?;
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_character_pvp_harm")
                .fetch_one(pool)
                .await?,
            0
        );
        super::super::fixture::pvp_source_death_fixture::seed_root(pool, 41, 60, 42).await?;
        let enemy = {
            let mut runtime = owner.runtime.lock().await;
            let reservation = runtime
                .reserve_fresh_session(GameSessionId::decode(&id(112)).map_err(debug)?)
                .map_err(debug)?;
            let enemy = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime.initialize_first_entry_position(enemy).map_err(debug)?;
            enemy
        };
        let before_friendly_hit = health(owner, victim).await?;
        for (character, player, command_id, expected) in [
            (41, actor, 3, Rejected),
            (101, victim, 4, Accepted),
        ] {
            sqlx::query(
                "INSERT INTO game_character_pvp_aggression
                 (attacker,target,until_at,scope_generation,attacker_placement,target_placement)
                 VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,
                        clock_timestamp()+interval '60 seconds',1,$3,$4)",
            )
            .bind(id(character).as_slice())
            .bind(id(60).as_slice())
            .bind(player.placement_identity().as_slice())
            .bind(enemy.placement_identity().as_slice())
            .execute(pool)
            .await?;
            target(client, command_id, Some(&entity), expected).await?;
        }
        tokio::time::timeout(Duration::from_secs(5), async {
            while health(owner, victim).await? >= before_friendly_hit {
                wait_live(client, Duration::from_millis(25)).await?;
            }
            Ok::<_, Box<dyn std::error::Error>>(())
        })
        .await
        .map_err(|_| "shared-enemy friendly fire did not damage the party member")??;
        assert!(
            !crate::gameplay_transport::pvp_live::pz_blocked(
                &*owner.states.spell_states.lock().await,
                actor,
                session,
                oteryn_simulation_determinism::SemanticTimeMicros::from_micros(0),
            ),
            "a friendly-fire hit must not install a fresh runtime PZ block"
        );
        target(client, 5, None, Accepted).await?;
        sqlx::query("UPDATE game_character_pvp_aggression SET until_at=clock_timestamp()")
            .execute(pool)
            .await?;
        target(client, 6, Some(&entity), Rejected).await?;
        let before = health(owner, victim).await?;
        // Counterfactual: the same real attack against a non-member is unjustified.
        leave_party(pool).await?;
        target(client, 7, Some(&entity), Accepted).await?;
        wait_live(client, Duration::from_secs(3)).await?;
        target(client, 8, None, Accepted).await?;
        assert!(health(owner, victim).await? < before);
        let (harm,ledger):(i64,i64)=sqlx::query_as("SELECT (SELECT sum(damage)::bigint FROM game_character_pvp_harm),(SELECT sum((b->>'damage')::bigint)::bigint FROM game_character_pvp_ledger l CROSS JOIN LATERAL jsonb_array_elements(l.buckets) b)").fetch_one(pool).await?;
        assert!(harm > 0);
        assert_eq!(
            harm, ledger,
            "the existing ledger counts each actual hit once"
        );
        assert!(
            sqlx::query_scalar::<_, bool>(
                "SELECT bool_and(unjustified = (command_id = 7))
                     AND bool_or(command_id = 4) AND bool_or(command_id = 7)
                 FROM game_character_pvp_harm"
            )
            .fetch_one(pool)
            .await?
        );
        return Ok(());
    }
    if scenario == 14 {
        // Constraint fixture only; the companion party-skull case joins through real commands.
        let mut tx = pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO game_parties(party_id,world_id,leader_character_id,revision,next_seq) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,3)")
            .bind(id(80).as_slice()).bind(id(42).as_slice()).bind(id(41).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_party_members(character_id,party_id,seq,presence_state,presence_channel_id) VALUES(encode($1,'hex')::uuid,encode($3,'hex')::uuid,1,1,encode($4,'hex')::uuid),(encode($2,'hex')::uuid,encode($3,'hex')::uuid,2,1,encode($4,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(id(101).as_slice()).bind(id(80).as_slice()).bind(id(43).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
        set(client, 1, modes(ExpertMode::RedFist)).await?;
        delta(client, modes(ExpertMode::RedFist)).await?;
        target(client, 2, Some(&entity), Rejected).await?;
        let before = health(owner, victim).await?;
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_character_pvp_harm")
                .fetch_one(pool)
                .await?,
            0
        );
        // Counterfactual: the same real attack against a non-member is unjustified.
        let mut tx = pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM game_party_members")
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM game_parties")
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        target(client, 3, Some(&entity), Accepted).await?;
        // Selection holds the target. A later combat turn lands the swing.
        tokio::time::timeout(HELD_ATTACK_RECEIPT_TIMEOUT, async {
            while health(owner, victim).await? >= before {
                wait_live(client, Duration::from_millis(25)).await?;
            }
            Ok::<_, Box<dyn std::error::Error>>(())
        })
        .await
        .map_err(|_| "counterfactual attack did not damage the non-member")??;
        target(client, 4, None, Accepted).await?;
        assert!(health(owner, victim).await? < before);
        let (harm,ledger):(i64,i64)=sqlx::query_as("SELECT (SELECT sum(damage)::bigint FROM game_character_pvp_harm),(SELECT sum((b->>'damage')::bigint)::bigint FROM game_character_pvp_ledger l CROSS JOIN LATERAL jsonb_array_elements(l.buckets) b)").fetch_one(pool).await?;
        assert!(harm > 0);
        assert_eq!(
            harm, ledger,
            "the existing ledger counts each actual hit once"
        );
        assert!(
            sqlx::query_scalar::<_, bool>(
                "SELECT bool_and(unjustified) FROM game_character_pvp_harm"
            )
            .fetch_one(pool)
            .await?
        );
        return Ok(());
    }
    if scenario == 9 {
        let result = command(
            client,
            1,
            COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT,
            &encode_expert_fight_modes(&modes(ExpertMode::RedFist)),
        )
        .await?;
        assert!(result.is_empty());
        assert_eq!(
            owner
                .states
                .attack
                .lock()
                .await
                .expert_modes(actor, session),
            ExpertFightModes::default()
        );
        // A legacy fight-mode command must not enable expert state emission.
        command(
            client,
            2,
            attack::COMMAND_TYPE_FIGHT_MODES_INTENT,
            &attack::encode_fight_modes_intent(&modes(ExpertMode::Dove).modes),
        )
        .await?;
        let until = tokio::time::Instant::now() + Duration::from_millis(500);
        while let Ok(frame) =
            tokio::time::timeout_at(until, client.read_frame()).await
        {
            let frame = frame?;
            let env = decode_wire_envelope(&frame).map_err(debug)?;
            if env.message_type() == MessageType::StateDelta {
                assert_ne!(
                    oteryn_protocol_oteryn::decode_state_delta(env.payload())
                        .map_err(debug)?
                        .domain_id,
                    52
                );
            }
        }
        return Ok(());
    }
    if scenario == 8 || scenario == 12 {
        let mut requested = modes(ExpertMode::WhiteHand);
        requested.modes.fight_mode = attack::FightMode::Defensive;
        set(client, 1, requested).await?;
        let expected = ExpertFightModes {
            expert: if scenario == 8 {
                ExpertMode::RedFist
            } else {
                ExpertMode::Dove
            },
            ..requested
        };
        delta(client, expected).await?;
        assert_eq!(
            owner
                .states
                .attack
                .lock()
                .await
                .expert_modes(actor, session),
            expected
        );
        if scenario == 12 {
            target(client, 2, Some(&entity), Rejected).await?;
        }
        return Ok(());
    }
    if scenario == 10 {
        set(client, 1, modes(ExpertMode::RedFist)).await?;
        delta(client, modes(ExpertMode::RedFist)).await?;
        sqlx::query("INSERT INTO game_character_pvp_state(character_id,world_id,skull,skull_until) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,2,clock_timestamp()+interval '1 day') ON CONFLICT(character_id) DO UPDATE SET skull=2,skull_until=EXCLUDED.skull_until,revision=game_character_pvp_state.revision+1")
            .bind(id(41).as_slice()).bind(id(42).as_slice()).execute(pool).await?;
        delta(client, modes(ExpertMode::Dove)).await?;
        let result = command(
            client,
            2,
            COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT,
            &encode_expert_fight_modes(&modes(ExpertMode::RedFist)),
        ).await?;
        use oteryn_protocol_oteryn::refusal_detail::{
            RefusalDetail, split_command_refusal_detail,
        };
        let (legacy, detail) = split_command_refusal_detail(&result).map_err(debug)?;
        assert_eq!(detail, Some(RefusalDetail::BlackSkullModeRestricted));
        assert_eq!(attack::decode_attack_intent_result(legacy), Ok(Rejected));
        let replay = command(
            client,
            2,
            COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT,
            &encode_expert_fight_modes(&modes(ExpertMode::RedFist)),
        )
        .await?;
        assert_eq!(replay, result);

        // Black skull and in-fight blocks do not prevent a peaceful mode switch.
        set(client, 3, modes(ExpertMode::WhiteHand)).await?;
        delta(client, modes(ExpertMode::WhiteHand)).await?;
        assert_eq!(
            owner
                .expert_fight_modes(
                    actor,
                    GameSessionId::decode(&id(111)).map_err(debug)?,
                    4,
                    modes(ExpertMode::YellowHand)
                )
                .await.map_err(debug)?,
            Rejected
        );
        assert_eq!(
            owner
                .states
                .attack
                .lock()
                .await
                .expert_modes(actor, session)
                .expert,
            ExpertMode::WhiteHand
        );
        // A new logical session has its own default, even with the same actor address.
        assert_eq!(
            owner
                .states
                .attack
                .lock()
                .await
                .expert_modes(actor, GameSessionId::decode(&id(111)).map_err(debug)?),
            ExpertFightModes::default()
        );
        return Ok(());
    }
    if scenario == 13 {
        super::super::fixture::pvp_source_death_fixture::seed_root(pool, 41, 60, 42).await?;
        let ally = {
            let mut runtime = owner.runtime.lock().await;
            let reservation = runtime
                .reserve_fresh_session(GameSessionId::decode(&id(112)).map_err(debug)?)
                .map_err(debug)?;
            let ally = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime
                .initialize_first_entry_position(ally)
                .map_err(debug)?;
            ally
        };
        let mut tx = pool.begin().await?;
        // Seed a prior admitted combat situation; all decisions below use the wire dispatcher.
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO game_parties(party_id,world_id,leader_character_id,revision,next_seq) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,3)")
            .bind(id(80).as_slice()).bind(id(42).as_slice()).bind(id(41).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_party_members(character_id,party_id,seq,presence_state,presence_channel_id) VALUES(encode($1,'hex')::uuid,encode($3,'hex')::uuid,1,1,encode($4,'hex')::uuid),(encode($2,'hex')::uuid,encode($3,'hex')::uuid,2,1,encode($4,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(id(60).as_slice()).bind(id(80).as_slice()).bind(id(43).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_character_pvp_aggression(attacker,target,until_at,scope_generation,attacker_placement,target_placement) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,clock_timestamp()+interval '60 seconds',1,$3,$4)")
            .bind(id(101).as_slice()).bind(id(60).as_slice()).bind(victim.placement_identity().as_slice()).bind(ally.placement_identity().as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
        wait_live(client, Duration::from_millis(10_100)).await?;
        set(client, 1, modes(ExpertMode::Dove)).await?;
        delta(client, modes(ExpertMode::Dove)).await?;
        let before = health(owner, victim).await?;
        target(client, 2, Some(&entity), Rejected).await?;
        assert_eq!(health(owner, victim).await?, before);
        set(client, 3, modes(ExpertMode::WhiteHand)).await?;
        delta(client, modes(ExpertMode::WhiteHand)).await?;
        target(client, 4, Some(&entity), Accepted).await?;
        wait_live(client, Duration::from_secs(3)).await?;
        assert!(health(owner, victim).await? < before);
        target(client, 5, None, Accepted).await?;
        let mut tx = pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM game_party_members")
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM game_parties")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO game_guilds(guild_id,world_id,name,state,formation_deadline,revision,created_at) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Expert Guild',2,9999999999,1,1)")
            .bind(id(81).as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_guild_ranks(guild_id,level,name) VALUES(encode($1,'hex')::uuid,1,'Leader'),(encode($1,'hex')::uuid,3,'Member')").bind(id(81).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_guild_members(character_id,guild_id,rank_level,joined_at) VALUES(encode($1,'hex')::uuid,encode($3,'hex')::uuid,1,1),(encode($2,'hex')::uuid,encode($3,'hex')::uuid,3,1)")
            .bind(id(41).as_slice()).bind(id(60).as_slice()).bind(id(81).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
        target(client, 6, Some(&entity), Accepted).await?;
        target(client, 7, None, Accepted).await?;
        // Stale placement cannot carry a protected group's aggression into a new incarnation.
        sqlx::query("UPDATE game_character_pvp_aggression SET target_placement=$1")
            .bind(id(113).as_slice())
            .execute(pool)
            .await?;
        target(client, 8, Some(&entity), Rejected).await?;
        // A direct aggressor remains attackable in Dove, independently of group membership.
        sqlx::query("INSERT INTO game_character_pvp_aggression(attacker,target,until_at,scope_generation,attacker_placement,target_placement) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,clock_timestamp()+interval '60 seconds',1,$3,$4)")
            .bind(id(101).as_slice()).bind(id(41).as_slice()).bind(victim.placement_identity().as_slice()).bind(actor.placement_identity().as_slice()).execute(pool).await?;
        set(client, 9, modes(ExpertMode::Dove)).await?;
        delta(client, modes(ExpertMode::Dove)).await?;
        target(client, 10, Some(&entity), Accepted).await?;
        target(client, 11, None, Accepted).await?;
        return Ok(());
    }
    if matches!(scenario, 11 | 15) {
        let mut tx = pool.begin().await?;
        // Fixture-only custody; the real ranged owner performs every shot and payment.
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        let ammo = if scenario == 15 { 3448 } else { 3447 };
        for (seed, item, count, slot) in [(70, 3350, 1, 6_i16), (71, ammo, 100, 10)] {
            sqlx::raw_sql(sqlx::AssertSqlSafe(
                crate::durability::item_fee_burn::test_support::item(
                    seed,
                    &format!("oteryn:item.tibia.i{item}"),
                    "definition-r1",
                    count,
                ),
            ))
            .execute(&mut *tx)
            .await?;
            sqlx::query("INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid,encode($4,'hex')::uuid)")
                .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(slot).bind(id(seed).as_slice()).execute(&mut *tx).await?;
        }
        tx.commit().await?;
    }
    if scenario == 15 {
        set(client, 1, modes(ExpertMode::RedFist)).await?;
        delta(client, modes(ExpertMode::RedFist)).await?;
        let before = health(owner, victim).await?;
        melee_fault(
            client, owner, 2, &attack::encode_attack_target_intent(Some(&entity)).map_err(debug)?,
            crate::gameplay_transport::pvp_live::faults::Point::AfterCommit,
        ).await?;
        target(client, 3, None, Accepted).await?;
        let after = health(owner, victim).await?;
        assert!(after > 0 && after < before, "surviving player was hit");
        return Ok(());
    }
    // Malformed command is refused by dispatch without modifying authoritative modes.
    let result = command(client, 1, COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT, &[8, 1]).await?;
    assert!(result.is_empty());
    assert_eq!(
        owner
            .states
            .attack
            .lock()
            .await
            .expert_modes(actor, session),
        ExpertFightModes::default()
    );
    client
        .wait_for(wait_for_login_protection_to_expire(pool, session))
        .await?;
    let before = health(owner, victim).await?;
    let mut next = 2;
    for expert in [
        ExpertMode::Dove,
        ExpertMode::WhiteHand,
        ExpertMode::YellowHand,
    ] {
        set(client, next, modes(expert)).await?;
        delta(client, modes(expert)).await?;
        next += 1;
        target(client, next, Some(&entity), Rejected).await?;
        next += 1;
    }
    assert_eq!(health(owner, victim).await?, before);
    let harms: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_pvp_harm")
        .fetch_one(pool)
        .await?;
    assert_eq!(harms, 0);
    if scenario == 7 {
        let spell = (1..=owner.spells.source_len())
            .find_map(|i| {
                std::num::NonZeroU32::new(u32::try_from(i).ok()?).filter(|index| {
                    owner
                        .spells
                        .source_indexed(*index)
                        .is_some_and(|(s, active)| {
                            active && s.key == "candidate:spell/flame_strike"
                        })
                })
            })
            .ok_or("flame strike")?;
        let cast = actor_spell::SpellCastIntent {
            spell,
            target: actor_spell::SpellTarget::Position(actor_spell::SpellTargetPosition {
                x: 1,
                y: 11,
                floor: 7,
            }),
            aim_at_target: true,
        };
        let result = command(
            client,
            next,
            actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
            &actor_spell::encode_spell_cast_intent(&cast),
        )
        .await?;
        assert_eq!(
            actor_spell::decode_spell_cast_result(&result).map_err(debug)?,
            // The ordinary spell owner removes illegal players before its target preview; a
            // caster that has not turned has no front tile left to strike.
            actor_spell::SpellCastDisposition::TargetRequired
        );
        assert_eq!(health(owner, victim).await?, before);
        let harms: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_pvp_harm")
            .fetch_one(pool)
            .await?;
        assert_eq!(harms, 0);
        next += 1;
        set(client, next, modes(ExpertMode::RedFist)).await?;
        delta(client, modes(ExpertMode::RedFist)).await?;
        next += 1;
        let result = command(
            client,
            next,
            actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
            &actor_spell::encode_spell_cast_intent(&cast),
        )
        .await?;
        assert_eq!(
            actor_spell::decode_spell_cast_result(&result).map_err(debug)?,
            actor_spell::SpellCastDisposition::Cast
        );
        assert!(
            health(owner, victim).await? < before,
            "chosen Red Fist reaches the spell checker"
        );
        next += 1;
    } else {
        set(client, next, modes(ExpertMode::RedFist)).await?;
        delta(client, modes(ExpertMode::RedFist)).await?;
        next += 1;
    }
    let before = health(owner, victim).await?;
    target(client, next, Some(&entity), Accepted).await?;
    next += 1;
    // Target acceptance precedes the swing. Keep answering probes while the
    // server cadence retries any busy durability reads needed to land it.
    client
        .wait_for(async {
            tokio::time::timeout(SWING_TIMEOUT, async {
                while health(owner, victim).await? >= before {
                    tokio::time::sleep(READINESS_POLL).await;
                }
                Ok(())
            })
            .await
            .map_err(|_| "timed out waiting for the Red Fist swing to damage the victim")?
        })
        .await?;
    assert!(
        health(owner, victim).await? < before,
        "chosen Red Fist reaches the swing checker"
    );
    target(client, next, None, Accepted).await?;
    next += 1;
    // The character is already in combat; a peaceful switch still succeeds.
    set(client, next, modes(ExpertMode::Dove)).await?;
    delta(client, modes(ExpertMode::Dove)).await?;
    next += 1;
    target(client, next, Some(&entity), Rejected).await?;
    Ok(())
}

pub(super) async fn qualify_poison_tick(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    source_actor: ExactActorRef,
    victim: ExactActorRef,
    target_session: GameSessionId,
) -> TestResult {
    use crate::gameplay_transport::{AdmissionRetryBudget, connection::AdmissionRefusal};
    use oteryn_gameplay_foundation::foundation::condition::DamageSchedule;

    let after = health(owner, victim).await?;
    let first_tick = {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let conditions = states
            .get(&runtime, victim, target_session)
            .ok_or("victim")?
            .owned_conditions();
        let source = crate::spell::combat_execution::actor_atom(source_actor);
        let poison = conditions
            .instances()
            .iter()
            .find(|condition| condition.provenance().source.as_ref() == Some(&source))
            .ok_or("reconciled PvP arrow hit omitted attributed poison")?;
        let Some(DamageSchedule::Fixed { delayed, segments }) =
            poison.definition().source_damage_schedule()
        else {
            return Err("poison schedule missing".into());
        };
        assert!(*delayed);
        assert_eq!(
            segments
                .iter()
                .map(|s| (s.count, s.amount, s.interval_ms))
                .collect::<Vec<_>>(),
            [(4, 3, 4_000), (9, 2, 4_000), (20, 1, 4_000)]
        );
        // Periodic evaluation uses millisecond precision.
        poison.started_at().div_ceil(1_000) * 1_000 + 4_000_000
    };
    let due = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(first_tick);
    AdmissionRetryBudget::for_command(owner.root)
        .retry_unavailable(async || {
            let (tick, busy) = crate::durability::observe_checkout_refusal(
                owner.tick_spell_periodic_at(victim, target_session, due),
            )
            .await;
            if tick.is_none() && busy.is_some() {
                return Err(AdmissionRefusal::Unavailable);
            }
            Ok(tick)
        })
        .await
        .map_err(debug)?
        .ok_or("first PvP poison tick")?;
    assert_eq!(health(owner, victim).await?, after - 3);
    Ok(())
}
