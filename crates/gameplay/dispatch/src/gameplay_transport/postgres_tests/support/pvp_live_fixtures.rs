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
use crate::gameplay_transport::tcp_tls::{FrameReader, write_frame};

use oteryn_gameplay_combat_rules::resolution::MeleeSkill;

use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

use oteryn_protocol_oteryn::{CommandStatus, actor_spell, attack, decode_command_result};

use std::time::Duration;

#[path = "pvp_live/bundle_fixture.rs"]
mod bundle_fixture;

#[path = "pvp_live/energy_beam.rs"]
mod energy_beam;

#[path = "pvp_live/expert_cases.rs"]
mod expert_cases;

#[path = "pvp_live/melee_presentation.rs"]
mod melee_presentation;

#[path = "pvp_live/amulet_io.rs"]
mod amulet_io;

use tokio::io::{AsyncWriteExt, DuplexStream};

pub(super) const GEARED_OPEN: i16 = 22;
pub(super) const GEARED_OPTIONAL: i16 = 23;

const MELEE_FAULT_TIMEOUT: Duration = Duration::from_secs(45);
const DURABILITY_RETRY_TIMEOUT: Duration = Duration::from_secs(30);
const READINESS_POLL: Duration = Duration::from_millis(25);
const HELD_ATTACK_RECEIPT_TIMEOUT: Duration = Duration::from_secs(30);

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

struct LiveClient {
    stream: DuplexStream,
    frames: FrameReader,
}

impl LiveClient {
    fn new(stream: DuplexStream) -> Self {
        Self {
            stream,
            frames: FrameReader::default(),
        }
    }

    async fn read_frame(&mut self) -> TestResult<Vec<u8>> {
        Ok(self.frames.next(&mut self.stream).await?)
    }

    async fn wait_for<T>(&mut self, condition: impl Future<Output = TestResult<T>>) -> TestResult<T> {
        let mut condition = std::pin::pin!(condition);
        loop {
            // Keep frame progress across wakeups. Once a probe is read, finish its ACK
            // before polling the condition again.
            let frame = tokio::select! {
                biased;
                result = &mut condition => return result,
                frame = self.read_frame() => frame?,
            };
            let env = decode_wire_envelope(&frame).map_err(debug)?;
            if env.message_type() == MessageType::LivenessProbe {
                ack(self, env.payload()).await?;
            }
        }
    }
}

async fn command(
    client: &mut LiveClient,
    id: u64,
    kind: u32,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    command_observing(client, id, kind, payload, |_| Ok(())).await
}

