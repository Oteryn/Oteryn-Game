#[path = "f_w11_live_fights/f_w11_campaign.rs"]
mod f_w11_campaign;

use super::fixture::{Harness, debug};
use super::house_transfer_fixtures::RecoverySource;
use super::soul_war_fixtures::current;
use super::srx3_activity_source_fixture::{
    SourceScene, drive_native_cycle, install_scene, prepare_player,
};
use super::{ComposedFreshAdmission, TestResult, reset};
use crate::content::bosses::activity_template::{
    PinnedActivitySourceRoom as Room, captured_boss_levers,
};
use crate::foundation::{
    CommandId, CommandRef, MovementLocalPosition, OwnerDamageCommand, RuntimeScopeRefV1,
};
use crate::gameplay_transport::connection::AdmittedSession;
use crate::gameplay_transport::kill_reward::{DrainOutcome, KillSink, record_creature_kill};
use oteryn_client_ui::boss_encounter::{BossEncounterPanel, Intent, apply_result, request};
use oteryn_protocol_oteryn::{
    CommandStatus, MessageType, boss_encounter as wire, decode_command_result, decode_wire_envelope,
};
use oteryn_session::GatedCommandResult;

const CAPABILITIES: &[u32] = &[
    4,
    6,
    7,
    10,
    11,
    12,
    15,
    17,
    18,
    23,
    30,
    92,
    wire::CAPABILITY_BOSS_ENCOUNTER_V1,
    385,
];

struct Fight {
    room: Room,
    boss: &'static str,
    health: i64,
    experience: i64,
}

#[test]
fn f_w11_native_boss_fights_award_pinned_experience_and_render_live_handoffs() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        for fight in [
            // Crystal 201189f8 data-global/monster/quests/soul_war/goshnars_malice.lua:5,21-22
            // defines 300,000 HP and 75,000 XP. Current Tibia uses 550,000 HP
            // and keeps 75,000 XP (https://tibia.fandom.com/wiki/Goshnar%27s_Malice).
            Fight {
                room: Room::GoshnarsMalice,
                boss: "oteryn:creature.goshnar_s_malice",
                health: 550_000,
                experience: 75_000,
            },
            // Crystal 201189f8 data-global/monster/quests/rotten_blood_quest/murcion.lua:5,25-26
            // defines 350,000 HP and 3,250,000 XP. Current Tibia uses 600,000 HP
            // and keeps 3,250,000 XP (https://tibia.fandom.com/wiki/Murcion).
            Fight {
                room: Room::Murcion,
                boss: "oteryn:creature.murcion",
                health: 600_000,
                experience: 3_250_000,
            },
        ] {
            fight_and_return(&admin, &fight).await?;
        }
        eprintln!(
            "POSTGRES_CASE_COMPLETED f_w11_native_boss_fights_award_pinned_experience_and_render_live_handoffs"
        );
        Ok(())
    })
}

// These fights start after the area hunts. Keep the actual NPC access and
// handoff paths, importing only the historical balances like the SRX3 cases.
async fn import_area_charges(h: &Harness, boss: &str) -> TestResult {
    let mut prior = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *prior)
        .await?;
    super::srx3_rotten_area_think_fixtures::import_balances(&mut prior, boss).await?;
    prior.commit().await?;
    Ok(())
}

