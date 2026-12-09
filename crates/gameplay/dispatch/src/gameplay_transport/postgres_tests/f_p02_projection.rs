use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::domain::bosstiary::BosstiaryBoss;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::{ComposedFreshAdmission, capabilities::SelectedCapabilities};
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::bosstiary_slots::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

async fn exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    request: BossSlotRequest,
) -> TestResult<BossSlotReply> {
    let payload = request.encode().ok_or("slot request")?;
    let (status, payload) = exchange_raw(owner, admitted, &payload).await?;
    assert_eq!(status, CommandStatus::Accepted);
    BossSlotReply::decode(&payload).ok_or("slot reply".into())
}

async fn exchange_raw(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    payload: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let id = admitted.continuity.next_command_id;
    let mut client = serve_payload(owner, admitted, payload).await?;
    let mut output = Vec::new();
    client.read_to_end(&mut output).await?;
    let mut cursor = 0;
    while cursor < output.len() {
        let n = u32::from_be_bytes(output[cursor..cursor + 4].try_into()?) as usize;
        let env = crate::foundation::decode_wire_envelope(&output[cursor + 4..cursor + 4 + n])
            .map_err(debug)?;
        cursor += 4 + n;
        if env.message_type() == crate::foundation::MessageType::CommandResult {
            let result =
                oteryn_protocol_oteryn::decode_command_result(env.payload()).map_err(debug)?;
            assert_eq!(result.command_id, id);
            return Ok((result.status, result.payload.to_vec()));
        }
    }
    Err("no slot result".into())
}

async fn serve_payload(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    payload: &[u8],
) -> TestResult<tokio::io::DuplexStream> {
    let id = admitted.continuity.next_command_id;
    let bytes = oteryn_protocol_oteryn::encode_client_command(
        admitted.continuity.connection_generation,
        &oteryn_protocol_oteryn::ClientCommandValue {
            command_id: id,
            command_type: COMMAND_TYPE_BOSSTIARY_SLOTS,
            payload,
        },
    )
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    client
        .write_all(&u32::try_from(bytes.len())?.to_be_bytes())
        .await?;
    client.write_all(&bytes).await?;
    client.shutdown().await?;
    let end = serve_admitted(&mut server, *admitted, owner, IDLE_LIVENESS).await;
    drop(server);
    match end {
        crate::gameplay_transport::connection::ConnectionEnd::AdmittedThenDisconnected(a)
        | crate::gameplay_transport::connection::ConnectionEnd::AdmittedThenClosed(a, _) => {
            *admitted = a
        }
        _ => return Err("connection".into()),
    }
    Ok(client)
}

#[test]
fn slot_bonus_interpolates_and_rounds_at_reference_boundaries() -> TestResult {
    scenario(
        "slot_bonus_interpolates_and_rounds_at_reference_boundaries",
        Case::Projection,
    )
}

#[test]
fn boss_slot_refusals_preserve_assignment_and_fee_history() -> TestResult {
    scenario(
        "boss_slot_refusals_preserve_assignment_and_fee_history",
        Case::Refusals,
    )
}

#[test]
fn boss_kill_credit_crosses_each_category_threshold_exactly_once() -> TestResult {
    scenario(
        "boss_kill_credit_crosses_each_category_threshold_exactly_once",
        Case::Thresholds,
    )
}

#[test]
fn death_before_equip_commit_uses_previous_slot_assignment() -> TestResult {
    scenario(
        "death_before_equip_commit_uses_previous_slot_assignment",
        Case::DeathRace,
    )
}

#[test]
fn paid_slot_removal_replays_original_receipt_after_lost_ack_and_resume() -> TestResult {
    scenario(
        "paid_slot_removal_replays_original_receipt_after_lost_ack_and_resume",
        Case::LostAck,
    )
}

#[test]
fn daily_boost_clears_personal_equipment_and_resets_removal_price() -> TestResult {
    scenario(
        "daily_boost_clears_personal_equipment_and_resets_removal_price",
        Case::Daily,
    )
}

#[test]
fn native_detailed_equip_commits_second_slot() -> TestResult {
    scenario(
        "native_detailed_equip_commits_second_slot",
        Case::DetailedEquip,
    )
}

