use super::appearance_change_postgres_fixtures::observer_visibility_tests as observer;

use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_source};

use super::fixture::{Harness, debug, id, join_two, run};

use super::{Dependencies, TestResult, prepare_current_session};

use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};

use crate::durability::character_progression::{
    ExperienceAwardRequest, ExperienceRewardOccurrence,
};

use crate::foundation::{
    ChannelContentPin, CharacterLease, GameSessionId, MessageType, MovementLocalPosition,
    decode_wire_envelope,
};

use crate::gameplay_transport::capabilities::{SelectedCapabilities, test_command};

use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};

use crate::gameplay_transport::item_fence_of;

use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

use oteryn_protocol_oteryn::{CommandStatus, actor_spell, attack, decode_command_result};

use std::time::Duration;

#[path = "pvp_live/bundle_fixture.rs"]
mod bundle_fixture;

#[path = "pvp_live/expert_cases.rs"]
mod expert_cases;

use tokio::io::{AsyncWriteExt, DuplexStream};

const SPLASH_SECOND_MEMBER: u8 = 2;
const SPLASH_SECOND_SHOOTER: u8 = 100 + SPLASH_SECOND_MEMBER;
const SPLASH_SECOND_SESSION: u8 = 112;

async fn admit_splash_shooter(h: &Harness) -> TestResult {
    let account = id(120 + SPLASH_SECOND_MEMBER);
    sqlx::query("INSERT INTO game_character_account_guards VALUES (encode($1,'hex')::uuid)")
        .bind(account.as_slice())
        .execute(&h.pool)
        .await?;
    sqlx::query(
        "INSERT INTO game_character_roots
           (character_id, account_id, world_id, lifecycle, character_revision, profile_revision,
            ruleset_revision, content_revision, starter_template_revision, name, sex, creation_vocation)
         SELECT encode($1,'hex')::uuid, encode($2,'hex')::uuid, world_id, lifecycle, 1,
                profile_revision, ruleset_revision, content_revision, starter_template_revision,
                'Fixture Splash Shooter', 2, 'knight'
         FROM game_character_roots WHERE character_id=encode($3,'hex')::uuid",
    )
    .bind(id(SPLASH_SECOND_SHOOTER).as_slice())
    .bind(account.as_slice())
    .bind(id(101).as_slice())
    .execute(&h.pool)
    .await?;
    super::boss_rewards_fixtures::privacy::seed_peer_creation(h, SPLASH_SECOND_MEMBER).await?;
    observer::admit_peer(
        h,
        SPLASH_SECOND_SHOOTER,
        SPLASH_SECOND_SESSION,
        SPLASH_SECOND_SESSION,
        Some([SPLASH_SECOND_SESSION; 32]),
    )
    .await
}

async fn command(
    client: &mut DuplexStream,
    id: u64,
    kind: u32,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    let frame = test_command(id, kind, payload);
    client.write_u32(u32::try_from(frame.len())?).await?;
    client.write_all(&frame).await?;
    loop {
        let frame = super::item_look_fixtures::read_frame(client).await?;
        let env = decode_wire_envelope(&frame).map_err(debug)?;
        if env.message_type() == MessageType::LivenessProbe {
            ack(client, env.payload()).await?;
        }
        if env.message_type() == MessageType::CommandResult {
            let result = decode_command_result(env.payload()).map_err(debug)?;
            assert_eq!(result.command_id, id);
            return Ok(result.payload.to_vec());
        }
    }
}

async fn ack(client: &mut DuplexStream, payload: &[u8]) -> TestResult {
    let id = oteryn_protocol_oteryn::decode_liveness_probe(payload).map_err(debug)?;
    let frame = oteryn_protocol_oteryn::encode_liveness_ack(1, id, 0).map_err(debug)?;
    client.write_u32(u32::try_from(frame.len())?).await?;
    client.write_all(&frame).await?;
    Ok(())
}

async fn wait_live(client: &mut DuplexStream, duration: Duration) -> TestResult {
    let deadline = tokio::time::Instant::now() + duration;
    loop {
        match tokio::time::timeout_at(deadline, super::item_look_fixtures::read_frame(client)).await {
            Ok(Ok(frame)) => {
                let env = decode_wire_envelope(&frame).map_err(debug)?;
                if env.message_type() == MessageType::LivenessProbe {
                    ack(client, env.payload()).await?;
                }
            }
            Ok(Err(error)) => return Err(error),
            Err(_) => return Ok(()),
        }
    }
}

async fn health(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
) -> TestResult<u32> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    Ok(states
        .get(
            &runtime,
            actor,
            GameSessionId::decode(&id(110)).map_err(debug)?,
        )
        .ok_or("target state")?
        .vitals()
        .health)
}

// The target has no serving connection in this fixture, so its driver must retry death
// settlement as its production cadence would. The caster's serving cadence shares the
// max-one durability holder; a busy pass is Retry, not a non-durable death.
async fn settle_death_when_ready(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: GameSessionId,
    death: crate::gameplay_transport::actor_spell::PlayerDeath,
) -> TestResult<crate::gameplay_transport::SessionDeath> {
    use crate::gameplay_transport::SessionDeath;
    Ok(tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let settled = owner.settle_death(actor, session, death, false).await.0;
            if settled != SessionDeath::Retry {
                return settled;
            }
            let now = tokio::time::Instant::now();
            owner
                .root
                .wait_holder_retry(now, now + Duration::from_millis(25))
                .await;
        }
    })
    .await?)
}

pub(super) async fn wait_for_login_protection_to_expire(
    pool: &sqlx::PgPool,
    session: GameSessionId,
) -> TestResult {
    // Wait on the same PostgreSQL clock used by the PvP legality read. The original
    // admission decision time is validated against the committed admission evidence.
    sqlx::query(
        "SELECT pg_sleep(GREATEST(0, r.authorization_decided_at + 10
                                    - extract(epoch FROM clock_timestamp()))::double precision)
         FROM game_durability_reconnect_sessions s
         JOIN game_durability_fresh_admission_receipts r
           ON r.replay_key = COALESCE(s.fresh_replay_key, s.initial_fresh_replay_key)
         WHERE s.game_session_id = encode($1, 'hex')::uuid",
    )
    .bind(session.as_bytes().as_slice())
    .fetch_one(pool)
    .await?;
    Ok(())
}

#[derive(Clone, Copy)]
enum SplashCase {
    LatePayment,
    BusyHolder,
    FullLedger,
    FullAggression,
}

async fn saturate_splash_harm(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    shooter: crate::foundation::ExactActorRef,
    case: SplashCase,
) -> TestResult {
    let (limit, ledger) = match case {
        SplashCase::FullLedger => (80_i32, true),
        SplashCase::FullAggression => (64_i32, false),
        _ => return Err("expected a saturated PvP store".into()),
    };
    let generation = owner
        .runtime
        .lock()
        .await
        .binding()
        .scope_generation()
        .get()
        .to_string();
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_character_roots
            (character_id,account_id,world_id,lifecycle,character_revision,profile_revision,
             ruleset_revision,content_revision,starter_template_revision,name,sex,creation_vocation)
         SELECT ('f0000000-0000-7000-8000-' || lpad(n::text,12,'0'))::uuid,
                account_id,world_id,1,1,profile_revision,ruleset_revision,content_revision,
                starter_template_revision,'Fixture Peer ' || chr(65+(n-1)/26) || chr(65+(n-1)%26),2,'knight'
         FROM game_character_roots CROSS JOIN generate_series(1,$2) AS n
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(101).as_slice())
    .bind(limit)
    .execute(&mut *tx)
    .await?;
    let count = if ledger {
        sqlx::query("INSERT INTO game_character_pvp_state(character_id,world_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid) ON CONFLICT DO NOTHING")
            .bind(id(101).as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
        sqlx::query(
            "INSERT INTO game_character_pvp_ledger(victim_character_id,contributor_character_id,last_at,compact,compact_kind)
             SELECT encode($1,'hex')::uuid, character_id, clock_timestamp(),
                    row_number() OVER peers > 16, CASE WHEN row_number() OVER peers > 16 THEN 1::smallint END
             FROM game_character_roots WHERE character_id::text LIKE 'f0000000-0000-7000-8000-%'
             WINDOW peers AS (ORDER BY character_id)",
        ).bind(id(101).as_slice()).execute(&mut *tx).await?.rows_affected()
    } else {
        sqlx::query(
            "INSERT INTO game_character_pvp_aggression(attacker,target,until_at,scope_generation,attacker_placement,target_placement)
             SELECT encode($1,'hex')::uuid, character_id, clock_timestamp()+interval '70 seconds',
                    $2::text::numeric, $3, uuid_send(character_id)
             FROM game_character_roots WHERE character_id::text LIKE 'f0000000-0000-7000-8000-%'",
        ).bind(id(41).as_slice()).bind(&generation).bind(shooter.placement_identity().as_slice())
            .execute(&mut *tx).await?.rows_affected()
    };
    assert_eq!(count, u64::try_from(limit)?);
    tx.commit().await?;
    Ok(())
}

async fn install_splash_invisibility(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: GameSessionId,
) -> TestResult {
    use oteryn_gameplay_domain::domain::condition::ConditionValues;
    use oteryn_gameplay_foundation::foundation::condition::{ApplicationFacts, ConditionDefinition};
    use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};

    let definition = ConditionDefinition::new(
        "fixture:splash.invisible",
        1,
        ConditionValues::Invisible { duration_ms: 200_000 },
    ).ok_or("invisibility definition")?;
    let mut runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    let base_speed = u16::try_from(states.get(&runtime, actor, session).ok_or("victim")?.owned_base_speed())?;
    let stamp = runtime.issue_owner_work().map_err(debug)?;
    let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
    assert!(states.install_owned_player_self_use_test_condition(
        &runtime,
        runtime.owner_fence().map_err(debug)?,
        stamp,
        actor,
        session,
        &definition,
        &ApplicationFacts {
            now: owner.owner_now().get(),
            base_speed,
            mana_shield_capacity: 0,
            target_reentry_protected: false,
            source_reentry_protected: false,
            target_is_player: true,
            decision_root: &root,
            occurrence: DecisionOccurrenceId::from_bytes(actor.placement_identity()),
        },
    ));
    Ok(())
}

async fn seed_short_white_skull(h: &Harness) -> TestResult {
    let updated = sqlx::query("INSERT INTO game_character_pvp_state(character_id,world_id,white_skull_until)
        VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,clock_timestamp()+interval '2 seconds')
        ON CONFLICT (character_id) DO UPDATE SET white_skull_until=EXCLUDED.white_skull_until,
            revision=game_character_pvp_state.revision+1")
        .bind(id(101).as_slice()).bind(id(42).as_slice()).execute(&h.pool).await?;
    assert_eq!(updated.rows_affected(), 1);
    Ok(())
}