async fn fight_and_return(admin: &str, fight: &Fight) -> TestResult {
    reset();
    let candidate = captured_boss_levers()
        .map_err(debug)?
        .into_iter()
        .find(|candidate| candidate.creature_key.as_deref() == Some(fight.boss))
        .ok_or("captured source lever")?;
    let &[x, y, z] = candidate
        .lever_positions
        .first()
        .ok_or("first source pad")?;
    let scene = SourceScene::new(
        fight.room,
        MovementLocalPosition {
            x,
            y,
            floor: i16::try_from(z)?,
        },
    )?;
    let deps = scene.dependencies()?;
    let h =
        Harness::create_with_admission_seed(admin.to_owned(), "f_w11_live_fights", false, false)
            .await?;
    let evidence = RecoverySource::start(&h).await?;
    super::house_transfer_fixtures::prepare_owned_session(&h).await?;
    let malice = fight.room == Room::GoshnarsMalice;
    if !malice {
        super::item_look_fixtures::seed_main_backpack(&h, &[("oteryn:item.tibia.i3043", 100); 5])
            .await?;
    }
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut owner = deps.owner(&h, &authority);
    owner.evidence = &evidence.evidence;
    install_scene(&mut owner, &scene, fight.room)?;
    let catalogue = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    owner.quest_catalogue = Some(std::sync::Arc::new(catalogue.catalogue().clone()));
    super::boss_activity_fixtures::issue_content_and_reset(&h, &scene.pin).await?;
    let mut admitted = deps.admitted;
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::connection::fresh_capability_selection(&owner, CAPABILITIES)
            .await
            .ok_or("native boss capabilities")?;
    prepare_player(&h, &owner, &mut admitted, 1999).await?;
    if malice {
        use crate::durability::quest_state::soul_war::SoulWarCommand;
        assert_eq!(
            super::soul_war_fixtures::command(
                &owner,
                admitted.game_session_id,
                53,
                SoulWarCommand::Start
            )
            .await?
            .result,
            Ok(())
        );
    } else {
        owner.admit_quest_session(&admitted).await;
        sqlx::query(
            "INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT (id) DO NOTHING",
        )
        .execute(&h.pool)
        .await?;
        let actor = admitted.runtime_actor.ok_or("player for access dialogue")?;
        let session = admitted.game_session_id;
        let npc = super::rotten_blood_progression_fixtures::place_npc(
            &owner,
            actor,
            session,
            "oteryn:npc.bloodshade_sacrifice",
        )
        .await?;
        for (id, text) in (40..).zip(["hi", "quest", "detour", "yes", "yes"]) {
            owner.clock_origin = owner
                .clock_origin
                .checked_sub(std::time::Duration::from_secs(2))
                .ok_or("action pace")?;
            super::rotten_blood_progression_fixtures::talk(&owner, actor, session, npc, id, text)
                .await?;
        }
    }
    if !malice {
        import_area_charges(&h, fight.boss).await?;
    }
    let origin = current(&owner, admitted.game_session_id).await?;
    admitted.item_fence = Some(origin.item_fence());
    owner
        .activity_runtimes
        .remember(admitted)
        .map_err(|_| "current World connection")?;
    let instance = super::activity_runtime_fixtures::allocate_ready_instance(&h, 218).await?;
    let mut panel = BossEncounterPanel {
        selected: true,
        ..Default::default()
    };
    panel.fields[0] = fight.boss.into();
    let entry = activity_reply(&owner, &mut admitted, &mut panel, Intent::Enter).await?;
    if !malice {
        super::srx3_rotten_area_think_fixtures::assert_spent(&h, fight.boss).await?;
    }
    assert_eq!(
        admitted.item_fence.ok_or("instance fence")?.runtime_scope,
        instance
    );
    let wire::BossActivityReply::Accepted {
        deadline_unix_ms: Some(deadline),
        ..
    } = entry
    else {
        return Err(format!("entry deadline absent: {entry:?}").into());
    };
    assert_eq!(
        panel.summary,
        format!("Boss entry accepted. Deadline: {deadline}")
    );

    let active = admitted.item_fence.ok_or("Instance fence")?;
    let registered = owner
        .activity_runtimes
        .get(instance, active.scope_ownership_generation.get())
        .ok_or("Instance runtime")?;
    let view = owner.runtime_view(&registered);
    view.refresh_quest_session(admitted.game_session_id, false)
        .await;
    assert!(
        view.refresh_source_party_presence(
            admitted.runtime_actor.ok_or("Instance player")?,
            admitted.game_session_id
        )
        .await
    );
    drive_native_cycle(&view).await?;
    if malice {
        use super::srx3_native_source_cast_fixtures::NativeOwnerClock;
        let clock = NativeOwnerClock::new(&view);
        check_cage_reflection(&view, &clock, fight.boss).await?;
        settle_fight(&view, &admitted, fight, 32101).await?;
    } else {
        settle_fight(&view, &admitted, fight, 32101).await?;
    }

    let awards: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT d.base_xp,m.raw_share FROM game_party_kill_xp_receipts d
         JOIN game_party_kill_xp_members m USING(death_key)
         WHERE m.character_id=encode($1,'hex')::uuid",
    )
    .bind(origin.character_id.as_bytes().as_slice())
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(awards, [(fight.experience, fight.experience)]);

    let RuntimeScopeRefV1::Instance { instance_id, .. } = instance else {
        return Err("entered scope must be an Instance".into());
    };
    let exit_deadline: i64 = sqlx::query_scalar(
        "SELECT exit_deadline FROM game_boss_room_activities
         WHERE instance_id=encode($1,'hex')::uuid AND state=2",
    )
    .bind(instance_id.as_slice())
    .fetch_one(&h.pool)
    .await?;
    let clock = h
        .root
        .scoped_test_quest_clock((exit_deadline + 999) / 1000)?;
    let returned = activity_reply(&owner, &mut admitted, &mut panel, Intent::Defeated).await?;
    drop(clock);
    assert!(matches!(
        returned,
        wire::BossActivityReply::Accepted {
            deadline_unix_ms: None,
            ..
        }
    ));
    assert_eq!(panel.summary, "Boss return accepted");
    assert_eq!(
        admitted.item_fence.ok_or("return fence")?.runtime_scope,
        origin.runtime_scope
    );
    if malice {
        let fence = current(&owner, admitted.game_session_id).await?;
        let state = h
            .root
            .read_soul_war_state(owner.character, owner.holder, fence)
            .await?;
        let first_at = state.first_taint_at.ok_or("Malice first taint timestamp")?;
        // Crystal 201189f8 data-global/lib/quests/soul_war.lua:932,1240 sets fourteen days.
        // Current Tibia requires a dialogue to reset taints after its two-week wait.
        // https://tibia.fandom.com/wiki/Goshnar%27s_Taints
        assert_eq!(state.taint_count(first_at + 1_209_599), 1);
        assert_eq!(state.taint_count(first_at + 1_209_600), 0);
        for taints in [1, 0] {
            if taints == 0 {
                // The cooldown reply samples the database wall clock. Import
                // an aged first kill in the disposable fixture to cross expiry.
                let mut history = h.pool.begin().await?;
                sqlx::query("SET LOCAL session_replication_role=replica")
                    .execute(&mut *history)
                    .await?;
                let changed = sqlx::query(
                    "UPDATE game_character_soul_war
                     SET first_taint_at=floor(extract(epoch FROM transaction_timestamp()))::bigint-1209600
                     WHERE character_id=encode($1,'hex')::uuid",
                )
                .bind(fence.character_id.as_bytes().as_slice())
                .execute(&mut *history)
                .await?;
                assert_eq!(changed.rows_affected(), 1);
                history.commit().await?;
            }
            let command = request(&mut panel, Intent::Refresh).ok_or("client taints request")?;
            let id = admitted.continuity.next_command_id;
            let (status, payload) = super::boss_encounter_fixtures::exchange_kind(
                &owner,
                &mut admitted,
                id,
                command.kind,
                &command.payload,
            )
            .await?;
            assert_eq!(status, CommandStatus::Accepted);
            assert!(apply_result(
                &mut panel,
                &GatedCommandResult {
                    command_id: id,
                    server_sequence: admitted.continuity.server_sequence,
                    status,
                    payload
                }
            ));
            let taint = panel
                .snapshot
                .as_ref()
                .and_then(|snapshot| snapshot.taints)
                .ok_or("live taint projection")?;
            assert_eq!(taint.soul_war, taints);
        }
    }
    drop(view);
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