enum Case {
    LostAck,
    Daily,
    DetailedEquip,
    Projection,
    Refusals,
    Thresholds,
    DeathRace,
}

fn scenario(name: &'static str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        run(async |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "f_p02_projection", true, false).await?;
            let recovery = if matches!(case, Case::LostAck) {
                let source = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
                super::house_transfer_fixtures::prepare_owned_session(&h).await?;
                Some(source)
            } else {
                prepare_current_session(&h).await?;
                None
            };
            super::charm_progression_fixtures::seed(&h, &[]).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
            let (generation, pin) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    world,
                    "content-1",
                )?;
            let room = pin.qualified_room().clone();
            let (pin, _, _, _) = pin.into_channel_parts();
            let deps = Dependencies::with_content(
                pin,
                room,
                crate::spell::cast::v1_spell_book().map_err(debug)?,
            )?;
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = generation.active();
            if let Some(source) = &recovery {
                owner.evidence = &source.evidence;
            }
            deps.initialize(&owner).await;
            owner
                .runtime
                .lock()
                .await
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            let fence = crate::gameplay_transport::character_gameplay_fence::current(
                &owner,
                deps.admitted.game_session_id,
                false,
            )
            .await
            .ok_or("fence")?;
            let mut admitted = deps.admitted;
            admitted.item_fence = Some(fence.item_fence());
            admitted.first_entry = FirstEntryOutcome::Positioned;
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(owner.offered_capabilities(), &[117])
                    .ok_or("boss capability")?;
            let bosses = crate::gameplay_transport::charm_progression::canonical_bosses()
                .ok_or("canonical bosses")?;

            match case {
                Case::LostAck => lost_paid_removal_ack(&h, &owner, &mut admitted).await?,
                Case::Daily => daily_equipment(&h, &owner, &mut admitted, fence, bosses).await?,
                Case::DetailedEquip => {
                    detailed_equip(&h, &owner, &mut admitted, fence, bosses).await?
                }
                Case::Projection => reference_projection(&h, &owner, &mut admitted, bosses).await?,
                Case::Refusals => refusal_cases(&h, &owner, &mut admitted, bosses).await?,
                Case::Thresholds => category_thresholds(&h, &owner, fence, bosses).await?,
                Case::DeathRace => death_race(&h, &owner, &mut admitted, fence, bosses).await?,
            }
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            eprintln!("POSTGRES_CASE_COMPLETED {name}");
            Ok(())
        })
    })
}