async fn command_observing(
    client: &mut LiveClient,
    id: u64,
    kind: u32,
    payload: &[u8],
    mut observe: impl FnMut(oteryn_protocol_oteryn::WireEnvelopeView<'_>) -> TestResult,
) -> TestResult<Vec<u8>> {
    write_frame(&mut client.stream, &test_command(id, kind, payload)).await?;
    loop {
        let frame = client.read_frame().await?;
        let env = decode_wire_envelope(&frame).map_err(debug)?;
        if env.message_type() == MessageType::LivenessProbe {
            ack(client, env.payload()).await?;
        }
        observe(env)?;
        if env.message_type() == MessageType::CommandResult {
            let result = decode_command_result(env.payload()).map_err(debug)?;
            assert_eq!(result.command_id, id);
            return Ok(result.payload.to_vec());
        }
    }
}

async fn ack(client: &mut LiveClient, payload: &[u8]) -> TestResult {
    let id = oteryn_protocol_oteryn::decode_liveness_probe(payload).map_err(debug)?;
    let frame = oteryn_protocol_oteryn::encode_liveness_ack(1, id, 0).map_err(debug)?;
    write_frame(&mut client.stream, &frame).await?;
    Ok(())
}

async fn wait_live(client: &mut LiveClient, duration: Duration) -> TestResult {
    client
        .wait_for(async {
            tokio::time::sleep(duration).await;
            Ok(())
        })
        .await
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
    Ok(tokio::time::timeout(DURABILITY_RETRY_TIMEOUT, async {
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
    ChangeImpactModes,
    SoulWarPeer,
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

async fn paid_splash(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    (actor, session): (crate::foundation::ExactActorRef, GameSessionId),
    (victim, _victim_session): (crate::foundation::ExactActorRef, GameSessionId),
    (second_shooter, second_session): (crate::foundation::ExactActorRef, GameSessionId),
    content: &crate::content::native_gameplay::NativeGameplayState,
    case: SplashCase,
) -> TestResult {
    use oteryn_protocol_oteryn::pvp_expert::{ExpertFightModes, ExpertMode};

    let splash_ammo = if matches!(case, SplashCase::FullLedger) {
        // Isolate the capped victim. The peer must still be able to aim at the
        // rat after the paid splash, but must stand beyond Diamond's blast.
        let mut runtime = owner.runtime.lock().await;
        for y in 12..=15 {
            let before = runtime.read_actor_position(second_shooter).map_err(debug)?;
            runtime
                .borrow_movement_position()
                .commit_cardinal(before, MovementLocalPosition { y, ..before.position() })
                .map_err(debug)?;
        }
        // Diamond's level-based minimum keeps the unarmoured victim's hit
        // positive so it reaches the contributor ledger.
        owner
            .states
            .spell_states
            .lock()
            .await
            .get_mut(&runtime, actor, session)
            .ok_or("splash shooter state")?
            .facts
            .level = 150;
        35901
    } else {
        3449
    };
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
    for (character, weapon, projectile, ammo) in
        [(41, 70, 71, splash_ammo), (SPLASH_SECOND_SHOOTER, 72, 73, 3447)]
    {
        for (seed, item, count, slot) in [(weapon, 3350, 1, 6_i16), (projectile, ammo, 10, 10)] {
            sqlx::raw_sql(sqlx::AssertSqlSafe(
                crate::durability::item_fee_burn::test_support::item(
                    seed, &format!("oteryn:item.tibia.i{item}"), "definition-r1", count,
                ),
            )).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid,encode($4,'hex')::uuid)")
                .bind(id(character).as_slice()).bind(id(42).as_slice()).bind(slot).bind(id(seed).as_slice()).execute(&mut *tx).await?;
        }
    }
    tx.commit().await?;
    assert_eq!(owner.expert_fight_modes(actor, session, 1, ExpertFightModes {
        modes: attack::FightModes { secure: false, ..attack::FightModes::DEFAULT },
        expert: ExpertMode::RedFist,
    }).await.map_err(debug)?, attack::AttackIntentDisposition::Ok);
    let creature = if matches!(case, SplashCase::SoulWarPeer) {
        "oteryn:creature.bony_sea_devil"
    } else {
        "oteryn:creature.rat"
    };
    let rat = {
        let mut runtime = owner.runtime.lock().await;
        runtime.install_companion_policies(content.policies().clone()).map_err(debug)?;
        let state = runtime.companion_policy(creature).map_err(debug)?;
        let health = u64::try_from(state.maximum_health)?;
        runtime.realize_activation_spawns(vec![(
            vec![(2, 12, -7)], 60_000, 0, creature.into(), health,
        )]).map_err(debug)?;
        let visible = runtime.visible_entities();
        let rat = visible.creatures.first().ok_or("rat")?;
        runtime.set_test_creature_health(rat.actor, 10_000).map_err(debug)?;
        EntityRef { identity: rat.actor.placement_identity(), generation: rat.generation }
    };
    for (source, source_session) in [(actor, session), (second_shooter, second_session)] {
        assert_eq!(owner.select_attack_target(source, source_session, 2, Some(rat)).await,
            attack::AttackIntentDisposition::Ok);
        owner.refresh_attack_weapon(source, source_session).await;
    }
    let count = |seed| async move {
        sqlx::query_scalar::<_, i64>("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(id(seed).as_slice()).fetch_one(&h.pool).await
    };
    let before = health(owner, victim).await?;
    let now = owner.owner_now();
    crate::gameplay_transport::attack::ranged::lose_shot_ack_for(second_session);
    owner.drain_auto_attacks_at(now).await;
    assert_eq!((count(71).await?, count(73).await?), (9, 9), "both shots committed");
    assert_eq!(health(owner, victim).await?, before, "the later payment fenced the pending splash");
    assert!(owner.spell_lane.acquire().await.is_err(), "later shot is parked");
    if matches!(case, SplashCase::ChangeImpactModes) {
        match owner.try_spell_lane_permit().await.checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(permit) => drop(permit),
            crate::durability::CheckoutOutcome::Busy(_) => return Err("spell lane remained busy".into()),
            crate::durability::CheckoutOutcome::Failed(error) => return Err(debug(error)),
        }
        assert_eq!(owner.set_fight_modes(actor, session, attack::FightModes::DEFAULT).await,
            attack::AttackIntentDisposition::Ok);
        owner.drain_auto_attacks_at(now).await;
        assert_eq!(health(owner, victim).await?, before);
        assert_eq!(protective_charges(h).await?, vec![(1, 2, true); 2]);
        assert_eq!((count(71).await?, count(73).await?), (9, 9));
        return Ok(());
    }
    if matches!(case, SplashCase::SoulWarPeer) {
        use crate::foundation::{CommandId, CommandRef};
        use crate::gameplay_transport::pvp_live::faults::{Point, arm};
        // Resolving the earlier paid shot invalidates the peer's weapon read.
        // Refresh only after that recovery leaves the pending splash in place.
        match owner.try_spell_lane_permit().await.checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(permit) => drop(permit),
            crate::durability::CheckoutOutcome::Busy(_) => return Err("spell lane remained busy".into()),
            crate::durability::CheckoutOutcome::Failed(error) => return Err(debug(error)),
        }
        assert_eq!(owner.select_attack_target(second_shooter, second_session, 3, Some(rat)).await,
            attack::AttackIntentDisposition::Ok);
        let next = now.checked_add(3_000_000).map_err(debug)?;
        owner.refresh_attack_weapon_at(second_shooter, second_session, next).await;
        let mut consumed = arm(Point::ImpactHolderBusy);
        owner.drain_auto_attacks_at(next).await;
        assert_eq!(consumed.try_recv(), Ok(()), "the previously paid PvP impact retried");
        assert_eq!(health(owner, victim).await?, before);
        let lineage = CommandRef::new(second_session, CommandId::new(3).map_err(debug)?);
        let runtime = owner.runtime.lock().await;
        assert!(runtime.current_soul_war_player_source(
            second_shooter, second_session, Some(lineage), next.get(),
        ).map_err(debug)?.is_some(), "the unrelated Soul War swing published its own source");
        return Ok(());
    }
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
    owner.drain_auto_attacks_at(now).await;
    let after = health(owner, victim).await?;
    assert!(after < before, "the earlier paid splash reached its player target");
    owner.drain_auto_attacks_at(now).await;
    assert_eq!(health(owner, victim).await?, after, "the splash was installed exactly once");
    assert_eq!((count(71).await?, count(73).await?), (9, 9));
    Ok(())
}


async fn late_commit_keeps_target(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    (actor, session): (crate::foundation::ExactActorRef, GameSessionId),
    target: crate::foundation::ExactActorRef,
    entity: EntityRef,
    check_runtime_wait: bool,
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

    if check_runtime_wait {
        let runtime = owner.runtime.lock().await;
        let parked = arm(Point::RecoveryRuntimeWait);
        let mut recovery = std::pin::pin!(owner.try_spell_lane_permit());
        tokio::time::timeout(crate::durability::DB_PASS_DEADLINE, async {
            tokio::select! {
                biased;
                _ = &mut recovery => Err("PvP reconciliation ended before the runtime was released"),
                parked = parked => parked.map_err(|_| "PvP runtime wait was never reached"),
            }
        }).await??;
        assert!(owner.root.is_ready(), "PvP reconciliation took the holder before it had the runtime");
        drop(runtime);
        let recovered = tokio::time::timeout(crate::durability::ROOT_RECOVERY_WINDOW, recovery)
            .await
            .map_err(|_| "PvP reconciliation stalled after runtime release")?;
        let permit = match recovered.checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(permit) => permit,
            _ => return Err("PvP reconciliation did not settle the parked hit".into()),
        };
        drop(permit);
    } else {
        owner.drain_auto_attacks_at(at).await;
    }
    let after = health(owner, target).await?;
    assert!(after < before, "reconciliation installs the original hit");
    if check_runtime_wait {
        // Direct recovery installs damage. The attack drain consumes the impact for training.
        tokio::time::timeout(crate::durability::ROOT_RECOVERY_WINDOW, owner.drain_auto_attacks_at(at))
            .await
            .map_err(|_| "PvP attack drain stalled after reconciliation")?;
        assert_eq!(health(owner, target).await?, after, "the drain must not repeat the hit");
    }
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

async fn melee_fault(
    client: &mut LiveClient,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    command_id: u64,
    payload: &[u8],
    point: crate::gameplay_transport::pvp_live::faults::Point,
) -> TestResult {
    use crate::gameplay_transport::pvp_live::faults::{Point, arm};
    let first = if point == Point::AfterCommit {
        Point::SwingHolderBusy
    } else {
        point
    };
    let mut consumed = arm(first);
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
    // Only the serving cadence drives swings and reconciliation. Keep handling probes
    // while it retries the durable holder and resolves any parked commit.
    let deadline = tokio::time::Instant::now() + MELEE_FAULT_TIMEOUT;
    client
        .wait_for(async {
            if first != point {
                tokio::time::timeout_at(deadline, consumed)
                    .await
                    .map_err(|_| "live melee did not reach SwingHolderBusy")??;
                consumed = arm(point);
            }
            tokio::time::timeout_at(deadline, consumed)
                .await
                .map_err(|_| format!("live melee did not reach {point:?}"))??;
            tokio::time::timeout_at(deadline, async {
                // Observe the lane without queueing a competing writer or taking over
                // the cadence's parked receipt.
                while owner.spell_lane.try_observe_read_fence().is_none() {
                    tokio::time::sleep(READINESS_POLL).await;
                }
            })
            .await
            .map_err(|_| {
                format!("live melee reached {point:?} but the spell lane did not reconcile")
            })?;
            Ok(())
        })
        .await
}

async fn seed_pvp_gear(
    h: &Harness,
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
    for (character, item, slot, source) in [(41, 184, 5_i16, 3264), (101, 187, 2, 3361)] {
        let policy = native.item_policy_for_source_id(source).ok_or("geared PvP item")?;
        let definition = &policy.record().production_definition;
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,$4,1,1,encode($5,'hex')::uuid)")
            .bind(id(item).as_slice()).bind(id(42).as_slice()).bind(&definition.production_key).bind(&definition.revision_ref).bind(id(item+1).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_character_equipment_slots(character_id,slot,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid,encode($4,'hex')::uuid,encode($5,'hex')::uuid)")
            .bind(id(character).as_slice()).bind(slot).bind(id(item).as_slice()).bind(id(42).as_slice()).bind(id(item+2).as_slice()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn assert_ordinary_locks(h: &Harness) -> TestResult {
    // Deadline writes precede the receipt in the same transaction. Allow for that
    // statement time while distinguishing the 60 s duration from the old 70 s one.
    let (unjustified, attacker_logout, pz, white_skull, defender_logout, retaliation):
        (bool, bool, bool, bool, bool, bool) = sqlx::query_as(
        "SELECT hit.unjustified,
                a.logout_block_until - hit.created_at BETWEEN interval '59 seconds' AND interval '60 seconds',
                a.pz_block_until - hit.created_at BETWEEN interval '59 seconds' AND interval '60 seconds',
                a.white_skull_until - hit.created_at BETWEEN interval '59 seconds' AND interval '60 seconds',
                v.logout_block_until - hit.created_at BETWEEN interval '59 seconds' AND interval '60 seconds',
                ag.until_at - hit.created_at BETWEEN interval '59 seconds' AND interval '60 seconds'
         FROM game_character_pvp_harm hit
         JOIN game_character_pvp_state a ON a.character_id=hit.attacker
         JOIN game_character_pvp_state v ON v.character_id=hit.victim
         JOIN game_character_pvp_aggression ag ON ag.attacker=hit.attacker AND ag.target=hit.victim
         WHERE hit.command_id=5
         ORDER BY hit.ordinal DESC LIMIT 1",
    ).fetch_one(&h.pool).await?;
    assert!(unjustified, "ordinary Open PvP aggression is unjustified");
    assert!(attacker_logout && defender_logout, "both logout locks last 60 s");
    assert!(pz && white_skull && retaliation, "the initiator's PZ lock, white skull and retaliation window last 60 s");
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

pub(super) const RETRO_OPEN_CASE: i16 = 24;
pub(super) const RETRO_HARDCORE_CASE: i16 = 25;
// Secure mode protects unmarked targets on Open PvP. Retro Hardcore bypasses it.
pub(super) const CHANGE_IMPACT_MODES: i16 = 29;
// A retried paid impact leaves an unrelated Soul War source read in place.
pub(super) const SOUL_WAR_PEER: i16 = 30;
pub(super) const EXPERT_CONTEXT_RETRY: i16 = 61;
pub(super) const ENERGY_BEAM_WITHOUT_STANCE: i16 = 62;
pub(super) const BLOCKED_OPEN: i16 = 63;

async fn selection_with_unrelated_guild_write(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: GameSessionId,
    target: EntityRef,
) -> TestResult {
    use oteryn_protocol_oteryn::pvp_expert::{ExpertFightModes, ExpertMode};
    use crate::domain::guild::{GuildId, GuildName};
    use crate::durability::guild::{GuildCommand, GuildFoundRequest, GuildOutcome, GuildResult};
    use crate::durability::guild_chat_fixture as guild_fixture;
    use crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator;

    let shooter = GameSessionId::decode(&id(SPLASH_SECOND_SESSION)).map_err(debug)?;
    let fence = current_fence(owner, shooter).await?.item_fence();
    let guild = GuildId::from_bytes(id(81)).map_err(debug)?;
    let common = guild_fixture::request(81, guild, fence, GuildCommand::Found)?;
    let premium = SpellPremiumCoordinator::new(
        std::sync::Arc::default(), None, None, Some(h.root.clone()),
    );
    let found = h.root.commit_guild_found(
        owner.character,
        &h.node,
        fence,
        GuildFoundRequest {
            identity: common.identity,
            command: common.command,
            guild_id: guild,
            name: GuildName::parse("Fixture Guard").map_err(debug)?,
        },
        &premium,
    ).await.map_err(debug)?;
    assert!(matches!(found, GuildOutcome::Committed(receipt) if receipt.result == GuildResult::Ok));
    assert_eq!(owner.expert_fight_modes(actor, session, 1, ExpertFightModes {
        modes: attack::FightModes { secure: false, ..attack::FightModes::DEFAULT },
        expert: ExpertMode::RedFist,
    }).await.map_err(debug)?, attack::AttackIntentDisposition::Ok);
    let mut writer = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *writer).await?;
    let written = sqlx::query("DELETE FROM game_guild_members WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(SPLASH_SECOND_SHOOTER).as_slice()).execute(&mut *writer).await?;
    assert_eq!(written.rows_affected(), 1);
    let result = tokio::time::timeout(
        Duration::from_secs(5),
        owner.select_attack_target(actor, session, 2, Some(target)),
    ).await;
    writer.rollback().await?;
    assert_eq!(result?, attack::AttackIntentDisposition::Ok);
    assert_eq!(owner.observe_actor_combat_state(actor, session).await.ok_or("attacker state")?.target, Some(target));
    Ok(())
}

pub(super) fn scenario(mode: i16) -> TestResult {
    scenario_with_presentation(mode, None)
}

pub(super) fn melee_presentation(selected: bool) -> TestResult {
    scenario_with_presentation(6, Some(selected))
}

fn scenario_with_presentation(mode: i16, presentation: Option<bool>) -> TestResult {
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
            18 => Some(SplashCase::BusyHolder),
            20 => Some(SplashCase::FullLedger),
            21 => Some(SplashCase::FullAggression),
            CHANGE_IMPACT_MODES => Some(SplashCase::ChangeImpactModes),
            SOUL_WAR_PEER => Some(SplashCase::SoulWarPeer),
            _ => None,
        };
        if splash.is_some() || matches!(mode, 60 | 127 | 128) {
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
        let bundle_fixture = matches!(mode, 5 | 6 | 10 | 15);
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
        let mut deps = if splash.is_some() || matches!(mode, 60 | 127 | 128) {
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
        if matches!(mode, 13 | 27 | 28) {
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
        let (vocation, level, experience) = if mode == ENERGY_BEAM_WITHOUT_STANCE {
            ("sorcerer", 25, 204_800)
        } else {
            ("druid", 20, 98_800)
        };
        let base_build = convert_vocation(formula, &DurableBuildState::default(), vocation).map_err(debug)?;
        h.root
            .commit_character_build(
                &authority,
                &h.node,
                current_fence(&owner, session).await?,
                BuildChangeRequest {
                    occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                    cause: BuildCause::VocationChoice,
                    before: DurableBuildState::default(),
                    after: base_build.clone(),
                    pruned_stance: None,
                },
                formula,
            )
            .await
            .map_err(debug)?;
        let build = if mode == GEARED_OPEN {
            let mut skills = base_build.skills();
            skills[MeleeSkill::Sword.index()] = (40, 0);
            let trained =
                DurableBuildState::new(base_build.vocation(), base_build.magic(), skills).map_err(debug)?;
            h.root
                .commit_character_build(
                    &authority,
                    &h.node,
                    current_fence(&owner, session).await?,
                    BuildChangeRequest {
                        occurrence: BuildOccurrence::from_bytes(id(92)).map_err(debug)?,
                        cause: BuildCause::Training,
                        before: base_build,
                        after: trained.clone(),
                        pruned_stance: None,
                    },
                    formula,
                )
                .await
                .map_err(debug)?;
            trained
        } else {
            base_build
        };
        h.root
            .commit_character_experience(
                &authority,
                &h.node,
                current_fence(&owner, session).await?,
                ExperienceAwardRequest {
                    occurrence: ExperienceRewardOccurrence::from_bytes(id(91)).map_err(debug)?,
                    amount: oteryn_simulation_determinism::ExactI64::new(experience),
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
                            level,
                            vocation: crate::spell::Vocation::from_key(vocation).ok_or("fixture vocation")?,
                            ..crate::gameplay_transport::actor_spell::tests::FACTS
                        },
                        (0, 0),
                        owner.owner_now()
                    )
                    .is_some()
            );
            assert!(states.load_owned_build(&runtime, actor, session, &build));
            states
                .get_mut(&runtime, actor, session)
                .ok_or("caster")?
                .enable_owned_training(&build, formula)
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
        let world_type: i16 = match mode {
            1 | 12 | GEARED_OPTIONAL => 1,
            8 => 3,
            RETRO_OPEN_CASE => 4,
            RETRO_HARDCORE_CASE => 5,
            _ => 2,
        };
        let retro = matches!(mode, RETRO_OPEN_CASE | RETRO_HARDCORE_CASE);
        sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,'policy-1',$2,8,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'pvp-live-fixture')").bind(id(42).as_slice()).bind(world_type).execute(&h.pool).await?;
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
            } else if matches!(mode, 10 | EXPERT_CONTEXT_RETRY) {
                use oteryn_protocol_oteryn::refusal_detail::{
                    CAPABILITY_COMMAND_REFUSAL_DETAIL_V1, CAPABILITY_REFUSAL_DETAIL_V1,
                };
                &[6, 17, 21, CAPABILITY_REFUSAL_DETAIL_V1, 87, CAPABILITY_COMMAND_REFUSAL_DETAIL_V1][..]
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
        if retro {
            // Seed starting holdings as a fixture. The death transaction below
            // still runs with the purchase and consumption guards enabled.
            let mut seed = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *seed)
                .await?;
            sqlx::query("INSERT INTO game_character_blessings(character_id, blessing_key, provenance)
                VALUES (encode($1,'hex')::uuid, 'oteryn:blessing.spiritual_shielding', 'fixture'),
                       (encode($1,'hex')::uuid, 'oteryn:blessing.twist_of_fate', 'fixture')")
                .bind(id(101).as_slice()).execute(&mut *seed).await?;
            seed.commit().await?;
        }
        if retro || matches!(mode, 14 | 15 | 19 | 26 | 27 | 28 | 60 | 122..=135) || splash.is_some() {
            wait_for_login_protection_to_expire(&h.pool, session).await?;
        }
        if mode == 60 {
            let result = selection_with_unrelated_guild_write(&h, &owner, actor, session, entity).await;
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            return result;
        }
        if let Some(case) = splash {
            let second_shooter =
                observer::initialize_peer(&deps, &owner, SPLASH_SECOND_SHOOTER, SPLASH_SECOND_SESSION)
                    .await?;
            let second_session = GameSessionId::decode(&id(SPLASH_SECOND_SESSION)).map_err(debug)?;
            if matches!(case, SplashCase::BusyHolder | SplashCase::ChangeImpactModes) {
                seed_protective_charges(&h, native).await?;
            }
            paid_splash(
                &h,
                &owner,
                (actor, session),
                (target, target_session),
                (second_shooter, second_session),
                native,
                case,
            )
            .await?;
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            return Ok(());
        }
        if (122..=135).contains(&mode) {
            seed_protective_charges(&h, native).await?;
            let result =
                amulet_io::exercise(mode - 100, &h, &deps, &owner, (actor, session), target, entity)
                    .await;
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            return result;
        }
        if matches!(mode, 19 | 26) {
            late_commit_keeps_target(&owner, (actor, session), target, entity, mode == 26).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            return Ok(());
        }
        if matches!(mode, GEARED_OPEN | GEARED_OPTIONAL) {
            seed_pvp_gear(&h, native).await?;
            let effects = owner.read_admission_effects(target_session).await
                .map_err(|()| "read defender equipment effects")?
                .ok_or("defender equipment effects")?;
            let runtime = owner.runtime.lock().await;
            owner.install_admission_suppressions(&runtime, target, target_session, Some(effects))
                .await.ok_or("install defender equipment effects")?;
            let states = owner.states.spell_states.lock().await;
            assert!(states.get(&runtime, target, target_session).ok_or("defender")?.equipped_armor() > 0);
        }
        if mode == 17 {
            seed_protective_charges(&h, native).await?;
        }
        if mode == 10 {
            assert!(admitted.continuity.selected_capabilities.contains(
                oteryn_protocol_oteryn::refusal_detail::CAPABILITY_COMMAND_REFUSAL_DETAIL_V1,
            ));
        }
        if mode == ENERGY_BEAM_WITHOUT_STANCE {
            energy_beam::exercise(&owner, native, actor, session).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        let original_health = health(&owner, target).await?;
        // The driver below shares its task with the attacker's serve loop, whose observations
        // forbid a holder wait for the whole task: read the victim's fence before both start.
        let victim_fence = match presentation {
            Some(_) => Some(
                current_fence(&owner, target_admitted.game_session_id)
                    .await?
                    .item_fence(),
            ),
            None => None,
        };
        let (mut server, client_stream) = tokio::io::duplex(1 << 20);
        let serving = async { serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await };
        let driving = async {
            let mut client = LiveClient::new(client_stream);
            let mut snapshot_body = Vec::new();
            loop {
                let f = client.read_frame().await?;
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
            if mode == EXPERT_CONTEXT_RETRY {
                expert_cases::context_retry(&mut client, &owner, &h.pool, actor, session).await?;
                client.stream.shutdown().await?;
                return Ok(());
            }
            if (7..17).contains(&mode) || matches!(mode, 27 | 28) {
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
            if (7..17).contains(&mode) || matches!(mode, 27 | 28) {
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
                client.stream.shutdown().await?;
                return Ok::<_, Box<dyn std::error::Error>>(());
            }
            if retro {
                let payload = attack::encode_attack_target_intent(Some(&entity)).map_err(debug)?;
                let swing = if mode == RETRO_OPEN_CASE {
                    let result = command(
                        &mut client,
                        1,
                        attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
                        &payload,
                    )
                    .await?;
                    assert_eq!(
                        attack::decode_attack_intent_result(&result).map_err(debug)?,
                        attack::AttackIntentDisposition::Rejected
                    );
                    let result = command(
                        &mut client,
                        2,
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
                    3
                } else {
                    1
                };
                {
                    let mut states = owner.states.spell_states.lock().await;
                    crate::gameplay_transport::actor_spell::tests::wound(
                        &mut states,
                        target,
                        target_session,
                        1,
                    );
                }
                let result = command(
                    &mut client,
                    swing,
                    attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
                    &payload,
                )
                .await?;
                assert_eq!(
                    attack::decode_attack_intent_result(&result).map_err(debug)?,
                    attack::AttackIntentDisposition::Ok
                );
                let death = tokio::time::timeout(Duration::from_secs(10), async {
                    loop {
                        let death = {
                            let runtime = owner.runtime.lock().await;
                            let states = owner.states.spell_states.lock().await;
                            states.player_death(&runtime, target, target_session)
                        };
                        if let Some(death) = death {
                            return Ok::<_, Box<dyn std::error::Error>>(death);
                        }
                        wait_live(&mut client, Duration::from_millis(25)).await?;
                    }
                })
                .await
                .map_err(|_| "live Retro melee did not kill the wounded target")??;
                assert_eq!(
                    client
                        .wait_for(settle_death_when_ready(&owner, target, target_session, death))
                        .await?,
                    crate::gameplay_transport::SessionDeath::Durable
                );
                client.stream.shutdown().await?;
                return Ok(());
            }
            let target_command = if !matches!(mode, 2 | 6 | 17 | GEARED_OPEN | BLOCKED_OPEN) {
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
                client
                    .wait_for(wait_for_login_protection_to_expire(&h.pool, session))
                    .await?;
                2
            } else {
                1
            };
            let payload = attack::encode_attack_target_intent(Some(&entity)).map_err(debug)?;
            // Secure mode or post-login immunity (and Optional World) refuses with no harm. A
            // target on a protection zone is refused with that reason.
            let result = command(
                &mut client,
                target_command,
                attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
                &payload,
            )
            .await?;
            assert_eq!(
                attack::decode_attack_intent_result(&result).map_err(debug)?,
                if mode == 4 {
                    attack::AttackIntentDisposition::ProtectionZone
                } else {
                    attack::AttackIntentDisposition::Rejected
                }
            );
            if !matches!(mode, 2 | 6 | 17 | GEARED_OPEN | BLOCKED_OPEN) {
                client.stream.shutdown().await?;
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
            client
                .wait_for(wait_for_login_protection_to_expire(&h.pool, session))
                .await?;
            if let Some(selected) = presentation {
                let mut victim = target_admitted;
                victim.item_fence = victim_fence;
                melee_presentation::drive(
                    &mut client, &owner, admitted, victim, &payload, selected,
                ).await?;
                client.stream.shutdown().await?;
                return Ok(());
            }
            use crate::gameplay_transport::pvp_live::faults::Point;
            if mode == BLOCKED_OPEN {
                {
                    let runtime = owner.runtime.lock().await;
                    let mut states = owner.states.spell_states.lock().await;
                    states.get_mut(&runtime, target, target_session).ok_or("defender")?
                        .install_equipped_armor(1_000);
                }
                melee_fault(&mut client, &owner, 3, &payload, Point::AfterCommit).await?;
                assert_eq!(health(&owner, target).await?, original_health);
                let settled: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM game_character_pvp_harm h
                          JOIN game_character_pvp_aggression a ON a.attacker=h.attacker AND a.target=h.victim
                          WHERE h.command_id=3 AND h.damage=0 AND a.until_at>clock_timestamp())
                        AND NOT EXISTS(SELECT 1 FROM game_character_pvp_ledger)",
                ).fetch_one(&h.pool).await?;
                assert!(settled, "armour blocks damage while first aggression still settles");
                client.stream.shutdown().await?;
                return Ok(());
            }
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
            if mode == 17 {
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
                // A picture read yields to a busy write connection and is asked again.
                let mut worn = None;
                crate::gameplay_transport::AdmissionRetryBudget::for_root(&target_session, &h.root)
                    .retry_until(async || {
                        worn = owner.observe_character_equipment(target, target_session).await;
                        worn.is_some()
                    })
                    .await;
                assert!(worn.ok_or("fenced equipment after combat expiry")?.is_empty());
                let published: bool = sqlx::query_scalar(
                    "SELECT COALESCE((SELECT payload->0->'slots' @> '[{\"slot\":\"Ring\"}]'::jsonb OR payload->0->'slots' @> '[{\"slot\":\"Necklace\"}]'::jsonb FROM game_public_v2_heads WHERE family='character_equipment' AND world_id='' AND subject=encode($1,'hex')::uuid::text), true)",
                ).bind(id(101).as_slice()).fetch_one(&h.pool).await?;
                assert!(!published, "the public equipment capture observes both slot removals");
                melee_fault(&mut client, &owner, 6, &payload, Point::AfterCommit).await?;
                assert!(health(&owner, target).await? < original_health, "a subsequent swing no longer sees the spent protection");
                client.stream.shutdown().await?;
                return Ok::<_, Box<dyn std::error::Error>>(());
            }
            melee_fault(&mut client, &owner, 4, &payload, Point::AfterCommit).await?;
            if mode != GEARED_OPEN {
                assert!(
                    health(&owner, target).await? < original_health,
                    "live melee changes player HP"
                );
            }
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
            // Target selection preserves the swing clock. Each swing runs on a
            // later combat turn and can be deferred by durability contention.
            client
                .wait_for(async {
                    tokio::time::timeout(HELD_ATTACK_RECEIPT_TIMEOUT, async {
                        loop {
                            let hits: i64 = sqlx::query_scalar(
                                "SELECT count(DISTINCT ordinal) FROM game_character_pvp_harm WHERE command_id=5 AND damage>0",
                            )
                            .fetch_one(&h.pool)
                            .await?;
                            if hits >= 2 {
                                return Ok(());
                            }
                            tokio::time::sleep(READINESS_POLL).await;
                        }
                    })
                    .await
                    .map_err(|_| "held ATTACK did not commit two distinct melee swings")?
                })
                .await?;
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
            // Creature visuals live in the bundle map facts; a fixture World has no map view
            // (`bundle_map`), so only a bundle World publishes them.
            assert_eq!(owner.bundle_map().is_some(), bundle_fixture);
            // Every committed PvP swing publishes one attributed damage visual,
            // which the attacker reads as dealt and the struck player as received.
            client
                .wait_for(async {
                    tokio::time::timeout(HELD_ATTACK_RECEIPT_TIMEOUT, async {
                        loop {
                            let committed: i64 = sqlx::query_scalar(
                                "SELECT count(*) FROM game_character_pvp_harm WHERE damage>0",
                            )
                            .fetch_one(&h.pool)
                            .await?;
                            let published = owner
                                .observe_creature_visuals(0)
                                .iter()
                                .filter(|(_, kind)| {
                                    matches!(
                                        kind,
                                        crate::map::facts::CreatureVisualKind::PlayerSwingDamage {
                                            attacker,
                                            target: struck,
                                            ..
                                        } if *attacker == actor && *struck == target
                                    )
                                })
                                .count();
                            let visible = if bundle_fixture { committed } else { 0 };
                            if committed > 0 && i64::try_from(published) == Ok(visible) {
                                return Ok::<_, Box<dyn std::error::Error>>(());
                            }
                            tokio::time::sleep(READINESS_POLL).await;
                        }
                    })
                    .await
                    .map_err(|_| "a committed PvP swing has no damage visual")?
                })
                .await?;
            if !bundle_fixture {
                assert!(owner.observe_creature_visuals(0).is_empty());
            }
            eprintln!("PVP SWING VISUALS POSTGRES_CASE_COMPLETED mode={mode}");
            if mode == GEARED_OPEN {
                assert!(health(&owner, target).await? < original_health);
                assert_ordinary_locks(&h).await?;
            }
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
            // The real root has one holder. Retry a busy checkout while keeping the peer live.
            client
                .wait_for(async {
                    let deadline = tokio::time::Instant::now() + DURABILITY_RETRY_TIMEOUT;
                    tokio::time::timeout_at(deadline, async {
                        loop {
                            match owner.refresh_pvp_locks_result(actor, session, None).await {
                                Ok(()) => return Ok(()),
                                Err(error) if error.is_holder_unavailable() => {
                                    let now = tokio::time::Instant::now();
                                    owner
                                        .root
                                        .wait_holder_retry(now, (now + READINESS_POLL).min(deadline))
                                        .await;
                                }
                                Err(error) => return Err(error.into()),
                            }
                        }
                    })
                    .await
                    .map_err(|_| "PvP lock refresh did not obtain the durability holder")?
                })
                .await?;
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
            client
                .wait_for(async {
                    let ready_at = {
                        let runtime = owner.runtime.lock().await;
                        let states = owner.states.spell_states.lock().await;
                        states
                            .get(&runtime, actor, session)
                            .ok_or("caster cooldown state")?
                            .source_cooldown_deadlines()
                            .into_iter()
                            .map(|(_, deadline)| deadline)
                            .max()
                            .ok_or("first Flame Strike did not arm a cooldown")?
                    };
                    tokio::time::sleep(Duration::from_micros(
                        ready_at.saturating_sub(owner.owner_now().get()),
                    ))
                    .await;
                    Ok(())
                })
                .await?;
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
                client
                    .wait_for(settle_death_when_ready(&owner, target, target_session, death))
                    .await?,
                crate::gameplay_transport::SessionDeath::Durable
            );
            assert_eq!(
                client
                    .wait_for(settle_death_when_ready(&owner, target, target_session, death))
                    .await?,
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
            write_frame(&mut client.stream, &frame).await?;
            loop {
                let f = client.read_frame().await?;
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
            client.stream.shutdown().await?;
            Ok(())
        };
        // Reserve the condition deadlines separately from join, casts, logout and replay.
        let wire_timeout = Duration::from_secs(45) + match mode {
            2 | 6 | GEARED_OPEN => MELEE_FAULT_TIMEOUT * 2 + HELD_ATTACK_RECEIPT_TIMEOUT,
            // Three peaceful projections, Red Fist, then the return to Dove.
            7 => expert_cases::MODE_DELTA_TIMEOUT * 5 + expert_cases::SWING_TIMEOUT,
            17 => MELEE_FAULT_TIMEOUT * 4,
            14 => HELD_ATTACK_RECEIPT_TIMEOUT,
            _ => Duration::ZERO,
        };
        let (_, result) = tokio::time::timeout(wire_timeout, join_two(serving, driving)).await?;
        result?;
        if mode == 15 {
            // The wire phase proved hit reconciliation and cleared the attack.
            // Its cadence must stop before the victim snapshots a lane predecessor
            // and releases the lane for the periodic tick's SQL read.
            expert_cases::qualify_poison_tick(&owner, actor, target, target_session).await?;
        }
        let receipt_count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_pvp_harm")
            .fetch_one(&h.pool)
            .await?;
        if presentation.is_some() || mode == BLOCKED_OPEN {
            // The presentation run stops after one committed swing; the kill, points and
            // reload assertions below belong to the lethal mode 6 run.
            assert!(receipt_count > 0);
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        if retro {
            assert!(receipt_count > 0);
            let points: Vec<i32> = sqlx::query_scalar("SELECT points_milli FROM game_character_unjustified_points WHERE character_id=encode($1,'hex')::uuid")
                .bind(id(41).as_slice()).fetch_all(&h.pool).await?;
            let white: bool = sqlx::query_scalar("SELECT COALESCE(white_skull_until > clock_timestamp(), false) FROM game_character_pvp_state WHERE character_id=encode($1,'hex')::uuid")
                .bind(id(41).as_slice()).fetch_one(&h.pool).await?;
            let victim_pz_locked: bool = sqlx::query_scalar("SELECT COALESCE(pz_block_until > clock_timestamp(), false) FROM game_character_pvp_state WHERE character_id=encode($1,'hex')::uuid")
                .bind(id(101).as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(victim_pz_locked, mode == RETRO_OPEN_CASE);
            if mode == RETRO_OPEN_CASE {
                assert_eq!(points, [1_000]);
                assert!(white);
            } else {
                assert!(points.is_empty());
                assert!(!white);
            }
            let blessings: Vec<String> = sqlx::query_scalar("SELECT blessing_key FROM game_character_blessings WHERE character_id=encode($1,'hex')::uuid ORDER BY blessing_key")
                .bind(id(101).as_slice()).fetch_all(&h.pool).await?;
            assert_eq!(blessings, ["oteryn:blessing.twist_of_fate"]);
        } else if mode == 17 {
            assert!(receipt_count >= 2);
        } else if matches!(mode, 7 | 11 | 13..=15 | 27) {
            assert!(receipt_count > 0);
            assert!(health(&owner, target).await? < original_health);
        } else if !matches!(mode, 2 | 6 | GEARED_OPEN) {
            assert_eq!(receipt_count, 0);
            assert_eq!(health(&owner, target).await?, original_health);
            if mode == GEARED_OPTIONAL {
                let locks: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_pvp_state WHERE logout_block_until > clock_timestamp() OR pz_block_until > clock_timestamp() OR white_skull_until > clock_timestamp()")
                    .fetch_one(&h.pool).await?;
                assert_eq!(locks, 0);
            }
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
        if matches!(mode, 2 | 6 | GEARED_OPEN) {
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