async fn activity_reply(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    panel: &mut BossEncounterPanel,
    intent: Intent,
) -> TestResult<wire::BossActivityReply> {
    let command = request(panel, intent).ok_or("real client activity intent")?;
    let boss = wire::decode_boss_key(&command.payload)
        .map_err(debug)?
        .boss_key;
    let mut frames = Vec::new();
    let (id, reply, barrier) = super::boss_activity_fixtures::exchange_command_capture(
        owner,
        admitted,
        &boss,
        true,
        command.kind,
        &mut frames,
    )
    .await?;
    assert!(
        barrier.is_some(),
        "scope changes after the successful result"
    );
    let mut replies = 0;
    for frame in frames {
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(result.command_id, id);
            assert_eq!(result.status, CommandStatus::Accepted);
            assert!(apply_result(
                panel,
                &GatedCommandResult {
                    command_id: id,
                    server_sequence: envelope.server_sequence(),
                    status: result.status,
                    payload: result.payload.to_vec(),
                }
            ));
            replies += 1;
        }
    }
    assert_eq!(replies, 1);
    Ok(reply)
}

async fn settle_fight(
    view: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    fight: &Fight,
    combat_id: u64,
) -> TestResult {
    let now = view.owner_now();
    let session = admitted.game_session_id;
    let player = admitted.runtime_actor.ok_or("credited player")?;
    let native = view
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("active reward policy")?;
    let boss = {
        let mut runtime = view.runtime.lock().await;
        let states = view.states.spell_states.try_lock().map_err(debug)?;
        let attack = view.states.attack.try_lock().map_err(debug)?;
        let boss = runtime
            .current_live_creature_census()
            .map_err(debug)?
            .into_iter()
            .find(|actor| runtime.matches_live_creature_identity(*actor, fight.boss.as_bytes()))
            .ok_or("actual spawned boss")?;
        let starting_health = runtime.companion_snapshot(boss).map_err(debug)?.health;
        assert_eq!(starting_health, fight.health);
        let lease = runtime
            .bound_attacker_lease(player, session)
            .map_err(debug)?;
        let hit = runtime
            .borrow_exact_actor_commit_at_us(now.get())
            .commit_damage_for_bound_attacker(
                boss,
                player,
                CommandRef::new(session, CommandId::new(combat_id).map_err(debug)?),
                0,
                OwnerDamageCommand {
                    target: fight.boss.as_bytes(),
                    occurrence: fight.boss.as_bytes(),
                    binding: b"f-w11-live-fight",
                    damage: starting_health,
                },
            )
            .map_err(debug)?;
        assert!(hit.applied);
        assert_eq!((hit.health_before, hit.health_after), (fight.health, 0));
        record_creature_kill(
            &mut runtime,
            KillSink {
                prey: Some(&states),
                activity: &attack.shared_experience_cells(),
                queue: attack.kills(),
                rewards: native.reward_table(),
                charms: Some(view.imported_charms),
            },
            boss,
            crate::combat::CapturedRewardPrincipal {
                character: lease.character_id(),
                lease_generation: lease.generation(),
                session,
                actor: player,
            },
            now.get() / 1000,
            Some(now),
        );
        assert!(attack.kills().has_session(session));
        boss
    };
    super::srx3_native_source_cast_fixtures::drain_source_death(view, boss, now).await?;
    tokio::time::timeout(std::time::Duration::from_secs(20), async {
        loop {
            view.root.await_ready().await?;
            if view.drain_kill_rewards(session).await == DrainOutcome::Drained {
                return Ok::<(), Box<dyn std::error::Error>>(());
            }
            tokio::task::yield_now().await;
        }
    })
    .await??;
    Ok(())
}