async fn reference_projection(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    bosses: &[BosstiaryBoss],
) -> TestResult {
    // Crystal 201189f8 src/io/io_bosstiary.cpp:225-245 and TibiaWiki
    // Cyclopedia#Bosstiary: whole-percent breakpoints at 250, 270 and 1250.
    // Isolate rounding with fixture totals, including off-grid totals.
    let boss = bosses.first().ok_or("canonical boss")?;
    for (points, percent, unlocked) in [
        (0_i64, 25, 0),
        (9, 25, 0),
        (10, 26, 0),
        (249, 49, 0),
        (250, 50, 0),
        (269, 50, 0),
        (270, 51, 0),
        (1249, 99, 0),
        (1250, 100, 0),
        (1499, 106, 0),
        (1500, 106, 2),
    ] {
        seed_progress(h, boss, 0, points).await?;
        let result = exchange(
            owner,
            admitted,
            BossSlotRequest::Detailed(Box::new(BossSlotRequest::Query)),
        )
        .await?;
        assert_eq!(result.status, 0);
        assert_eq!(result.points, u32::try_from(points)?);
        assert_eq!(result.unlocked, unlocked, "at {points} points");
        assert_eq!(result.bonus, percent, "at {points} points");
        let details = result.details.ok_or("detailed reply")?;
        assert_eq!(details.base_bonus, percent, "at {points} points");
        assert_eq!(details.bonuses, [0, 0]);
    }
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_character_boss_slot_operations")
            .fetch_one(&h.pool)
            .await?,
        0
    );
    Ok(())
}
async fn refusal_cases(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    bosses: &[BosstiaryBoss],
) -> TestResult {
    use crate::gameplay_transport::guild_intent::GuildReply;

    for malformed in [&[3, 3, 0][..], &[2, 3][..]] {
        assert_eq!(
            exchange_raw(owner, admitted, malformed).await?,
            (CommandStatus::Rejected, Vec::new()),
            "payload {malformed:?}",
        );
    }
    let eligible = bosses
        .iter()
        .find(|b| b.key == FERUMBRAS)
        .ok_or("Ferumbras")?;
    let boosted = bosses
        .iter()
        .find(|b| b.key == "oteryn:creature.morshabaal")
        .ok_or("Morshabaal")?;
    let incomplete = bosses
        .iter()
        .find(|b| b.key != eligible.key && b.key != boosted.key)
        .ok_or("incomplete boss")?;
    for boss in bosses
        .iter()
        .filter(|boss| {
            boss.category == "nemesis"
                && ![&eligible.key, &boosted.key, &incomplete.key].contains(&&boss.key)
        })
        .take(13)
        .chain([eligible, boosted])
    {
        seed_progress(h, boss, 5, 100).await?;
    }
    set_daily_boss(h, &boosted.key).await?;

    let before = exchange(owner, admitted, BossSlotRequest::Query).await?;
    assert_eq!((before.points, before.unlocked), (1500, 3));
    for boss in [incomplete, boosted] {
        let result = exchange(
            owner,
            admitted,
            BossSlotRequest::Equip {
                slot: 2,
                boss: boss.key.clone(),
            },
        )
        .await?;
        assert_eq!(
            result,
            BossSlotReply {
                status: 1,
                ..before.clone()
            },
            "{}",
            boss.key
        );
    }
    let equip = BossSlotRequest::Equip {
        slot: 1,
        boss: eligible.key.clone(),
    };
    let equipped = exchange(owner, admitted, equip.clone()).await?;
    assert_eq!(equipped.status, 0);
    let duplicate = exchange(
        owner,
        admitted,
        BossSlotRequest::Equip {
            slot: 2,
            boss: eligible.key.clone(),
        },
    )
    .await?;
    assert_eq!(
        duplicate,
        BossSlotReply {
            status: 2,
            ..equipped.clone()
        }
    );

    wait_ready(equipped.ready_at_ms).await?;
    let remove = BossSlotRequest::Remove { slot: 1 };
    let free = exchange(owner, admitted, remove.clone()).await?;
    assert_eq!((free.status, free.remove_fee), (0, 100_000));
    wait_ready(free.ready_at_ms).await?;
    let equipped = exchange(owner, admitted, equip).await?;
    assert_eq!(equipped.status, 0);
    wait_ready(equipped.ready_at_ms).await?;

    // Keep the backpack and its five gold coins, but give the payer no bank funds.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_account_bank_balances SET balance=0")
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    let refused = exchange(owner, admitted, remove).await?;
    assert_eq!(
        refused,
        BossSlotReply {
            status: 4,
            ..equipped.clone()
        }
    );
    assert_eq!(
        exchange(owner, admitted, BossSlotRequest::Query).await?,
        equipped
    );

    sqlx::query("REVOKE SELECT ON game_item_container_slots FROM oteryn_game_runtime")
        .execute(&h.pool)
        .await?;
    let unavailable = owner
        .boss_cooldowns_wire(
            *admitted,
            admitted.continuity.next_command_id,
            COMMAND_TYPE_BOSSTIARY_SLOTS,
            &[0],
        )
        .await;
    sqlx::query("GRANT SELECT ON game_item_container_slots TO oteryn_game_runtime")
        .execute(&h.pool)
        .await?;
    assert!(matches!(unavailable, GuildReply::Unavailable));
    assert_eq!(
        exchange(owner, admitted, BossSlotRequest::Query).await?,
        equipped
    );
    let (operations, fees): (i64, i64) = sqlx::query_as("SELECT (SELECT count(*) FROM game_character_boss_slot_operations), (SELECT count(*) FROM game_item_fee_burns WHERE cause_kind=16)").fetch_one(&h.pool).await?;
    assert_eq!((operations, fees), (3, 0));
    Ok(())
}