async fn wait_for_white_skull_expiry(h: &Harness) -> TestResult {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let expired: bool = sqlx::query_scalar("SELECT white_skull_until<=clock_timestamp() FROM game_character_pvp_state WHERE character_id=encode($1,'hex')::uuid")
                .bind(id(101).as_slice()).fetch_one(&h.pool).await?;
            if expired {
                return Ok::<(), sqlx::Error>(());
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await??;
    Ok(())
}

async fn seed_swing_guild(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, leader: u8) -> TestResult {
    let guild = id(81);
    sqlx::query("INSERT INTO game_guilds(guild_id,world_id,name,state,formation_deadline,revision,created_at)
        VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Fixture Guard',2,0,1,1)")
        .bind(guild.as_slice()).bind(id(42).as_slice()).execute(&mut **tx).await?;
    sqlx::query("INSERT INTO game_guild_ranks(guild_id,level,name)
        VALUES(encode($1,'hex')::uuid,1,'Leader'),(encode($1,'hex')::uuid,2,'Vice'),(encode($1,'hex')::uuid,3,'Member')")
        .bind(guild.as_slice()).execute(&mut **tx).await?;
    sqlx::query("INSERT INTO game_guild_members(character_id,guild_id,rank_level,joined_at)
        VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,1)")
        .bind(id(leader).as_slice()).bind(guild.as_slice()).execute(&mut **tx).await?;
    let leadership = sqlx::query("INSERT INTO game_account_guild_leadership(account_id,guild_id,character_id)
        SELECT account_id,encode($2,'hex')::uuid,character_id FROM game_character_roots
        WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(leader).as_slice()).bind(guild.as_slice()).execute(&mut **tx).await?;
    assert_eq!(leadership.rows_affected(), 1);
    sqlx::query("INSERT INTO game_guild_invitations(guild_id,character_id,inviter,expires_at)
        VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,
               (EXTRACT(EPOCH FROM clock_timestamp()) * 1000)::bigint + 60000)")
        .bind(guild.as_slice()).bind(id(101).as_slice()).bind(id(leader).as_slice())
        .execute(&mut **tx).await?;
    Ok(())
}

async fn join_swing_guild(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
) -> TestResult {
    use crate::domain::guild::GuildId;
    use crate::durability::guild::{GuildCommand, GuildOperationIdentity, GuildOutcome, GuildRequest};
    use crate::foundation::{CommandId, CommandRef};

    let outcome = owner.root.commit_guild_membership(
        owner.character,
        owner.holder,
        current_fence(owner, session).await?.item_fence(),
        GuildRequest {
            identity: GuildOperationIdentity {
                occurrence: id(84),
                transaction_id: id(85),
                event_id: id(86),
                occurred_at_unix_ms: i64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis())?,
                wire_digest: None,
            },
            command: CommandRef::new(session, CommandId::new(75).map_err(debug)?),
            guild_id: GuildId::from_bytes(id(81)).map_err(debug)?,
            operation: GuildCommand::Accept,
        }
    ).await.map_err(debug)?;
    let GuildOutcome::Committed(receipt) = outcome else {
        return Err("expected a fresh Guild join".into());
    };
    assert_eq!(receipt.result.code(), 0);
    Ok(())
}

async fn paid_splash(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    (actor, session): (crate::foundation::ExactActorRef, GameSessionId),
    (victim, victim_session): (crate::foundation::ExactActorRef, GameSessionId),
    (second_shooter, second_session): (crate::foundation::ExactActorRef, GameSessionId),
    content: &crate::content::native_gameplay::NativeGameplayState,
    (case, mode): (SplashCase, i16),
) -> TestResult {
    use crate::gameplay_transport::pvp_live::faults::{Point, arm};
    use oteryn_gameplay_combat_rules::resolution::equipped_offence::{
        EquippedOffence, leech_amount_for_targets,
    };
    use oteryn_protocol_oteryn::pvp_expert::{ExpertFightModes, ExpertMode};

    let bounty = mode == 18;
    let arrow = if matches!(mode, 17 | 52) { 35901 } else { 3449 };
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
    for (character, weapon, projectile, ammo) in
        [(41, 70, 71, arrow), (SPLASH_SECOND_SHOOTER, 72, 73, 3447)]
    {
        if mode == 37 && character == SPLASH_SECOND_SHOOTER {
            continue;
        }
        let weapon_id = if matches!(mode, 45 | 49) && character == 41 { 3071 } else { 3350 };
        for (seed, item, count, slot) in [(weapon, weapon_id, 1, 6_i16), (projectile, ammo, 10, 10)] {
            sqlx::raw_sql(sqlx::AssertSqlSafe(
                crate::durability::item_fee_burn::test_support::item(
                    seed, &format!("oteryn:item.tibia.i{item}"), "definition-r1", count,
                ),
            )).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid,encode($4,'hex')::uuid)")
                .bind(id(character).as_slice()).bind(id(42).as_slice()).bind(slot).bind(id(seed).as_slice()).execute(&mut *tx).await?;
        }
    }
    if bounty {
        seed_splash_bounty(&mut tx).await?;
    }
    if mode == 37 {
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING")
            .bind(id(SPLASH_SECOND_SHOOTER).as_slice()).execute(&mut *tx).await?;
        mark_pvp_target(&mut tx, SPLASH_SECOND_SHOOTER).await?;
    }
    if mode == 38 {
        let generation = owner.runtime.lock().await.binding().scope_generation().get();
        seed_group_retaliation(&mut tx, generation, victim, second_shooter).await?;
    }
    if matches!(mode, 57..=60) {
        let leader = if mode == 60 { SPLASH_SECOND_SHOOTER } else { 41 };
        seed_swing_guild(&mut tx, leader).await?;
    }
    if mode == 56 {
        mark_pvp_target(&mut tx, 101).await?;
    }
    tx.commit().await?;
    assert_eq!(owner.expert_fight_modes(actor, session, 1, ExpertFightModes {
        modes: attack::FightModes { secure: mode == 50, ..attack::FightModes::DEFAULT },
        expert: if mode == 38 { ExpertMode::WhiteHand } else { ExpertMode::RedFist },
    }).await.map_err(debug)?, attack::AttackIntentDisposition::Ok);
    const RAT_HEALTH: i64 = 10_000;
    const START: u32 = 10;
    const WAND_MANA: u32 = 50;
    let (life, mana) = if bounty || matches!(mode, 45 | 49) { (0, 0) } else { (5_000, 4_000) };
    let (rat, rat_actor, victim_ref) = {
        let mut runtime = owner.runtime.lock().await;
        runtime.install_companion_policies(content.policies().clone()).map_err(debug)?;
        let state = runtime.companion_policy("oteryn:creature.rat").map_err(debug)?;
        let health = u64::try_from(state.maximum_health)?;
        runtime.realize_activation_spawns(vec![(
            vec![(2, 12, -7)], 60_000, 0, "oteryn:creature.rat".into(), health,
        )]).map_err(debug)?;
        let visible = runtime.visible_entities();
        let rat = visible.creatures.first().ok_or("rat")?;
        runtime
            .set_test_creature_health(rat.actor, if mode == 32 { 1 } else { RAT_HEALTH })
            .map_err(debug)?;
        let player = visible
            .players
            .iter()
            .find(|row| row.actor == victim)
            .ok_or("victim")?;
        let mut states = owner.states.spell_states.lock().await;
        let shooter = states.get_mut(&runtime, actor, session).ok_or("shooter")?;
        shooter.facts.level = 150;
        if matches!(mode, 45 | 49) {
            shooter.facts.vocation = crate::spell::Vocation::Sorcerer;
            shooter.facts.max_mana = WAND_MANA;
        }
        shooter.restore_saved_vitals(START, if matches!(mode, 45 | 49) { WAND_MANA } else { START });
        let mut offence = EquippedOffence {
            life_leech: life,
            mana_leech: mana,
            ..EquippedOffence::default()
        };
        offence.perfect_shot.insert(1, 1);
        shooter.install_equipped_offence(offence);
        (
            EntityRef {
                identity: rat.actor.placement_identity(),
                generation: rat.generation,
            },
            rat.actor,
            EntityRef {
                identity: victim.placement_identity(),
                generation: player.generation,
            },
        )
    };
    if mode == 56 {
        // The SQL statement's own timestamp precedes white-skull expiry. Hold its
        // response until after expiry, forcing both states into the bounds on BASE.
        sqlx::raw_sql("ALTER TABLE game_character_pvp_state RENAME TO fixture_pvp_state;
            ALTER TABLE fixture_pvp_state RENAME COLUMN white_skull_until TO fixture_white_skull_until;
            CREATE VIEW game_character_pvp_state AS SELECT s.*,
                CASE WHEN fixture_white_skull_until > statement_timestamp() THEN
                    (SELECT statement_timestamp() + interval '650 milliseconds' FROM pg_sleep(1.1))
                ELSE fixture_white_skull_until END AS white_skull_until
            FROM fixture_pvp_state s;
            GRANT SELECT ON game_character_pvp_state TO oteryn_game_runtime;")
            .execute(&h.pool).await?;
        assert_eq!(owner.select_attack_target(actor, session, 2, Some(victim_ref)).await,
            attack::AttackIntentDisposition::Ok, "both possible white-skull states permit Red Fist");
        return Ok(());
    }
    if mode == 60 {
        let mut writer = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *writer).await?;
        // Hold the membership write open through the real selection and publication.
        let written = sqlx::query("DELETE FROM game_guild_members WHERE character_id=encode($1,'hex')::uuid")
            .bind(id(SPLASH_SECOND_SHOOTER).as_slice()).execute(&mut *writer).await?;
        assert_eq!(written.rows_affected(), 1);
        let disposition = owner.select_attack_target(actor, session, 2, Some(victim_ref)).await;
        writer.rollback().await?;
        assert_eq!(disposition, attack::AttackIntentDisposition::Ok);
        assert_eq!(owner.observe_actor_combat_state(actor, session).await.ok_or("shooter")?.target, Some(victim_ref));
        return Ok(());
    }
    if mode == 57 {
        use crate::gameplay_transport::attack::io_test::{self, Phase};
        let (entered, resume) = io_test::arm(Phase::Selection);
        let (disposition, joined) = tokio::join!(
            owner.select_attack_target(actor, session, 2, Some(victim_ref)),
            async {
                let joined = async {
                    tokio::time::timeout(Duration::from_secs(5), entered.notified()).await?;
                    join_swing_guild(owner, victim_session).await
                }.await;
                resume.notify_one();
                joined
            }
        );
        joined?;
        assert_eq!(disposition, attack::AttackIntentDisposition::Rejected);
        return Ok(());
    }
    if mode == 50 {
        use crate::gameplay_transport::attack::io_test::{self, Phase};
        seed_short_white_skull(h).await?;
        let (entered, resume) = io_test::arm(Phase::Selection);
        let (disposition, change) = tokio::join!(
            owner.select_attack_target(actor, session, 2, Some(victim_ref)),
            async {
                let expired = async {
                    tokio::time::timeout(Duration::from_secs(5), entered.notified()).await?;
                    wait_for_white_skull_expiry(h).await
                }.await;
                resume.notify_one();
                expired
            }
        );
        change?;
        assert_eq!(disposition, attack::AttackIntentDisposition::Rejected);
        assert_eq!(owner.observe_actor_combat_state(actor, session).await.ok_or("shooter")?.target, None);
        return Ok(());
    }
    if matches!(mode, 43 | 44 | 46) {
        use crate::gameplay_transport::attack::io_test::{self, Phase};
        let command = owner.select_attack_target(actor, session, 2, Some(victim_ref));
        if mode != 44 {
            let (entered, resume) = io_test::arm(Phase::Selection);
            let (disposition, change) = tokio::join!(command, async {
                tokio::time::timeout(Duration::from_secs(5), entered.notified()).await?;
                let changed = tokio::time::timeout(Duration::from_secs(1), async {
                    if mode == 43 {
                        owner.set_fight_modes(actor, session, attack::FightModes {
                            secure: true, ..attack::FightModes::DEFAULT
                        }).await
                    } else {
                        owner.select_attack_target(actor, session, 3, None).await
                    }
                }).await;
                resume.notify_one();
                assert_eq!(changed?, attack::AttackIntentDisposition::Ok);
                Ok::<(), Box<dyn std::error::Error>>(())
            });
            change?;
            assert_eq!(disposition, attack::AttackIntentDisposition::Rejected);
            assert_eq!(owner.observe_actor_combat_state(actor, session).await.ok_or("actor")?.target, None);
        } else {
            let mut busy = h.pool.begin().await?;
            sqlx::query("LOCK TABLE game_durability_admission_account_guards IN EXCLUSIVE MODE")
                .execute(&mut *busy).await?;
            let (entered, _) = io_test::arm(Phase::SelectionBusy);
            let (disposition, released) = tokio::join!(command, async {
                tokio::time::timeout(Duration::from_secs(5), entered.notified()).await?;
                busy.rollback().await?;
                Ok::<(), Box<dyn std::error::Error>>(())
            });
            released?;
            assert_eq!(disposition, attack::AttackIntentDisposition::Ok);
            assert_eq!(owner.observe_actor_combat_state(actor, session).await.ok_or("actor")?.target, Some(victim_ref));
        }
        return Ok(());
    }
    let (command, bounty_rate) = if bounty {
        splash_bounty_occurrence(owner, actor, session, rat_actor).await?
    } else {
        (2, 0)
    };
    for (source, source_session, command, target) in [
        (
            actor,
            session,
            command,
            if bounty || matches!(mode, 21 | 22 | 26 | 33 | 34 | 37 | 38 | 40 | 41 | 48 | 49 | 53 | 54 | 55 | 58) { victim_ref } else { rat },
        ),
        (second_shooter, second_session, 2, rat),
    ] {
        assert_eq!(
            owner
                .select_attack_target(source, source_session, command, Some(target))
                .await,
            attack::AttackIntentDisposition::Ok
        );
        owner.refresh_attack_weapon(source, source_session).await;
    }
    if matches!(mode, 55 | 58 | 59) {
        use crate::gameplay_transport::attack::io_test::{self, Phase};
        owner.select_attack_target(second_shooter, second_session, 3, None).await;
        let before = health(owner, victim).await?;
        let now = owner.owner_now();
        let ammo = || async {
            sqlx::query_scalar::<_, i64>("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(id(71).as_slice()).fetch_one(&h.pool).await
        };
        let budget = crate::durability::DB_PASS_DEADLINE;
        if mode == 55 {
            sqlx::query("INSERT INTO game_character_pvp_state(character_id,world_id,skull,skull_until)
                VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,2,clock_timestamp()+make_interval(secs => $3))
                ON CONFLICT (character_id) DO UPDATE SET skull=EXCLUDED.skull, skull_until=EXCLUDED.skull_until,
                    revision=game_character_pvp_state.revision+1")
                .bind(id(101).as_slice()).bind(id(42).as_slice()).bind((budget / 2).as_secs_f64())
                .execute(&h.pool).await?;
        }
        let phase = if mode == 55 { Phase::PvpFinal } else { Phase::Payment };
        let (entered, resume) = io_test::arm(phase);
        let (_, changed) = tokio::join!(owner.drain_auto_attacks_at(now), async {
            let changed = async {
                tokio::time::timeout(Duration::from_secs(5), entered.notified()).await?;
                if mode == 55 {
                    let expired = || async {
                        sqlx::query_scalar::<_, bool>("SELECT skull_until <= clock_timestamp()
                            FROM game_character_pvp_state WHERE character_id=encode($1,'hex')::uuid")
                            .bind(id(101).as_slice()).fetch_one(&h.pool).await
                    };
                    assert!(!expired().await?, "the first impact staged during the black skull");
                    tokio::time::timeout(budget, async {
                        while !expired().await? {
                            tokio::time::sleep(Duration::from_millis(20)).await;
                        }
                        Ok::<(), sqlx::Error>(())
                    }).await??;
                } else {
                    join_swing_guild(owner, victim_session).await?;
                }
                Ok::<(), Box<dyn std::error::Error>>(())
            }.await;
            resume.notify_one();
            changed
        });
        changed?;
        if mode == 55 {
            assert_eq!(ammo().await?, 9, "the first attempt already paid for the shot");
            assert_eq!(health(owner, victim).await?, before, "the expired skull invalidated the staged damage");
            owner.drain_auto_attacks_at(now).await;
            let after = health(owner, victim).await?;
            assert!(after < before, "the paid impact must land after black skull expires");
            let receipts: Vec<i32> = sqlx::query_scalar("SELECT damage FROM game_character_pvp_harm
                WHERE victim=encode($1,'hex')::uuid AND game_session_id=encode($2,'hex')::uuid")
                .bind(id(101).as_slice()).bind(session.as_bytes().as_slice()).fetch_all(&h.pool).await?;
            assert_eq!(receipts, [i32::try_from(before - after)?]);
            assert_eq!(ammo().await?, 9);
            assert_eq!(owner.observe_actor_combat_state(actor, session).await.ok_or("shooter")?.target, Some(victim_ref));
        } else {
            assert_eq!(health(owner, victim).await?, before);
            if mode == 58 {
                assert_eq!(ammo().await?, 10, "joining the shooter's guild before payment preserves ammunition");
                assert_eq!(owner.observe_actor_combat_state(actor, session).await.ok_or("shooter")?.target, None, "the refreshed relation rejected the held target");
            } else {
                assert_eq!(ammo().await?, 9);
                let runtime = owner.runtime.lock().await;
                let states = owner.states.spell_states.lock().await;
                let damage = u32::try_from(RAT_HEALTH - runtime.companion_snapshot(rat_actor).map_err(debug)?.health)?;
                assert!(damage > 0, "the legal creature still takes damage");
                let vitals = states.get(&runtime, actor, session).ok_or("shooter")?.vitals();
                assert_eq!(vitals.health, START + leech_amount_for_targets(damage, life, 1));
                assert_eq!(vitals.mana, START + leech_amount_for_targets(damage, mana, 1));
            }
        }
        return Ok(());
    }
    if matches!(mode, 48 | 49 | 51..=54) {
        use crate::gameplay_transport::attack::io_test::{self, Phase};
        owner.select_attack_target(second_shooter, second_session, 3, None).await;
        let before = health(owner, victim).await?;
        let now = owner.owner_now();
        if matches!(mode, 53 | 54) {
            let mut busy = arm(Point::ImpactHolderBusy);
            owner.drain_auto_attacks_at(now).await;
            assert_eq!(busy.try_recv(), Ok(()), "the old impact is queued");
            let choose_monster = async {
                assert_eq!(owner.select_attack_target(actor, session, 3, None).await, attack::AttackIntentDisposition::Ok);
                assert_eq!(owner.select_attack_target(actor, session, 4, Some(rat)).await, attack::AttackIntentDisposition::Ok);
                // Keep the new shot from legally splashing the old victim.
                assert_eq!(
                    owner.set_fight_modes(actor, session, attack::FightModes {
                        secure: true, ..attack::FightModes::DEFAULT
                    }).await,
                    attack::AttackIntentDisposition::Ok,
                );
            };
            let rat_before = owner.runtime.lock().await.companion_snapshot(rat_actor).map_err(debug)?.health;
            let interval = oteryn_gameplay_combat_rules::attack::AttackConstants::checked_in()
                .ok_or("attack constants")?.attack_interval_micros();
            let next = now.checked_add(interval).map_err(debug)?;
            owner.refresh_attack_weapon_at(actor, session, next).await;
            let _busy = arm(Point::ImpactHolderBusy);
            if mode == 53 {
                choose_monster.await;
                owner.drain_auto_attacks_at(next).await;
            } else {
                let (entered, resume) = io_test::arm(Phase::PvpQualification);
                let (_, changed) = tokio::join!(owner.drain_auto_attacks_at(next), async {
                    let changed = tokio::time::timeout(Duration::from_secs(5), async {
                        entered.notified().await;
                        choose_monster.await;
                    }).await;
                    resume.notify_one();
                    changed
                });
                changed?;
            }
            assert!(owner.runtime.lock().await.companion_snapshot(rat_actor).map_err(debug)?.health < rat_before, "the new PvE target swings even while PvP qualification is busy");
        } else {
            if matches!(mode, 48 | 49) {
                assert_eq!(
                    owner.set_fight_modes(actor, session, attack::FightModes {
                        secure: true, ..attack::FightModes::DEFAULT
                    }).await,
                    attack::AttackIntentDisposition::Ok,
                );
                seed_short_white_skull(h).await?;
            }
            let (entered, resume) = io_test::arm(if mode == 49 { Phase::Projectile } else { Phase::Payment });
            let mut switch = None;
            let (_, changed) = tokio::join!(owner.drain_auto_attacks_at(now), async {
                let change = async {
                    tokio::time::timeout(Duration::from_secs(5), entered.notified()).await?;
                    match mode {
                        48 | 49 => wait_for_white_skull_expiry(h).await?,
                        51 => switch = Some(owner.states.player_trades.hold_for_switch(victim_session).map_err(debug)?),
                        52 => install_splash_invisibility(owner, victim, victim_session).await?,
                        _ => return Err("unexpected combat re-proof case".into()),
                    }
                    Ok::<(), Box<dyn std::error::Error>>(())
                }.await;
                resume.notify_one();
                change
            });
            changed?;
            if mode == 48 {
                let ammo: i64 = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
                    .bind(id(71).as_slice()).fetch_one(&h.pool).await?;
                assert_eq!(ammo, 10, "expired mark cannot spend ammunition");
            } else {
                let runtime = owner.runtime.lock().await;
                let states = owner.states.spell_states.lock().await;
                let vitals = states.get(&runtime, actor, session).ok_or("shooter")?.vitals();
                if mode == 49 {
                    assert_eq!(vitals.mana, WAND_MANA);
                } else {
                    let damage = u32::try_from(RAT_HEALTH - runtime.companion_snapshot(rat_actor).map_err(debug)?.health)?;
                    assert!(damage > 0, "the legal creature still takes damage");
                    assert_eq!((vitals.health, vitals.mana), (
                        START + leech_amount_for_targets(damage, life, 1),
                        START + leech_amount_for_targets(damage, mana, 1),
                    ));
                }
            }
        }
        assert_eq!(health(owner, victim).await?, before);
        return Ok(());
    }
    if matches!(mode, 21..=26 | 32..=34 | 37..=38 | 40..=42 | 45) {
        use crate::gameplay_transport::attack::io_test::{self, Phase};
        use oteryn_protocol_oteryn::world_spatial::StepDirection;

        owner.select_attack_target(second_shooter, second_session, 3, None).await;
        if matches!(mode, 25 | 37 | 38) {
            let mut runtime = owner.runtime.lock().await;
            let mut movement = runtime.borrow_movement_position();
            let mut at = movement.read(second_shooter).map_err(debug)?;
            let final_y = if mode == 37 { 12 } else { 14 };
            for y in at.position().y + 1..=final_y {
                at = movement.commit_cardinal(at, MovementLocalPosition { y, ..at.position() }).map_err(debug)?;
            }
            if mode == 37 {
                for x in (1..at.position().x).rev() {
                    at = movement.commit_cardinal(at, MovementLocalPosition { x, ..at.position() }).map_err(debug)?;
                }
            }
            assert_eq!(at.position().y, final_y);
        }
        let before = health(owner, victim).await?;
        let second_before = peer_health(owner, second_shooter, second_session).await?;
        let now = owner.owner_now();
        let phase = match mode {
            21 | 25 | 40 | 42 => Phase::Payment,
            22 | 26 | 37 => Phase::Pvp,
            33 | 38 | 45 => Phase::Projectile,
            34 => Phase::PvpCommit,
            23 | 41 => Phase::PvpFinal,
            _ => Phase::SplashLegality,
        };
        let pause = (mode != 32).then(|| io_test::arm(phase));
        let ammo = || async {
            sqlx::query_scalar::<_, i64>("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(id(71).as_slice()).fetch_one(&h.pool).await
        };
        if mode == 32 {
            owner.drain_auto_attacks_at(now).await;
            assert!(owner.runtime.lock().await.companion_snapshot(rat_actor).is_err(), "primary died");
            let after = health(owner, victim).await?;
            assert!(after < before, "the lethal primary must preserve the paid impact");
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            let vitals = states.get(&runtime, actor, session).ok_or("shooter")?.vitals();
            assert!(vitals.health >= START + leech_amount_for_targets(before - after, life, 2));
            assert!(vitals.mana >= START + leech_amount_for_targets(before - after, mana, 2));
        } else if mode == 24 {
            owner.drain_auto_attacks_at(now).await;
            assert_eq!(health(owner, victim).await?, before);
            assert_eq!(ammo().await?, 10, "unqualified blast must not spend ammo");
            assert_eq!(owner.runtime.lock().await.companion_snapshot(rat_actor).map_err(debug)?.health, RAT_HEALTH);
            owner.drain_auto_attacks_at(now).await;
        } else {
            let (entered, resume) = pause.ok_or("swing pause")?;
            let mut switch_hold = None;
            let change = async {
                tokio::time::timeout(Duration::from_secs(5), entered.notified()).await?;
                match mode {
                    21 => {
                        let before = owner.runtime.lock().await.read_actor_position(victim).map_err(debug)?;
                        assert!(owner.turn_actor(victim, victim_session, StepDirection::East).await);
                        let after = owner.runtime.lock().await.read_actor_position(victim).map_err(debug)?;
                        assert_ne!(after.revision(), before.revision());
                        assert_eq!(after.last_translation_revision(), before.last_translation_revision());
                    }
                    22 | 33 | 37 | 40 => assert_eq!(owner.set_fight_modes(actor, session, attack::FightModes {
                        secure: true, ..attack::FightModes::DEFAULT
                    }).await, attack::AttackIntentDisposition::Ok),
                    23 => {
                        let states = owner.states.spell_states.lock().await;
                        let turn = owner.turn_actor(second_shooter, second_session, StepDirection::West);
                        tokio::pin!(turn);
                        assert!(std::future::poll_fn(|cx| std::task::Poll::Ready(turn.as_mut().poll(cx).is_pending())).await);
                        assert!(owner.runtime.try_lock().is_err());
                        let (contended, _) = io_test::arm(Phase::PvpContended);
                        resume.notify_one();
                        tokio::time::timeout(Duration::from_secs(5), contended.notified()).await?;
                        drop(states);
                        assert!(turn.await);
                    }
                    25 => {
                        owner.retire(second_session, second_shooter).await;
                        assert!(owner.runtime.lock().await.read_actor_position(second_shooter).is_err());
                    }
                    34 => {
                        let clear = owner.select_attack_target(actor, session, 3, None).await;
                        let modes = owner.set_fight_modes(actor, session, attack::FightModes {
                            secure: true, ..attack::FightModes::DEFAULT
                        }).await;
                        assert_eq!((clear, modes), (attack::AttackIntentDisposition::Ok, attack::AttackIntentDisposition::Ok));
                    }
                    38 => {
                        let mut runtime = owner.runtime.lock().await;
                        runtime.remove_terminal_session(second_session, second_shooter).map_err(debug)?;
                    }
                    41 | 45 => {
                        let switching = if mode == 41 { victim_session } else { session };
                        switch_hold = Some(owner.states.player_trades.hold_for_switch(switching).map_err(debug)?);
                    }
                    42 => {
                        let mut runtime = owner.runtime.lock().await;
                        runtime.set_tibiadrome(actor, true).map_err(debug)?;
                        runtime.set_tibiadrome(rat_actor, true).map_err(debug)?;
                    }
                    26 => assert_eq!(owner.select_attack_target(actor, session, 3, None).await,
                        attack::AttackIntentDisposition::Ok),
                    _ => unreachable!(),
                }
                Ok::<(), Box<dyn std::error::Error>>(())
            };
            let (_, changed) = tokio::join!(owner.drain_auto_attacks_at(now), async {
                let changed = change.await;
                resume.notify_one();
                changed
            });
            changed?;
            if mode != 42 {
                owner.drain_auto_attacks_at(now).await;
            }
            drop(switch_hold);
        }
        if mode == 45 {
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            assert_eq!(states.get(&runtime, actor, session).ok_or("caster")?.vitals().mana, WAND_MANA);
            assert_eq!(runtime.companion_snapshot(rat_actor).map_err(debug)?.health, RAT_HEALTH);
            return Ok(());
        }
        let after = health(owner, victim).await?;
        if matches!(mode, 33 | 38 | 40 | 42) {
            assert_eq!(ammo().await?, 10, "illegal primary spends no ammunition");
            assert_eq!(after, before);
            assert_eq!(owner.runtime.lock().await.companion_snapshot(rat_actor).map_err(debug)?.health, RAT_HEALTH);
            return Ok(());
        }
        if mode == 34 {
            let controls = owner.observe_actor_combat_state(actor, session).await.ok_or("combat state")?;
            assert_eq!(controls.target, None);
            assert!(controls.modes.secure);
        }
        if mode == 37 {
            assert!(peer_health(owner, second_shooter, second_session).await? < second_before, "marked secondary still takes damage");
        }
        if matches!(mode, 22 | 26 | 37 | 41) {
            assert_eq!(after, before, "in-flight harm lost its authorization");
        } else {
            assert!(after < before, "the paid blast must reach the legal player");
        }
        assert_eq!(ammo().await?, 9, "one paid shot");
        if mode == 24 {
            let damage = u32::try_from(RAT_HEALTH - owner.runtime.lock().await.companion_snapshot(rat_actor).map_err(debug)?.health)?;
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            let vitals = states.get(&runtime, actor, session).ok_or("shooter")?.vitals();
            assert_eq!(vitals.health, START + leech_amount_for_targets(damage, life, 2)
                + leech_amount_for_targets(before - after, life, 2));
        }
        if mode == 21 {
            assert_eq!(owner.observe_actor_combat_state(actor, session).await.ok_or("combat state")?.target, Some(victim_ref));
        }
        return Ok(());
    }
    let count = |seed| async move {
        sqlx::query_scalar::<_, i64>("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(id(seed).as_slice()).fetch_one(&h.pool).await
    };
    let shooter_vitals = || async {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        states
            .get(&runtime, actor, session)
            .map(|state| state.vitals())
            .ok_or("vitals")
    };
    let before = health(owner, victim).await?;
    let now = owner.owner_now();
    crate::gameplay_transport::attack::ranged::lose_shot_ack_for(second_session);
    let projectile_free = if mode == 19 {
        runtime_free_during_swing_io(owner, now, crate::gameplay_transport::attack::io_test::Phase::Projectile).await?
    } else if mode == 20 {
        runtime_free_during_swing_io(owner, now, crate::gameplay_transport::attack::io_test::Phase::Payment).await?
    } else {
        owner.drain_auto_attacks_at(now).await;
        true
    };
    assert_eq!((count(71).await?, count(73).await?), (9, 9), "both shots committed");
    assert_eq!(health(owner, victim).await?, before, "the later payment fenced the pending splash");
    assert!(owner.spell_lane.acquire().await.is_err(), "later shot is parked");
    if matches!(case, SplashCase::BusyHolder) {
        use crate::gameplay_transport::pvp_live::faults::{Point, arm};
        for point in [Point::ImpactHolderBusy, Point::SwingHolderBusy, Point::BeforeCommit] {
            let mut consumed = arm(point);
            owner.drain_auto_attacks_at(now).await;
            assert_eq!(consumed.try_recv(), Ok(()), "the same paid impact reaches {point:?}");
            assert_eq!(protective_charges(h).await?, vec![(1, 2, true); 2]);
            assert_eq!(count(71).await?, 9);
        }
        owner.drain_auto_attacks_at(now).await;
        assert_eq!(protective_charges(h).await?, vec![(1, 1, true); 2]);
        owner.drain_auto_attacks_at(now).await;
        assert_eq!(protective_charges(h).await?, vec![(1, 1, true); 2]);
        assert_eq!((count(71).await?, count(73).await?), (9, 9));
        return Ok(());
    }
    if matches!(case, SplashCase::FullLedger | SplashCase::FullAggression) {
        // Seed the cap after the first payment so admission and ammo selection cannot mask
        // the refusal at the harm writer. The next due shot is the peer's ordinary PvE shot.
        saturate_splash_harm(h, owner, actor, case).await?;
        owner.drain_auto_attacks().await;
        let _clock = owner.freeze_owner_clock_for_test();
        for step in 1..=3 {
            let at = now.checked_add(step * 2_000_000).map_err(debug)?;
            owner
                .states
                .test_owner_time
                .store(at.get() + 1, std::sync::atomic::Ordering::Relaxed);
            owner.refresh_attack_weapon(second_shooter, second_session).await;
            owner.drain_auto_attacks().await;
            if count(73).await? < 9 {
                break;
            }
        }
        assert_eq!(count(73).await?, 8, "the next PvE shot spends its arrow");
        let pve_shots: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_spell_item_receipts
             WHERE character_id=encode($1,'hex')::uuid AND swing_ordinal IS NOT NULL",
        )
        .bind(id(SPLASH_SECOND_SHOOTER).as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(pve_shots, 2, "the next PvE shot has a new payment receipt");
        assert_eq!(count(71).await?, 9, "the refused paid splash is never bought again");
        assert_eq!(health(owner, victim).await?, before);
        let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_pvp_harm")
            .fetch_one(&h.pool).await?;
        assert_eq!(receipts, 0, "the refused harm rolls back");
        return Ok(());
    }
    let rat_health = owner
        .runtime
        .lock()
        .await
        .companion_snapshot(rat_actor)
        .map_err(debug)?
        .health;
    let rat_damage = u32::try_from(RAT_HEALTH - rat_health)?;
    assert!(
        rat_damage > 0 && rat_health > 0,
        "one nonlethal creature hit"
    );
    let gain = |damage, life, mana| {
        (
            leech_amount_for_targets(damage, life, 2),
            leech_amount_for_targets(damage, mana, 2),
        )
    };
    let creature_gain = gain(rat_damage, life + bounty_rate, mana);
    let after_creature = shooter_vitals().await?;
    let mut ack = arm(Point::AfterCommit);
    let pvp_free = if matches!(mode, 19 | 20) {
        runtime_free_during_swing_io(owner, now, crate::gameplay_transport::attack::io_test::Phase::Pvp).await?
    } else {
        owner.drain_auto_attacks_at(now).await;
        true
    };
    assert_eq!(ack.try_recv(), Ok(()));
    let parked = shooter_vitals().await?;
    assert_eq!(
        (parked.health, parked.mana),
        (after_creature.health, after_creature.mana)
    );
    assert_eq!(health(owner, victim).await?, before);
    owner.drain_auto_attacks_at(now).await;
    let after = health(owner, victim).await?;
    assert!(
        after < before,
        "the earlier paid splash reached its player target"
    );
    let player_damage = before - after;
    let after_player = shooter_vitals().await?;
    assert_eq!(
        (
            after_player.health - after_creature.health,
            after_player.mana - after_creature.mana
        ),
        gain(player_damage, life, mana),
        "the fenced player hit contributes its own weighted leech"
    );
    assert_eq!(
        (after_creature.health, after_creature.mana),
        (START + creature_gain.0, START + creature_gain.1),
        "the creature leech uses the legal player in the blast count and any bounty proc"
    );
    owner.drain_auto_attacks_at(now).await;
    assert_eq!(health(owner, victim).await?, after, "the splash was installed exactly once");
    let replay = shooter_vitals().await?;
    assert_eq!(
        (replay.health, replay.mana),
        (after_player.health, after_player.mana)
    );
    assert_eq!((count(71).await?, count(73).await?), (9, 9));
    assert_eq!((projectile_free, pvp_free), (true, true),
        "the Channel runtime must be available during ranged and PvP SQL");
    Ok(())
}

async fn runtime_free_during_swing_io(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    now: oteryn_simulation_determinism::SemanticTimeMicros,
    phase: crate::gameplay_transport::attack::io_test::Phase,
) -> TestResult<bool> {
    let (entered, resume) = crate::gameplay_transport::attack::io_test::arm(phase);
    let (_, unlocked) = tokio::join!(owner.drain_auto_attacks_at(now), async {
        let wait = tokio::time::timeout(Duration::from_secs(10), entered.notified()).await;
        let unlocked = owner.runtime.try_lock().is_ok();
        resume.notify_one();
        wait.map(|()| unlocked)
    });
    Ok(unlocked?)
}

async fn seed_splash_bounty(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>) -> TestResult {
    use oteryn_gameplay_quests::quest::task_board::{
        self,
        full::{BountyBoard, BountyStatus, BountyTask, TaskBoardData},
    };
    // Equip the quiver in Shield, move the bow to the other hand, and keep
    // Extra free for the talisman while the shot pays from the nested stack.
    for (seed, key) in [(74, task_board::TALISMAN_ITEM), (75, "oteryn:item.tibia.i35562")] {
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            crate::durability::item_fee_burn::test_support::item(seed, key, "definition-r1", 1),
        ))
        .execute(&mut **tx)
        .await?;
    }
    sqlx::query("UPDATE game_character_equipment_slots SET slot=5 WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(id(70).as_slice()).execute(&mut **tx).await?;
    sqlx::query("UPDATE game_character_equipment_slots SET item_instance_id=encode($1,'hex')::uuid WHERE item_instance_id=encode($2,'hex')::uuid")
        .bind(id(74).as_slice()).bind(id(71).as_slice()).execute(&mut **tx).await?;
    sqlx::query("INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,6,encode($3,'hex')::uuid,encode($3,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(id(75).as_slice()).execute(&mut **tx).await?;
    sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,encode($1,'hex')::uuid)")
        .bind(id(71).as_slice()).bind(id(42).as_slice()).bind(id(75).as_slice()).execute(&mut **tx).await?;
    let board = TaskBoardData {
        bounty: BountyBoard {
            state: BountyStatus::Active,
            active: Some(BountyTask {
                race: "oteryn:creature.rat".into(),
                required: 25,
                current: 0,
                experience: 1850,
                points: 25,
                grade: 0,
                difficulty: 0,
                slot: 0,
                elite: false,
                dust: 0,
            }),
            ..Default::default()
        },
        ..Default::default()
    };
    sqlx::query("INSERT INTO game_character_task_boards(character_id,world_id,body,committed_character_revision,cause_id,cause_ordinal) SELECT character_id,encode($2,'hex')::uuid,$3,character_revision,encode($1,'hex')::uuid,1 FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(serde_json::to_value(board)?).execute(&mut **tx).await?;
    sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) SELECT character_id,$2,$3,$4,character_revision FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(41).as_slice()).bind(task_board::TALISMAN_LIFE_LEECH).bind(task_board::QUEST).bind(task_board::TALISMAN_MAX_LEVEL).execute(&mut **tx).await?;
    Ok(())
}


async fn late_commit_keeps_target(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    (actor, session): (crate::foundation::ExactActorRef, GameSessionId),
    target: crate::foundation::ExactActorRef,
    entity: EntityRef,
) -> TestResult {
    use crate::gameplay_transport::pvp_live::faults::{Point, arm};
    use oteryn_protocol_oteryn::pvp_expert::{ExpertFightModes, ExpertMode};
    assert_eq!(owner.expert_fight_modes(actor, session, 1, ExpertFightModes {
        modes: attack::FightModes { secure: false, ..attack::FightModes::DEFAULT },
        expert: ExpertMode::RedFist,
    }).await.map_err(debug)?, attack::AttackIntentDisposition::Ok);
    assert_eq!(owner.select_attack_target(actor, session, 2, Some(entity)).await,
        attack::AttackIntentDisposition::Ok);

    let before = health(owner, target).await?;
    let mut fault = arm(Point::AfterCommit);
    let mut at = owner.owner_now();
    let mut retained = false;
    for _ in 0..8 {
        owner.refresh_attack_weapon_at(actor, session, at).await;
        owner.drain_auto_attacks_at(at).await;
        if fault.try_recv() == Ok(()) {
            retained = true;
            break;
        }
        at = at.checked_add(2_000_000).map_err(debug)?;
    }
    assert!(retained, "a production swing reached the post-COMMIT fault");
    assert_eq!(health(owner, target).await?, before);
    assert_eq!(owner.states.attack.lock().await.combat_state(actor, session, at).target,
        Some(entity), "a pending commit must preserve the held target");

    owner.drain_auto_attacks_at(at).await;
    let after = health(owner, target).await?;
    assert!(after < before, "reconciliation installs the original hit");
    {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        assert!(states.get(&runtime, actor, session).ok_or("attacker")?.has_training_to_flush(),
            "reconciliation runs the original swing's training");
    }
    owner.drain_auto_attacks_at(at).await;
    assert_eq!(health(owner, target).await?, after, "the original hit installs once");
    for _ in 0..8 {
        at = at.checked_add(2_000_000).map_err(debug)?;
        owner.refresh_attack_weapon_at(actor, session, at).await;
        owner.drain_auto_attacks_at(at).await;
        if health(owner, target).await? < after {
            return Ok(());
        }
    }
    Err("the held target did not receive a subsequent swing".into())
}

async fn splash_bounty_occurrence(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: GameSessionId,
    rat: crate::foundation::ExactActorRef,
) -> TestResult<(u64, u16)> {
    use crate::gameplay_transport::task_board::bounty_talisman::hit_bonuses;
    use oteryn_simulation_determinism::GameplayDecisionRoot;
    use sha2::{Digest, Sha256};
    let permit = owner.spell_lane_permit().await.ok_or("spell lane")?;
    let talisman = owner
        .bounty_talisman_for_session(session)
        .await
        .map_err(debug)?;
    drop(permit);
    let digest = owner
        .runtime
        .lock()
        .await
        .content_pin()
        .server_artifact_digest();
    let root = GameplayDecisionRoot::from_bytes(
        Sha256::new()
            .chain_update(digest)
            .chain_update(rat.placement_identity())
            .finalize()
            .into(),
    );
    (2..1000)
        .find_map(|command| {
            let occurrence = oteryn_gameplay_combat_rules::resolution::swing_occurrence(
                actor.placement_identity(),
                (*session.as_bytes(), command),
                0,
                b"bounty-talisman",
            );
            let [_, life] = hit_bonuses(&talisman, "oteryn:creature.rat", &root, occurrence, 0)?;
            (life > 0).then_some((command, life))
        })
        .ok_or_else(|| "no qualified bounty splash life proc".into())
}

async fn melee_fault(
    client: &mut DuplexStream,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    command_id: u64,
    payload: &[u8],
    point: crate::gameplay_transport::pvp_live::faults::Point,
) -> TestResult {
    use crate::gameplay_transport::pvp_live::faults::{Point, arm};
    let mut pending = if point == Point::AfterCommit {
        Point::SwingHolderBusy
    } else {
        point
    };
    let mut consumed = arm(pending);
    let result = command(
        client,
        command_id,
        attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
        payload,
    )
    .await?;
    assert_eq!(
        attack::decode_attack_intent_result(&result).map_err(debug)?,
        attack::AttackIntentDisposition::Ok
    );
    // The serving loop alone drives combat and reconciliation. An explicit owner
    // drain here would change the cadence and contend for the harness's single
    // database holder. Observe the real fault and lane instead.
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match consumed.try_recv() {
                Ok(()) if pending != point => {
                    // The accepted target must still swing after a busy checkout.
                    pending = point;
                    consumed = arm(point);
                }
                Ok(()) => break,
                Err(tokio::sync::oneshot::error::TryRecvError::Empty) => {
                    wait_live(client, Duration::from_millis(25)).await?;
                }
                Err(error) => return Err(error.into()),
            }
        }
        loop {
            match owner.spell_lane.acquire().await {
                Ok(permit) => {
                    drop(permit);
                    return Ok::<_, Box<dyn std::error::Error>>(());
                }
                Err(unresolved) => drop(unresolved),
            }
            wait_live(client, Duration::from_millis(25)).await?;
        }
    })
    .await
    .map_err(|_| format!("live melee did not reach and reconcile {point:?}"))??;
    Ok(())
}

async fn seed_protective_charges(
    h: &Harness,
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
    for (item, slot, source) in [(180, 7_i16, 3081), (183, 8_i16, 3048)] {
        let policy = native.item_policy_for_source_id(source).ok_or("charged protection")?;
        let definition = &policy.record().production_definition;
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,$4,1,1,encode($5,'hex')::uuid)")
            .bind(id(item).as_slice()).bind(id(42).as_slice()).bind(&definition.production_key).bind(&definition.revision_ref).bind(id(item+1).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_character_equipment_slots(character_id,slot,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid,encode($4,'hex')::uuid,encode($5,'hex')::uuid)")
            .bind(id(101).as_slice()).bind(slot).bind(id(item).as_slice()).bind(id(42).as_slice()).bind(id(item+2).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_timed_states(item_instance_id,charges,state_revision) VALUES(encode($1,'hex')::uuid,2,1)")
            .bind(id(item).as_slice()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn protective_charges(h: &Harness) -> TestResult<Vec<(i16, i32, bool)>> {
    Ok(sqlx::query_as(
        "SELECT i.lifecycle,t.charges,EXISTS(SELECT 1 FROM game_character_equipment_slots s WHERE s.item_instance_id=i.item_instance_id) FROM game_item_instances i JOIN game_item_timed_states t USING(item_instance_id) WHERE item_instance_id IN(encode($1,'hex')::uuid,encode($2,'hex')::uuid) ORDER BY item_instance_id",
    ).bind(id(180).as_slice()).bind(id(183).as_slice()).fetch_all(&h.pool).await?)
}

pub(super) fn scenario(mode: i16) -> TestResult {
    // One mechanic uses one database bootstrap at a time on the owner's shared cluster.
    static CASES: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _case = CASES
        .lock()
        .map_err(|_| "PvP test bootstrap gate poisoned")?;
    run(async move |admin| {
        let mut h =
            Harness::create_with_admission_seed(admin, "pvp_live_wire", false, false).await?;
        prepare_current_session(&h).await?;
        h.seed_pvp_target().await?;
        observer::admit(&h).await?;
        let splash = match mode {
            16 => Some(SplashCase::LatePayment),
            28 => Some(SplashCase::BusyHolder),
            30 => Some(SplashCase::FullLedger),
            31 => Some(SplashCase::FullAggression),
            17..=26 | 32..=34 | 37..=38 | 40..=46 | 48..=60 => Some(SplashCase::LatePayment),
            _ => None,
        };
        if splash.is_some() {
            admit_splash_shooter(&h).await?;
        }
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let source = include_bytes!(
            "../../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
        );
        let bundle_fixture = matches!(mode, 5 | 6 | 15);
        let (controller, pin) = production_generation_with_source(
            world,
            "content-1",
            (!bundle_fixture).then_some(source.as_slice()),
        )?;
        let active = controller.active().ok_or("active")?;
        let native = active.native_gameplay().ok_or("native")?;
        let bundle = if bundle_fixture {
            Some(bundle_fixture::world(world, mode == 5)?)
        } else {
            None
        };
        let cells = bundle
            .as_ref()
            .map(|bundle| {
                bundle
                    .movement_cells(pin.qualified_room().movement_cells())
                    .map_err(debug)
            })
            .transpose()?;
        let floor = if bundle_fixture { 7 } else { -7 };
        let room = match (&bundle, &cells) {
            (Some(bundle), Some(cells)) => pin
                .qualified_room()
                .bundle_view(
                    cells.clone(),
                    bundle.frame_binding_digest(world),
                    bundle.map_revision_digest(),
                    crate::content::NativeEntryStart { x: 2, y: 11, floor },
                )
                .ok_or("bundle combat room")?,
            _ => pin.qualified_room().clone(),
        };
        let cp = ChannelContentPin::from_activation(
            world,
            1,
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            room.frame_binding().digest(),
            room.map_revision_digest(),
            (2, if mode == 4 { 0 } else { 11 }, floor),
        );
        let mut deps = if splash.is_some() || matches!(mode, 36 | 39) {
            // Two shooters, an unarmoured victim, a rat and spawn admission headroom.
            Dependencies::with_content_and_capacity(
                cp.clone(),
                room.clone(),
                native.spell_book().clone(),
                7,
            )?
        } else {
            Dependencies::with_content(cp.clone(), room.clone(), native.spell_book().clone())?
        };
        if mode == 13 {
            let mut runtime = crate::foundation::ChannelRuntimeV1::from_committed_assignment(
                world,
                deps.admitted.channel_id,
                crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
                1,
                1,
                1,
                "runtime-scope-assignment:1",
                3,
                cp,
            )
            .map_err(debug)?;
            let reservation = runtime
                .reserve_fresh_session(deps.admitted.game_session_id)
                .map_err(debug)?;
            assert_eq!(
                runtime.commit_fresh_session(reservation).map_err(debug)?,
                deps.actor
            );
            deps.runtime = tokio::sync::Mutex::new(runtime);
        }
        deps.combat_room = Some(room);
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        if let Some(cells) = cells.as_ref() {
            owner.movement_cells = (cells).into();
        }
        if mode == 15 {
            // Player-origin ticks use the fenced field owner and its bundle capability floor.
            owner.required_capabilities =
                crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
                    &[11, 30],
                    crate::foundation::RuntimeScopeRefV1::channel(world, deps.admitted.channel_id),
                    1,
                    "policy-1",
                    owner.offered_capabilities(),
                )
                .map_err(debug)?;
        }
        let mut admitted = deps.admitted;
        let actor = deps.actor;
        let session = admitted.game_session_id;
        owner.admit_progression_session(&mut admitted).await;
        let progression = owner.progression_binding(session).ok_or("progression")?;
        let formula = native.training_formula().ok_or("formula")?;
        let druid =
            convert_vocation(formula, &DurableBuildState::default(), "druid").map_err(debug)?;
        h.root
            .commit_character_build(
                &authority,
                &h.node,
                current_fence(&owner, session).await?,
                BuildChangeRequest {
                    occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                    cause: BuildCause::VocationChoice,
                    before: DurableBuildState::default(),
                    after: druid.clone(),
                    pruned_stance: None,
                },
                formula,
            )
            .await
            .map_err(debug)?;
        h.root
            .commit_character_experience(
                &authority,
                &h.node,
                current_fence(&owner, session).await?,
                ExperienceAwardRequest {
                    occurrence: ExperienceRewardOccurrence::from_bytes(id(91)).map_err(debug)?,
                    amount: oteryn_simulation_determinism::ExactI64::new(98_800),
                    context: progression.context.clone(),
                    policy_revision: progression.policy_revision.clone(),
                    reward_revision: progression.reward_revision.clone(),
                    policy: progression.policy.clone(),
                },
            )
            .await
            .map_err(debug)?;
        {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .initialize_first_entry_position(actor)
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(
                    actor,
                    session,
                    CharacterLease::new(
                        crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                        2,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
            let mut states = owner.states.spell_states.lock().await;
            assert!(
                states
                    .initialize(
                        &runtime,
                        actor,
                        session,
                        crate::spell::cast::CharacterCastFacts {
                            level: 20,
                            ..crate::gameplay_transport::actor_spell::tests::FACTS
                        },
                        (0, 0),
                        owner.owner_now()
                    )
                    .is_some()
            );
            assert!(states.load_owned_build(&runtime, actor, session, &druid));
            states
                .get_mut(&runtime, actor, session)
                .ok_or("caster")?
                .enable_owned_training(&druid, formula)
                .map_err(debug)?;
        }
        let target = observer::initialize(&deps, &owner).await?;
        let target_session = GameSessionId::decode(&id(110)).map_err(debug)?;
        let mut target_admitted = admitted;
        target_admitted.game_session_id = target_session;
        target_admitted.runtime_actor = Some(target);
        owner.admit_progression_session(&mut target_admitted).await;
        {
            let mut runtime = deps.runtime.lock().await;
            let before = runtime.read_actor_position(target).map_err(debug)?;
            runtime
                .borrow_movement_position()
                .commit_cardinal(
                    before,
                    MovementLocalPosition {
                        x: 1,
                        y: if mode == 4 { 0 } else { 11 },
                        floor,
                    },
                )
                .map_err(debug)?;
        }
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1),(encode($2,'hex')::uuid,1)").bind(id(41).as_slice()).bind(id(101).as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')").bind(id(42).as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,'policy-1',$2,8,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'pvp-live-fixture')").bind(id(42).as_slice()).bind(if mode==1 || mode==12 {1_i16}else if mode==8 {3_i16}else{2_i16}).execute(&h.pool).await?;
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(session)
                .await?
                .0;
        admitted.item_fence = item_fence_of(current);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            if mode == 9 {
                &[6, 17, 21][..]
            } else if mode == 15 {
                &[4, 6, 11, 15, 17, 18, 21, 30, 87][..]
            } else {
                &[6, 17, 21, 87][..]
            },
        )
        .ok_or("capabilities")?;
        let entity = {
            let runtime = deps.runtime.lock().await;
            let p = runtime
                .visible_entities()
                .players
                .into_iter()
                .find(|p| p.actor == target)
                .ok_or("visible player")?;
            EntityRef {
                identity: target.placement_identity(),
                generation: p.generation,
            }
        };
        if matches!(mode, 15 | 29 | 35..=36 | 39 | 47) || splash.is_some() {
            wait_for_login_protection_to_expire(&h.pool, session).await?;
        }
        if let Some(case) = splash {
            let second_shooter =
                observer::initialize_peer(&deps, &owner, SPLASH_SECOND_SHOOTER, SPLASH_SECOND_SESSION)
                    .await?;
            let second_session = GameSessionId::decode(&id(SPLASH_SECOND_SESSION)).map_err(debug)?;
            if mode == 28 {
                seed_protective_charges(&h, native).await?;
            }
            paid_splash(
                &h,
                &owner,
                (actor, session),
                (target, target_session),
                (second_shooter, second_session),
                native,
                (case, mode),
            )
            .await?;
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            return Ok(());
        }
        if mode == 29 {
            late_commit_keeps_target(&owner, (actor, session), target, entity).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            return Ok(());
        }
        if mode == 27 {
            seed_protective_charges(&h, native).await?;
        }
        if matches!(mode, 35 | 36 | 39 | 47) {
            melee_pvp_controls(&h, &owner, (actor, session), (target, target_session), entity, native, mode).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            return Ok(());
        }
        let original_health = health(&owner, target).await?;
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let serving = async { serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await };
        let driving = async {
            let mut snapshot_body = Vec::new();
            loop {
                let f = super::item_look_fixtures::read_frame(&mut client).await?;
                let env = decode_wire_envelope(&f).map_err(debug)?;
                if env.message_type() == MessageType::SnapshotChunk {
                    let (_, bytes) =
                        oteryn_protocol_oteryn::decode_snapshot_chunk_framing(env.payload())
                            .map_err(debug)?;
                    snapshot_body.extend_from_slice(bytes);
                }
                if env.message_type() == MessageType::SnapshotCommit {
                    break;
                }
            }
            if (7..17).contains(&mode) {
                let domains =
                    oteryn_protocol_oteryn::decode_snapshot_body(&snapshot_body).map_err(debug)?;
                let expert = domains.iter().find(|d| d.domain_id == 52);
                assert_eq!(expert.is_some(), mode != 9);
                if let Some(domain) = expert {
                    let state = oteryn_protocol_oteryn::pvp_expert::decode_expert_fight_modes(
                        domain.payload,
                    )
                    .map_err(debug)?;
                    let combat = domains
                        .iter()
                        .find(|d| d.domain_id == 10)
                        .ok_or("combat snapshot")?;
                    let combat =
                        attack::decode_actor_combat_state(combat.payload).map_err(debug)?;
                    assert_eq!(
                        combat.modes, state.modes,
                        "domain 10 and 52 share one mode tuple"
                    );
                    assert_eq!(
                        state.expert,
                        if mode == 8 {
                            oteryn_protocol_oteryn::pvp_expert::ExpertMode::RedFist
                        } else {
                            oteryn_protocol_oteryn::pvp_expert::ExpertMode::Dove
                        }
                    );
                }
            }
            if (7..17).contains(&mode) {
                expert_cases::drive(
                    &mut client,
                    &owner,
                    &h.pool,
                    actor,
                    target,
                    session,
                    entity,
                    mode,
                )
                .await?;
                client.shutdown().await?;
                return Ok::<_, Box<dyn std::error::Error>>(());
            }
            let target_command = if !matches!(mode, 2 | 6 | 27) {
                let result = command(
                    &mut client,
                    1,
                    attack::COMMAND_TYPE_FIGHT_MODES_INTENT,
                    &attack::encode_fight_modes_intent(&attack::FightModes {
                        secure: false,
                        ..attack::FightModes::DEFAULT
                    }),
                )
                .await?;
                assert_eq!(
                    attack::decode_attack_intent_result(&result).map_err(debug)?,
                    attack::AttackIntentDisposition::Ok
                );
                wait_live(&mut client, Duration::from_secs(10)).await?;
                2
            } else {
                1
            };
            let payload = attack::encode_attack_target_intent(Some(&entity)).map_err(debug)?;
            // Secure mode or post-login immunity (and Optional World) refuses with no harm.
            let result = command(
                &mut client,
                target_command,
                attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
                &payload,
            )
            .await?;
            assert_eq!(
                attack::decode_attack_intent_result(&result).map_err(debug)?,
                attack::AttackIntentDisposition::Rejected
            );
            if !matches!(mode, 2 | 6 | 27) {
                client.shutdown().await?;
                return Ok::<_, Box<dyn std::error::Error>>(());
            }
            let modes = attack::FightModes {
                secure: false,
                ..attack::FightModes::DEFAULT
            };
            let result = command(
                &mut client,
                2,
                oteryn_protocol_oteryn::pvp_expert::COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT,
                &oteryn_protocol_oteryn::pvp_expert::encode_expert_fight_modes(
                    &oteryn_protocol_oteryn::pvp_expert::ExpertFightModes {
                        modes,
                        expert: oteryn_protocol_oteryn::pvp_expert::ExpertMode::RedFist,
                    },
                ),
            )
            .await?;
            assert_eq!(
                attack::decode_attack_intent_result(&result).map_err(debug)?,
                attack::AttackIntentDisposition::Ok
            );
            wait_live(&mut client, Duration::from_secs(10)).await?;
            use crate::gameplay_transport::pvp_live::faults::Point;
            melee_fault(&mut client, &owner, 3, &payload, Point::BeforeCommit).await?;
            assert_eq!(health(&owner, target).await?, original_health);
            let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_pvp_harm")
                .fetch_one(&h.pool)
                .await?;
            assert_eq!(count, 0, "a rolled-back attempt leaves no durable harm");
            let forfeited: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_pvp_state WHERE character_id=encode($1,'hex')::uuid AND adventurer_forfeited)")
                .bind(id(41).as_slice()).fetch_one(&h.pool).await?;
            assert!(
                !forfeited,
                "rolled-back aggression keeps Adventurer's Blessing"
            );
            if mode == 27 {
                assert_eq!(protective_charges(&h).await?, vec![(1, 2, true); 2]);
                melee_fault(&mut client, &owner, 4, &payload, Point::AfterCommit).await?;
                assert_eq!(protective_charges(&h).await?, vec![(1, 1, true); 2]);
                assert_eq!(health(&owner, target).await?, original_health, "the two items fully absorb the swing");
                melee_fault(&mut client, &owner, 5, &payload, Point::AfterCommit).await?;
                assert_eq!(protective_charges(&h).await?, vec![(2, 1, false); 2]);
                let receipts: (i64, i64) = sqlx::query_as(
                    "SELECT count(*), count(DISTINCT (w.game_session_id,w.command_id,w.ordinal)) FROM game_pvp_swing_charge_writes w JOIN game_character_pvp_harm h USING(game_session_id,command_id,ordinal,victim) WHERE h.created_xact_id=w.created_xact_id AND h.damage=0",
                ).fetch_one(&h.pool).await?;
                assert_eq!(receipts, (4, 2));
                let revision: String = sqlx::query_scalar("SELECT revision::text FROM game_character_equipment_state WHERE character_id=encode($1,'hex')::uuid")
                    .bind(id(101).as_slice()).fetch_one(&h.pool).await?;
                assert_eq!(revision, "3", "both expiries update the equipment projection");
                assert!(owner.take_newhaven_inventory_changed(target_session));
                assert!(!owner.take_newhaven_inventory_changed(target_session));
                assert!(
                    owner.observe_character_equipment(target, target_session).await
                        .ok_or("fenced equipment after combat expiry")?.is_empty()
                );
                let published: bool = sqlx::query_scalar(
                    "SELECT COALESCE((SELECT payload->0->'slots' @> '[{\"slot\":\"Ring\"}]'::jsonb OR payload->0->'slots' @> '[{\"slot\":\"Necklace\"}]'::jsonb FROM game_public_v2_heads WHERE family='character_equipment' AND world_id='' AND subject=encode($1,'hex')::uuid::text), true)",
                ).bind(id(101).as_slice()).fetch_one(&h.pool).await?;
                assert!(!published, "the public equipment capture observes both slot removals");
                melee_fault(&mut client, &owner, 6, &payload, Point::AfterCommit).await?;
                assert!(health(&owner, target).await? < original_health, "a subsequent swing no longer sees the spent protection");
                client.shutdown().await?;
                return Ok::<_, Box<dyn std::error::Error>>(());
            }
            melee_fault(&mut client, &owner, 4, &payload, Point::AfterCommit).await?;
            assert!(
                health(&owner, target).await? < original_health,
                "live melee changes player HP"
            );
            let forfeiture: (bool, bool) = sqlx::query_as("SELECT (SELECT adventurer_forfeited FROM game_character_pvp_state WHERE character_id=encode($1,'hex')::uuid), (SELECT adventurer_forfeited FROM game_character_pvp_state WHERE character_id=encode($2,'hex')::uuid)")
                .bind(id(41).as_slice()).bind(id(101).as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(
                forfeiture,
                (true, false),
                "first aggression forfeits only the attacker's Adventurer's Blessing"
            );
            let before_hold = health(&owner, target).await?;
            let result = command(
                &mut client,
                5,
                attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
                &payload,
            )
            .await?;
            assert_eq!(
                attack::decode_attack_intent_result(&result).map_err(debug)?,
                attack::AttackIntentDisposition::Ok
            );
            tokio::time::timeout(Duration::from_secs(6), async {
                loop {
                    let hits: i64 = sqlx::query_scalar(
                        "SELECT count(DISTINCT ordinal) FROM game_character_pvp_harm WHERE command_id=5 AND damage>0",
                    )
                    .fetch_one(&h.pool)
                    .await?;
                    if hits >= 2 {
                        return Ok::<_, Box<dyn std::error::Error>>(());
                    }
                    wait_live(&mut client, Duration::from_millis(25)).await?;
                }
            })
            .await
            .map_err(|_| "held ATTACK did not commit two distinct melee swings")??;
            assert!(health(&owner, target).await? < before_hold);
            let result = command(
                &mut client,
                6,
                attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
                &attack::encode_attack_target_intent(None).map_err(debug)?,
            )
            .await?;
            assert_eq!(
                attack::decode_attack_intent_result(&result).map_err(debug)?,
                attack::AttackIntentDisposition::Ok
            );
            let spell = (1..=deps.spells.source_len())
                .find_map(|i| {
                    std::num::NonZeroU32::new(u32::try_from(i).ok()?).filter(|i| {
                        deps.spells.source_indexed(*i).is_some_and(|(s, active)| {
                            active && s.key == "candidate:spell/flame_strike"
                        })
                    })
                })
                .ok_or("flame strike")?;
            let before = health(&owner, target).await?;
            let cast = actor_spell::SpellCastIntent {
                spell,
                target: actor_spell::SpellTarget::Position(actor_spell::SpellTargetPosition {
                    x: 1,
                    y: 11,
                    floor: floor.abs(),
                }),
                aim_at_target: true,
            };
            let result = command(
                &mut client,
                7,
                actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
                &actor_spell::encode_spell_cast_intent(&cast),
            )
            .await?;
            assert_eq!(
                actor_spell::decode_spell_cast_result(&result).map_err(debug)?,
                actor_spell::SpellCastDisposition::Cast
            );
            assert!(
                health(&owner, target).await? < before,
                "real spell dispatch damages the player"
            );
            // The real root has one holder. Wait for the cadence's current pass to return it.
            let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
            while !owner.refresh_pvp_locks(actor, session).await {
                if tokio::time::Instant::now() >= deadline {
                    return Err("PvP lock refresh did not obtain the durability holder".into());
                }
                wait_live(&mut client, Duration::from_millis(25)).await?;
            }
            let result = command(
                &mut client,
                8,
                oteryn_protocol_oteryn::logout::COMMAND_TYPE_LOGOUT_INTENT,
                &[],
            )
            .await?;
            assert!(matches!(
                oteryn_protocol_oteryn::logout::decode_logout_result(&result).map_err(debug)?,
                oteryn_protocol_oteryn::logout::LogoutResult::InFight { .. }
            ));
            // A retained compact contributor must accept a later real hit without
            // deleting its unexpired identity (migration 0081's retention guard).
            sqlx::query("UPDATE game_character_pvp_ledger SET compact=true,compact_kind=1,buckets='[]'::jsonb WHERE victim_character_id=encode($1,'hex')::uuid AND contributor_character_id=encode($2,'hex')::uuid")
                .bind(id(101).as_slice()).bind(id(41).as_slice()).execute(&h.pool).await?;
            {
                let mut states = owner.states.spell_states.lock().await;
                crate::gameplay_transport::actor_spell::tests::wound(
                    &mut states,
                    target,
                    target_session,
                    1,
                );
            }
            wait_live(&mut client, Duration::from_secs(2)).await?;
            let result = command(
                &mut client,
                9,
                actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
                &actor_spell::encode_spell_cast_intent(&cast),
            )
            .await?;
            assert_eq!(
                actor_spell::decode_spell_cast_result(&result).map_err(debug)?,
                actor_spell::SpellCastDisposition::Cast
            );
            let compact: bool = sqlx::query_scalar("SELECT compact AND compact_kind=1 FROM game_character_pvp_ledger WHERE victim_character_id=encode($1,'hex')::uuid AND contributor_character_id=encode($2,'hex')::uuid")
                .bind(id(101).as_slice()).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
            assert!(
                compact,
                "a live hit preserves the compact Damage contributor"
            );
            let death = {
                let runtime = owner.runtime.lock().await;
                let states = owner.states.spell_states.lock().await;
                states
                    .player_death(&runtime, target, target_session)
                    .ok_or("PvP lethal hit records death")?
            };
            assert_eq!(
                settle_death_when_ready(&owner, target, target_session, death).await?,
                crate::gameplay_transport::SessionDeath::Durable
            );
            assert_eq!(
                settle_death_when_ready(&owner, target, target_session, death).await?,
                crate::gameplay_transport::SessionDeath::Durable
            );
            // SESSION-INGRESS-1 replays the latest retained CommandId from its durable
            // receipt instead of re-executing the cast after death.
            let harm_before: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_character_pvp_harm")
                    .fetch_one(&h.pool)
                    .await?;
            let frame = test_command(
                9,
                actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
                &actor_spell::encode_spell_cast_intent(&cast),
            );
            client.write_u32(u32::try_from(frame.len())?).await?;
            client.write_all(&frame).await?;
            loop {
                let f = super::item_look_fixtures::read_frame(&mut client).await?;
                let env = decode_wire_envelope(&f).map_err(debug)?;
                if env.message_type() == MessageType::LivenessProbe {
                    ack(&mut client, env.payload()).await?;
                }
                if env.message_type() == MessageType::CommandResult {
                    let replay = decode_command_result(env.payload()).map_err(debug)?;
                    assert_eq!(replay.command_id, 9);
                    assert_eq!(replay.status, CommandStatus::DuplicateReplay);
                    assert_eq!(
                        actor_spell::decode_spell_cast_result(replay.payload).map_err(debug)?,
                        actor_spell::SpellCastDisposition::Cast
                    );
                    break;
                }
            }
            let harm_after: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_character_pvp_harm")
                    .fetch_one(&h.pool)
                    .await?;
            assert_eq!(
                harm_after, harm_before,
                "a replayed cast writes no new harm"
            );
            client.shutdown().await?;
            Ok(())
        };
        let (_, result) =
            tokio::time::timeout(Duration::from_secs(45), join_two(serving, driving)).await?;
        result?;
        let receipt_count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_pvp_harm")
            .fetch_one(&h.pool)
            .await?;
        if mode == 27 {
            assert!(receipt_count >= 2);
        } else if matches!(mode, 7 | 11 | 13..=15) {
            assert!(receipt_count > 0);
            assert!(health(&owner, target).await? < original_health);
        } else if mode != 2 && mode != 6 {
            assert_eq!(receipt_count, 0);
            assert_eq!(health(&owner, target).await?, original_health);
        } else {
            assert!(receipt_count >= 2);
            let points:i64=sqlx::query_scalar("SELECT count(*) FROM game_character_unjustified_points WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(
                points, 1,
                "the live ledger feeds the existing death transaction once"
            );
            // Death may extend a contributor's lock after its local ordinary hit expires.
            *crate::gameplay_transport::pvp_live::lock_mut(
                &mut *owner.states.spell_states.lock().await,
                actor,
                session,
            ) = Default::default();
            assert!(
                owner
                    .hold_step_within(actor, session, Duration::from_millis(1))
                    .await
            );
        }
        let reload_fence = current_fence(&owner, session).await?;
        drop(owner);
        drop(authority);
        drop(seal);
        if mode == 2 || mode == 6 {
            h.restart_appearance_root().await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let a = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let stored = h
                .root
                .read_pvp_state(&a, &h.node, reload_fence)
                .await
                .map_err(debug)?
                .ok_or("reloaded state")?;
            assert!(stored.logout_block_remaining_ms.is_some());
            assert!(stored.pz_block_remaining_ms.is_some());
            assert!(stored.kill_block_remaining_ms.is_some());
            let reloaded = deps.owner(&h, &a);
            assert!(reloaded.refresh_pvp_locks(actor, session).await);
            assert!(crate::gameplay_transport::pvp_live::logout_blocked(
                &*reloaded.states.spell_states.lock().await,
                actor,
                session,
                reloaded.owner_now()
            ));
        }
        h.cleanup().await
    })
}

async fn mark_pvp_target(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, target: u8) -> TestResult {
    sqlx::query("INSERT INTO game_character_pvp_state(character_id,world_id,white_skull_until) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,clock_timestamp()+interval '1 hour')")
        .bind(id(target).as_slice()).bind(id(42).as_slice()).execute(&mut **tx).await?;
    Ok(())
}

async fn seed_group_retaliation(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    generation: u64,
    aggressor: crate::foundation::ExactActorRef,
    ally: crate::foundation::ExactActorRef,
) -> TestResult {
    sqlx::query("INSERT INTO game_parties(party_id,world_id,leader_character_id,revision,next_seq) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,3)")
        .bind(id(80).as_slice()).bind(id(42).as_slice()).bind(id(41).as_slice()).execute(&mut **tx).await?;
    sqlx::query("INSERT INTO game_party_members(character_id,party_id,seq,presence_state,presence_channel_id) VALUES(encode($1,'hex')::uuid,encode($3,'hex')::uuid,1,1,encode($4,'hex')::uuid),(encode($2,'hex')::uuid,encode($3,'hex')::uuid,2,1,encode($4,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(SPLASH_SECOND_SHOOTER).as_slice()).bind(id(80).as_slice()).bind(id(43).as_slice()).execute(&mut **tx).await?;
    sqlx::query("INSERT INTO game_character_pvp_aggression(attacker,target,until_at,scope_generation,attacker_placement,target_placement) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,clock_timestamp()+interval '1 hour',$3::text::numeric,$4,$5)")
        .bind(id(101).as_slice()).bind(id(SPLASH_SECOND_SHOOTER).as_slice()).bind(generation.to_string())
        .bind(aggressor.placement_identity().as_slice()).bind(ally.placement_identity().as_slice()).execute(&mut **tx).await?;
    Ok(())
}

async fn melee_pvp_controls(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    (actor, session): (crate::foundation::ExactActorRef, GameSessionId),
    (victim, victim_session): (crate::foundation::ExactActorRef, GameSessionId),
    victim_ref: EntityRef,
    content: &crate::content::native_gameplay::NativeGameplayState,
    mode: i16,
) -> TestResult {
    use crate::gameplay_transport::attack::io_test::{self, Phase};
    use oteryn_gameplay_combat_rules::attack::{AttackConstants, formulas::DefenceSource};
    use oteryn_gameplay_combat_rules::resolution::{
        equipped_offence::EquippedOffence, player_defence::HandDefence,
    };
    use oteryn_protocol_oteryn::pvp_expert::{ExpertFightModes, ExpertMode};

    let cleave = matches!(mode, 36 | 39);
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
    sqlx::raw_sql(sqlx::AssertSqlSafe(crate::durability::item_fee_burn::test_support::item(
        70, "oteryn:item.tibia.i3264", "definition-r1", 1,
    ))).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,6,encode($3,'hex')::uuid,encode($3,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(id(70).as_slice()).execute(&mut *tx).await?;
    if cleave {
        mark_pvp_target(&mut tx, 101).await?;
    }
    tx.commit().await?;
    assert_eq!(owner.expert_fight_modes(actor, session, 1, ExpertFightModes {
        modes: attack::FightModes { secure: false, ..attack::FightModes::DEFAULT },
        expert: ExpertMode::RedFist,
    }).await.map_err(debug)?, attack::AttackIntentDisposition::Ok);
    let target = if cleave {
        let mut runtime = owner.runtime.lock().await;
        runtime.install_companion_policies(content.policies().clone()).map_err(debug)?;
        let at = runtime.read_actor_position(actor).map_err(debug)?.position();
        let health = if mode == 39 { 1 } else { 10_000 };
        let spawn_hp = u64::try_from(runtime.companion_policy("oteryn:creature.rat").map_err(debug)?.maximum_health)?;
        runtime.realize_activation_spawns(vec![(
            vec![(at.x - 1, at.y + 1, at.floor)], 60_000, 0,
            "oteryn:creature.rat".into(), spawn_hp,
        )]).map_err(debug)?;
        let visible = runtime.visible_entities();
        let rat = visible.creatures.first().ok_or("cleave primary")?;
        runtime.set_test_creature_health(rat.actor, health).map_err(debug)?;
        EntityRef { identity: rat.actor.placement_identity(), generation: rat.generation }
    } else {
        victim_ref
    };
    assert_eq!(owner.select_attack_target(actor, session, 2, Some(target)).await, attack::AttackIntentDisposition::Ok);
    owner.refresh_attack_weapon(actor, session).await;
    let now = owner.owner_now();
    {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let shooter = states.get_mut(&runtime, actor, session).ok_or("melee source")?;
        shooter.facts.level = 200;
        if cleave {
            shooter.install_equipped_offence(EquippedOffence {
                cleave: 10_000, ..EquippedOffence::default()
            });
        } else {
            states.get_mut(&runtime, victim, victim_session).ok_or("melee victim")?
                .install_equipped_defence(Some(HandDefence {
                    source: DefenceSource::Fist, value: if mode == 47 { 10_000 } else { 7 }, skill_index: Some(0),
                }));
            let mut attack = owner.states.attack.lock().await;
            let constants = AttackConstants::checked_in().ok_or("attack constants")?;
            for _ in 1..constants.block.max_blocks {
                assert!(attack.take_player_block(&runtime, victim, victim_session, now).is_some());
            }
        }
    }
    let before = health(owner, victim).await?;
    if mode == 39 {
        owner.drain_auto_attacks_at(now).await;
        assert!(health(owner, victim).await? < before, "lethal cleave primary leaves the player impact pending");
        return Ok(());
    }
    let phase = match mode {
        36 => Phase::CleaveLegality,
        47 => Phase::PvpQualification,
        _ => Phase::PvpFinal,
    };
    let (entered, resume) = io_test::arm(phase);
    let mut switch_hold = None;
    let (_, changed) = tokio::join!(owner.drain_auto_attacks_at(now), async {
        let observed = tokio::time::timeout(Duration::from_secs(5), entered.notified()).await;
        if mode == 47 {
            let hold = owner.states.player_trades.hold_for_switch(victim_session);
            resume.notify_one();
            observed?;
            switch_hold = Some(hold.map_err(debug)?);
        } else {
            let result = owner.set_fight_modes(actor, session, attack::FightModes {
                secure: true, ..attack::FightModes::DEFAULT
            }).await;
            resume.notify_one();
            observed?;
            assert_eq!(result, attack::AttackIntentDisposition::Ok);
        }
        Ok::<(), Box<dyn std::error::Error>>(())
    });
    changed?;
    drop(switch_hold);
    assert_eq!(health(owner, victim).await?, before, "the swing must refuse the player");
    if !cleave {
        let runtime = owner.runtime.lock().await;
        let mut attack = owner.states.attack.lock().await;
        assert!(attack.take_player_block(&runtime, victim, victim_session, now).is_some(), "refused melee leaves the last block available to the next hit");
    }
    Ok(())
}

async fn peer_health(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: GameSessionId,
) -> TestResult<u32> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    Ok(states.get(&runtime, actor, session).ok_or("peer state")?.vitals().health)
}