async fn check_cage_reflection(
    view: &ComposedFreshAdmission<'_, '_, '_>,
    clock: &super::srx3_native_source_cast_fixtures::NativeOwnerClock<'_>,
    boss_key: &str,
) -> TestResult {
    use super::srx3_native_source_cast_fixtures::settle_monster_melee_at;

    // Crystal 201189f8 data-global/lib/quests/soul_war.lua:936-944,979-1002 consumes the cage
    // after 40 seconds and adds 10 points of elemental reflection. Tibia
    // documents a 14-second cage and roughly doubled reflection on first failure.
    // https://tibia.fandom.com/wiki/Soul_War_Quest/Spoiler#Goshnar.27s_Malice
    let next_due = async || {
        view.states
            .spell_states
            .lock()
            .await
            .soul_war_callbacks
            .malice
            .as_ref()
            .and_then(|state| state.next_due_ms())
            .and_then(|ms| ms.checked_mul(1000))
            .ok_or("native Malice callback deadline")
    };
    let reflection = async || -> TestResult<i64> {
        let runtime = view.runtime.lock().await;
        let boss = runtime
            .current_live_creature_census()
            .map_err(debug)?
            .into_iter()
            .find(|actor| runtime.matches_live_creature_identity(*actor, boss_key.as_bytes()))
            .ok_or("Malice actor")?;
        Ok(i64::from(
            runtime.soul_war_reflection(boss, "death").map_err(debug)?,
        ))
    };
    let spawn = next_due().await?;
    clock.set(spawn);
    settle_monster_melee_at(view, spawn).await?;
    assert_eq!(reflection().await?, 0);
    let expires = next_due().await?;
    assert_eq!(expires.checked_sub(spawn), Some(40_000_000));
    clock.set(expires);
    settle_monster_melee_at(view, expires).await?;
    assert_eq!(reflection().await?, 10);
    settle_monster_melee_at(view, expires).await?;
    assert_eq!(reflection().await?, 10);
    Ok(())
}