async fn wait_ready(ready: u64) -> TestResult {
    let mut clock = tokio::time::interval(std::time::Duration::from_millis(10));
    while u64::try_from(crate::gameplay_transport::npc_trade_command::unix_ms_now())? < ready {
        clock.tick().await;
    }
    Ok(())
}

async fn seed_progress(h: &Harness, boss: &BosstiaryBoss, kills: i64, points: i64) -> TestResult {
    sqlx::query("INSERT INTO game_character_bosstiary_progress(character_id,boss_key,kill_count,boss_points) VALUES(encode($1,'hex')::uuid,$2,$3,$4) ON CONFLICT(character_id,boss_key) DO UPDATE SET kill_count=EXCLUDED.kill_count,boss_points=EXCLUDED.boss_points")
        .bind(id(41).as_slice()).bind(&boss.key).bind(kills).bind(points).execute(&h.pool).await?;
    Ok(())
}

async fn set_daily_boss(h: &Harness, key: &str) -> TestResult {
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,1,$2,'slot-fixture',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,clock_timestamp(),'2026-10')")
        .bind(id(42).as_slice()).bind([7_u8;32].as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(42).as_slice())
        .execute(&h.pool)
        .await?;
    sqlx::query("INSERT INTO game_world_daily_boosts(world_id,reset_epoch,creature_key,boss_key) VALUES(encode($1,'hex')::uuid,1,'fixture:boosted_creature',$2)")
        .bind(id(42).as_slice()).bind(key).execute(&h.pool).await?;
    Ok(())
}

async fn category_thresholds(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    fence: CurrentCharacterGameplayFence,
    bosses: &[BosstiaryBoss],
) -> TestResult {
    // TibiaWiki Cyclopedia#Bosstiary, categories and cumulative boss points.
    for (category, grid) in [
        ("bane", [(25_i64, 5_i64), (100, 20), (300, 50)]),
        ("archfoe", [(5, 10), (20, 40), (60, 100)]),
        ("nemesis", [(1, 10), (3, 40), (5, 100)]),
    ] {
        let boss = bosses
            .iter()
            .find(|b| b.category == category)
            .ok_or("category boss")?;
        let mut prior_points = 0;
        for (index, (threshold, expected_points)) in grid.into_iter().enumerate() {
            seed_progress(h, boss, threshold - 1, prior_points).await?;
            let facts = {
                let mut runtime = owner.runtime.lock().await;
                super::bosstiary_fixtures::death(&mut runtime, fence)?
            };
            for _ in 0..2 {
                super::bosstiary_fixtures::settle(owner, facts, boss).await?;
                let actual: (i64, i64) = sqlx::query_as("SELECT kill_count,boss_points FROM game_character_bosstiary_progress WHERE character_id=encode($1,'hex')::uuid AND boss_key=$2")
                    .bind(id(41).as_slice()).bind(&boss.key).fetch_one(&h.pool).await?;
                assert_eq!(
                    actual,
                    (threshold, expected_points),
                    "{category} threshold {threshold}"
                );
                let stage = crate::domain::bosstiary::progress(category, u64::try_from(actual.0)?)
                    .ok_or("category stage")?
                    .stage;
                assert_eq!(
                    usize::from(stage),
                    index + 1,
                    "{category} threshold {threshold}"
                );
            }
            prior_points = expected_points;
        }
    }
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_character_bosstiary_kill_receipts")
            .fetch_one(&h.pool)
            .await?,
        9
    );
    Ok(())
}

async fn death_race(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    fence: CurrentCharacterGameplayFence,
    bosses: &[BosstiaryBoss],
) -> TestResult {
    let boss = bosses
        .iter()
        .find(|boss| boss.key == FERUMBRAS)
        .ok_or("Ferumbras")?;
    seed_progress(h, boss, 5, 100).await?;
    let mut lock = h.pool.begin().await?;
    // Gate the real equip transaction at its final durable write.
    sqlx::query("LOCK TABLE game_character_boss_slot_operations IN SHARE MODE")
        .execute(&mut *lock)
        .await?;
    let equip = exchange(
        owner,
        admitted,
        BossSlotRequest::Equip {
            slot: 1,
            boss: boss.key.clone(),
        },
    );
    let death = async {
        while !sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT FROM pg_locks WHERE relation='game_character_boss_slot_operations'::regclass AND mode='RowExclusiveLock' AND NOT granted)").fetch_one(&mut *lock).await? {
            tokio::task::yield_now().await;
        }
        let died_at: i64 =
            sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint")
                .fetch_one(&mut *lock)
                .await?;
        let facts = {
            let mut runtime = owner.runtime.lock().await;
            super::bosstiary_fixtures::death(&mut runtime, fence)?
        };
        // Separate timestamps using the very clock used by the operation row.
        while sqlx::query_scalar::<_, i64>(
            "SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint",
        )
        .fetch_one(&mut *lock)
        .await?
            <= died_at
        {
            tokio::task::yield_now().await;
        }
        lock.commit().await?;
        Ok::<_, Box<dyn std::error::Error>>((died_at, facts))
    };
    let (equipped, (died_at, facts)) =
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            tokio::try_join!(equip, death)
        })
        .await??;
    assert_eq!(equipped.status, 0);
    let committed_at: i64 =
        sqlx::query_scalar("SELECT occurred_at_ms FROM game_character_boss_slot_operations")
            .fetch_one(&h.pool)
            .await?;
    assert!(died_at < committed_at);
    super::bosstiary_fixtures::settle(owner, facts, boss).await?;
    for (at, expected) in [(died_at, 0), (committed_at, 60)] {
        let bonus = h
            .root
            .boss_slot_loot_bonuses(
                owner.character,
                &h.node,
                fence.runtime_scope,
                fence.scope_ownership_generation,
                boss.clone(),
                vec![id(41)],
                u64::try_from(at)?,
                false,
            )
            .await
            .map_err(debug)?;
        assert_eq!(bonus, vec![(id(41), expected)], "loot bonus at {at}");
    }
    Ok(())
}

const FERUMBRAS: &str = "oteryn:creature.ferumbras";

async fn prepare_paid_removal(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    boss: &BosstiaryBoss,
) -> TestResult<BossSlotReply> {
    seed_progress(h, boss, 5, 100).await?;
    let equip = BossSlotRequest::Equip {
        slot: 1,
        boss: boss.key.clone(),
    };
    let equipped = exchange(owner, admitted, equip.clone()).await?;
    assert_eq!(equipped.status, 0);
    wait_ready(equipped.ready_at_ms).await?;
    let free = exchange(owner, admitted, BossSlotRequest::Remove { slot: 1 }).await?;
    // Crystal 201189f8 src/io/io_bosstiary.cpp:311-315.
    assert_eq!((free.status, free.remove_fee), (0, 100_000));
    wait_ready(free.ready_at_ms).await?;
    let equipped = exchange(owner, admitted, equip).await?;
    assert_eq!(equipped.status, 0);
    Ok(equipped)
}

async fn lost_paid_removal_ack(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    use crate::gameplay_transport::connection::{ControlLossResult, ResumeAttempt};
    use crate::gameplay_transport::guild_intent::GuildReply;

    let boss = BosstiaryBoss {
        key: FERUMBRAS.into(),
        category: "nemesis".into(),
    };
    let equipped = prepare_paid_removal(h, owner, admitted, &boss).await?;
    wait_ready(equipped.ready_at_ms).await?;
    let id = admitted.continuity.next_command_id;
    let last_applied = admitted.continuity.server_sequence;
    // Read no result from the terminated client transport.
    drop(serve_payload(owner, admitted, &[2, 1]).await?);
    let receipt: Vec<u8> = sqlx::query_scalar(
        "SELECT reply FROM game_character_boss_slot_operations WHERE ordinal=4 AND fee_gold=100000",
    )
    .fetch_one(&h.pool)
    .await?;
    let paid = BossSlotReply::decode(&receipt).ok_or("paid operation receipt")?;
    assert_eq!((paid.status, paid.remove_fee), (0, 400_000));
    assert_eq!(paid.bosses, ["", ""]);

    let retained = *admitted;
    assert_eq!(
        owner
            .lose_control(retained, std::time::Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    let token = super::house_transfer_fixtures::RecoverySource::token(2)?;
    let resumed = owner
        .resume(ResumeAttempt {
            game_session_id: retained.game_session_id,
            recovery_material: token.as_bytes(),
            transport: crate::foundation::AuthenticatedTransportRefV1::decode(&[2; 16])
                .map_err(debug)?,
            last_applied_server_sequence: last_applied,
            supported_capabilities: &[117],
        })
        .await
        .map_err(debug)?;
    assert_eq!(resumed.continuity.connection_generation, 2);
    assert!(matches!(
        owner
            .boss_cooldowns_wire(retained, id, COMMAND_TYPE_BOSSTIARY_SLOTS, &[2, 1])
            .await,
        GuildReply::Rejected
    ));
    let GuildReply::Payload(replayed) = owner
        .boss_cooldowns_wire(resumed, id, COMMAND_TYPE_BOSSTIARY_SLOTS, &[2, 1])
        .await
    else {
        return Err("resumed removal did not replay".into());
    };
    assert_eq!(replayed, receipt);
    assert!(matches!(
        owner
            .boss_cooldowns_wire(resumed, id, COMMAND_TYPE_BOSSTIARY_SLOTS, &[2, 2])
            .await,
        GuildReply::Rejected
    ));
    let totals: (i64, i64, i64) = sqlx::query_as("SELECT count(*), COALESCE(sum(fee_gold_units),0)::bigint, (SELECT count(*) FROM game_character_boss_slot_operations) FROM game_item_fee_burns WHERE cause_kind=16")
        .fetch_one(&h.pool).await?;
    assert_eq!(totals, (1, 100_000, 4));
    Ok(())
}

async fn daily_equipment(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    fence: CurrentCharacterGameplayFence,
    bosses: &[BosstiaryBoss],
) -> TestResult {
    let boss = bosses
        .iter()
        .find(|boss| boss.key == FERUMBRAS)
        .ok_or("Ferumbras")?;
    let before = prepare_paid_removal(h, owner, admitted, boss).await?;
    assert_eq!(before.remove_fee, 100_000);
    let query = BossSlotRequest::Detailed(Box::new(BossSlotRequest::Query));
    let detailed = exchange(owner, admitted, query.clone()).await?;
    assert_eq!(
        detailed.details.ok_or("personal equipment bonus")?.bonuses,
        [60, 0]
    );

    // Crystal 201189f8 src/io/io_bosstiary.cpp:119-127 and config.lua.dist:243.
    set_daily_boss(h, &boss.key).await?;
    let boosted = exchange(owner, admitted, query).await?;
    assert_eq!(
        (boosted.points, boosted.remove_fee, boosted.bosses),
        (100, 0, [String::new(), String::new()])
    );
    let details = boosted.details.ok_or("boosted equipment bonus")?;
    assert_eq!(details.boosted, FERUMBRAS);
    assert_eq!(details.bonuses, [0, 0]);

    let now: i64 = sqlx::query_scalar("SELECT ceil(extract(epoch FROM activated_at)*1000)::bigint FROM game_world_reset_epochs WHERE reset_epoch=1")
        .fetch_one(&h.pool).await?;
    for (daily, percent) in [(false, 0), (true, 250)] {
        let bonuses = h
            .root
            .boss_slot_loot_bonuses(
                owner.character,
                &h.node,
                fence.runtime_scope,
                fence.scope_ownership_generation,
                boss.clone(),
                vec![id(41)],
                u64::try_from(now)?,
                daily,
            )
            .await
            .map_err(debug)?;
        assert_eq!(bonuses, vec![(id(41), percent)]);
        let (equipment, unique, coins) = equipment_loot(owner, bonuses[0].1)?;
        assert_eq!(
            (equipment, unique, coins),
            (if daily { 3 } else { 1 }, 1, 1)
        );
    }
    Ok(())
}

fn equipment_loot(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    percent: u16,
) -> TestResult<(usize, usize, usize)> {
    use oteryn_gameplay_items::loot_plan::{
        LootDefinitionRef, LootPlanDeathKey, LootSelectionAlgorithm, LootTableDefinition,
        LootTableEntry, plan_creature_loot,
    };
    const RING: &str = "oteryn:item.tibia.i3051";
    const GOLD: &str = "oteryn:item.tibia.i3031";
    let entry = |key: &str, unique| LootTableEntry {
        item: LootDefinitionRef::new("Item", key, "definition-r1"),
        min_count: 1,
        max_count: 1,
        probability_ppm: Some(1_000_000),
        details: crate::domain::loot_data::LootEntryDetails {
            unique,
            ..Default::default()
        },
    };
    let mut table = LootTableDefinition {
        algorithm: LootSelectionAlgorithm::IndependentBernoulliPpm,
        entries: vec![entry(GOLD, false), entry(RING, true), entry(RING, false)],
    };
    // Crystal 201189f8 data/libs/functions/monster.lua:219-221 rerolls equipment.
    // This occurrence's fractional draw is 61, so +250% adds exactly two rolls.
    let death = [1; 16];
    crate::gameplay_transport::boss_encounter::apply_slot_loot_bonus(
        &mut table,
        percent,
        death,
        |key| owner.reward_table().is_daily_boss_equipment(key),
    );
    let plan = plan_creature_loot(
        LootPlanDeathKey::new(death, [2; 16], 1, 1, 1),
        &LootDefinitionRef::new("Loot", "oteryn:loot.boss", "definition-r1"),
        &table,
    )
    .map_err(debug)?;
    let count = |key: &str, unique| {
        plan.entries
            .iter()
            .filter(|entry| entry.item.production_key == key && entry.unique == unique)
            .count()
    };
    Ok((count(RING, false), count(RING, true), count(GOLD, false)))
}

async fn detailed_equip(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    fence: CurrentCharacterGameplayFence,
    bosses: &[BosstiaryBoss],
) -> TestResult {
    let boss = bosses
        .iter()
        .find(|boss| boss.key == FERUMBRAS)
        .ok_or("Ferumbras")?;
    for prior in bosses
        .iter()
        .filter(|other| other.category == "nemesis" && other.key != FERUMBRAS)
        .take(14)
    {
        seed_progress(h, prior, 5, 100).await?;
    }
    seed_progress(h, boss, 4, 40).await?;
    let query = BossSlotRequest::Detailed(Box::new(BossSlotRequest::Query));
    let before = exchange(owner, admitted, query.clone()).await?;
    assert_eq!((before.points, before.unlocked), (1440, 1));

    let death = {
        let mut runtime = owner.runtime.lock().await;
        super::bosstiary_fixtures::death(&mut runtime, fence)?
    };
    super::bosstiary_fixtures::settle(owner, death, boss).await?;
    let unlocked = exchange(owner, admitted, query.clone()).await?;
    assert_eq!((unlocked.points, unlocked.unlocked), (1500, 3));

    let request = BossSlotRequest::Detailed(Box::new(BossSlotRequest::Equip {
        slot: 2,
        boss: boss.key.clone(),
    }));
    let equipped = exchange(owner, admitted, request).await?;
    assert_eq!(equipped.status, 0);
    assert_eq!(equipped.bosses, ["", FERUMBRAS]);

    let death = {
        let mut runtime = owner.runtime.lock().await;
        super::bosstiary_fixtures::death(&mut runtime, fence)?
    };
    super::bosstiary_fixtures::settle(owner, death, boss).await?;
    let after = exchange(owner, admitted, query).await?;
    let bonus = after.details.ok_or("confirmed equipment bonus")?.bonuses;
    assert_eq!((after.points, bonus), (1500, [0, 131]));
    let captured = h
        .root
        .boss_slot_loot_bonuses(
            owner.character,
            &h.node,
            fence.runtime_scope,
            fence.scope_ownership_generation,
            boss.clone(),
            vec![id(41)],
            u64::try_from(crate::gameplay_transport::npc_trade_command::unix_ms_now())?,
            false,
        )
        .await
        .map_err(debug)?;
    assert_eq!(captured, vec![(id(41), bonus[1])]);
    Ok(())
}
