//! Both endgame chains keep one Character through every pinned entry and return.
use super::fixture::{Harness, debug};
use super::m01b_explore_fixtures::koshei::relocate;
use super::soul_war_fixtures::current;
use super::srx3_native_source_cast_fixtures::{
    NATIVE_TURN_TIMEOUT, NativeOwnerClock, next_native_melee_deadline, settle_monster_melee_at_until,
};
use super::{ComposedFreshAdmission, Dependencies, TestResult, reset};
use crate::content::bosses::activity_template::{
    PinnedActivitySourceRoom as Room, captured_boss_levers,
};
use crate::foundation::{
    CommandId, CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition, OwnerDamageCommand,
    RuntimeScopeRefV1,
};
use crate::gameplay_transport::connection::AdmittedSession;
use crate::gameplay_transport::kill_reward::{DrainOutcome, KillSink, record_creature_kill};
use oteryn_gameplay_encounters::bosses::goshnars_greed as greed;
use oteryn_gameplay_quests::quest::{rotten_blood as rotten, world_callbacks::Position};
use oteryn_protocol_oteryn::{CommandStatus, boss_encounter as wire};
use std::time::Duration;

const MALICE: (Room, &str) = (Room::GoshnarsMalice, "oteryn:creature.goshnar_s_malice");
const SOUL_WAR: &[(Room, &str)] = &[
    MALICE,
    (Room::GoshnarsGreed, "oteryn:creature.goshnar_s_greed"),
    (Room::GoshnarsSpite, "oteryn:creature.goshnar_s_spite"),
    (Room::GoshnarsCruelty, "oteryn:creature.goshnar_s_cruelty"),
    (Room::GoshnarsHatred, "oteryn:creature.goshnar_s_hatred"),
    (
        Room::GoshnarsMegalomania,
        "oteryn:creature.goshnar_s_megalomania_purple",
    ),
];
const ROTTEN_BLOOD: &[(Room, &str)] = &[
    (Room::Murcion, "oteryn:creature.murcion"),
    (Room::Vemiath, "oteryn:creature.vemiath"),
    (Room::Chagorz, "oteryn:creature.chagorz"),
    (Room::Ichgahal, "oteryn:creature.ichgahal"),
    (Room::Bakragore, "oteryn:creature.bakragore"),
];
const ASPECT: &str = "oteryn:creature.aspect_of_power";
const GREEN: &str = "oteryn:creature.goshnar_s_megalomania_green";

#[test]
fn w11_world_soul_war_levers_victories_and_one_chest_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |_| {
        journey(admin, Journey::SoulWar).await
    })
}

#[test]
fn w11_world_rotten_blood_paid_access_levers_and_one_outfit_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |_| {
        journey(admin, Journey::RottenBlood).await
    })
}

#[test]
fn w11_world_malice_soul_cage_and_return_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |_| {
        journey(admin, Journey::Malice).await
    })
}

#[tokio::test(start_paused = true)]
async fn w11_reward_drain_timeout_reports_last_outcome() -> TestResult {
    let Err(error) = await_reward_drain(SOUL_WAR[1].1, Duration::ZERO, async || {
        Ok(DrainOutcome::Deferred)
    })
    .await else {
        return Err("the drain never reaches Drained".into());
    };
    assert!(
        error.to_string().contains("last DrainOutcome: Deferred"),
        "{error}"
    );
    Ok(())
}

fn lever(key: &str) -> TestResult<Position> {
    let candidates = captured_boss_levers().map_err(debug)?;
    let &[x, y, z] = candidates
        .iter()
        .find(|row| row.creature_key.as_deref() == Some(key))
        .and_then(|row| row.lever_positions.first())
        .ok_or_else(|| format!("first captured pad: {key}"))?;
    Ok(Position {
        x: u16::try_from(x)?,
        y: u16::try_from(y)?,
        floor: -i8::try_from(z)?,
    })
}

enum Journey {
    SoulWar,
    RottenBlood,
    Malice,
}

async fn journey(admin: String, case: Journey) -> TestResult {
    reset();
    let (chain, soul_war, name) = match case {
        Journey::SoulWar => (SOUL_WAR, true, "w11_world_soul"),
        Journey::RottenBlood => (ROTTEN_BLOOD, false, "w11_world_rotten"),
        Journey::Malice => (std::slice::from_ref(&MALICE), true, "w11_world_malice"),
    };
    let full_chain = !matches!(case, Journey::Malice);
    let source_chain = if soul_war { SOUL_WAR } else { ROTTEN_BLOOD };
    let &(_, final_key) = source_chain.last().ok_or("endgame final")?;
    let start = lever(final_key)?;
    let (scene, world, entry_pin) =
        super::srx3_soul_war_world_fixture_fixtures::source_world_with_bundle(
            MovementLocalPosition {
                x: i32::from(start.x),
                y: i32::from(start.y),
                floor: -i16::from(start.floor),
            },
        )?;
    let active = scene.controller.active().ok_or("active World generation")?;
    let deps = Dependencies::with_content_and_capacity(
        scene.pin.clone(),
        scene.room.clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        16,
    )?;
    let mut rooms = Vec::new();
    for &(kind, _) in chain {
        let raw = active
            .qualify_activity_source_room(&scene.room, kind)
            .map_err(debug)?;
        let room = crate::gameplay_transport::activity_runtime::source_bundle::qualify(
            &raw,
            kind,
            active,
            scene.pin.world_id(),
            deps.admitted.channel_id,
        )
        .map_err(|_| format!("pinned destination {kind:?}"))?;
        rooms.push((kind, room));
    }

    let h = Harness::create_with_admission_seed(admin, name, false, false).await?;
    let evidence = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
    super::house_transfer_fixtures::prepare_owned_session(&h).await?;
    let funds = [("oteryn:item.tibia.i3043", 100); 5];
    super::item_look_fixtures::seed_main_backpack(&h, if soul_war { &[] } else { &funds }).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut owner = deps.owner(&h, &authority);
    owner.evidence = &evidence.evidence;
    owner.active_generation = Some(active);
    owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&scene.room));
    let catalogue = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    owner.quest_catalogue = Some(std::sync::Arc::new(catalogue.catalogue().clone()));
    for (kind, room) in &rooms {
        owner
            .activity_runtimes
            .register_source_room(*kind, room)
            .map_err(|_| "register pinned destination")?;
    }
    super::boss_activity_fixtures::issue_content_and_reset_with_runtime_pin(
        &h,
        &entry_pin,
        &scene.pin,
        world.map_revision(),
    )
    .await?;
    if !soul_war {
        let activation = h
            .root
            .read_current_content_activation(scene.pin.world_id(), deps.admitted.channel_id)
            .await?
            .ok_or("World Channel activation")?;
        assert_eq!(
            activation.frame_binding_digest,
            entry_pin.frame_binding_digest(),
            "node boot reads the native entry activation"
        );
        let runtime = owner.runtime.lock().await;
        assert_eq!(
            runtime.content_pin().frame_binding_digest(),
            scene.pin.frame_binding_digest(),
            "node boot places the carrier in the bundle World frame"
        );
        assert_ne!(
            activation.frame_binding_digest,
            runtime.content_pin().frame_binding_digest(),
            "Bakragore's lever must accept the production split between frames"
        );
    }
    let mut admitted = deps.admitted;
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::connection::fresh_capability_selection(
            &owner,
            &[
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
            ],
        )
        .await
        .ok_or("native endgame capabilities")?;
    super::srx3_activity_source_fixture::prepare_player(&h, &owner, &mut admitted, 1999).await?;
    activate_quest(&h, &mut owner, &mut admitted, soul_war).await?;
    if !soul_war {
        let first = chain.first().ok_or("first Rotten Blood boss")?;
        super::srx3_rotten_area_think_fixtures::import_area_charges(&h, first.1).await?;
    }
    let origin = admitted.item_fence.ok_or("origin fence")?.runtime_scope;

    // One assignment per fight. The unused final assignment crosses the
    // counterfactual refusal, so missing capacity cannot mask a quest refusal.
    for index in 0..chain.len() {
        super::activity_runtime_fixtures::allocate_ready_instance(&h, 218 + u8::try_from(index)?)
            .await?;
    }
    if full_chain {
        let (_, refused, barrier) =
            super::boss_activity_fixtures::exchange(&owner, &mut admitted, final_key, false).await?;
        assert_eq!(
            refused,
            wire::BossActivityReply::Refused(wire::BossActivityRefusal::AuthorityRejected)
        );
        assert!(barrier.is_none());
    }

    // Each Soul War target gets a new combat command, including across rooms.
    let mut next_combat_id = 32101;
    for (index, &(kind, key)) in chain.iter().enumerate() {
        let player = admitted.runtime_actor.ok_or("current World player")?;
        relocate(&owner, player, admitted.game_session_id, lever(key)?).await?;
        if kind == Room::GoshnarsHatred {
            let runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let with_torment = states
                .get(&runtime, player, admitted.game_session_id)
                .ok_or("Hatred source player state")?
                .stage_soul_war_torment_counter(24)
                .ok_or("Hatred Torment predecessor")?;
            assert!(states.commit(&runtime, player, admitted.game_session_id, with_torment));
        }
        let (_, reply, barrier) =
            super::boss_activity_fixtures::exchange(&owner, &mut admitted, key, true)
                .await
                .map_err(|error| format!("{key}: lever entry: {error}"))?;
        assert!(matches!(reply, wire::BossActivityReply::Accepted { .. }));
        assert!(barrier.is_some(), "{key}: in-instance snapshot");
        let fence = admitted.item_fence.ok_or("current Instance fence")?;
        let RuntimeScopeRefV1::Instance { instance_id, .. } = fence.runtime_scope else {
            return Err("lever must transfer into its pinned Instance".into());
        };
        let instance = owner
            .activity_runtimes
            .get(fence.runtime_scope, fence.scope_ownership_generation.get())
            .ok_or("current Instance owner")?;
        let view = owner.runtime_view(&instance);
        view.refresh_quest_session(admitted.game_session_id, false)
            .await;
        let player = admitted.runtime_actor.ok_or("current Instance player")?;
        assert!(
            view.refresh_source_party_presence(player, admitted.game_session_id)
                .await
        );
        match kind {
            Room::GoshnarsSpite => {
                let states = view.states.spell_states.lock().await;
                assert!(
                    states.spite_global.next_due_us().is_some(),
                    "Spite's actual Instance has its scheduled Global callback"
                );
                eprintln!("W11_WORLD_SOUL_SPITE_BINDING_CHECKED");
            }
            Room::GoshnarsHatred => {
                let runtime = view.runtime.lock().await;
                let states = view.states.spell_states.lock().await;
                let transferred = states
                    .get(&runtime, player, admitted.game_session_id)
                    .ok_or("Hatred destination player state")?;
                assert_eq!(
                    transferred.soul_war_torment_count(),
                    0,
                    "Hatred's lever cleared the incoming player's Torment"
                );
                assert_eq!(transferred.soul_war_torment_icon_count(), None);
                assert_eq!(
                    states.soul_war_callbacks.hatred_entry_for_test(),
                    Some((180, true)),
                    "Hatred's actual Instance owns its initialized phase clock"
                );
                eprintln!("W11_WORLD_SOUL_HATRED_BINDING_CHECKED");
            }
            _ => {}
        }
        if !soul_war {
            // Run the original first-Think work before publishing damage,
            // including Bakragore's fenced essence snapshot.
            super::srx3_activity_source_fixture::drive_native_cycle(&view).await?;
        }
        let malice_clock = (kind == Room::GoshnarsMalice).then(|| NativeOwnerClock::new(&view));
        if let Some(clock) = &malice_clock {
            assert_malice_cage_cycle(&view, key, clock).await?;
        }
        let greed_clock = (kind == Room::GoshnarsGreed).then(|| NativeOwnerClock::new(&view));
        if let Some(clock) = &greed_clock {
            open_greed(&view, &admitted, clock, &mut next_combat_id).await?;
        }
        let lethal_key = if kind == Room::GoshnarsMegalomania {
            step_off_megalomania_beam_axes(&view, &admitted).await?;
            open_megalomania(&view, &admitted, &mut next_combat_id).await?;
            GREEN
        } else {
            key
        };
        defeat(&view, &admitted, lethal_key, next_combat_id).await?;
        keep_player_alive(&view, &admitted, key).await?;
        if soul_war {
            next_combat_id += 1;
        }
        let exit_deadline: i64 = sqlx::query_scalar(
            "SELECT exit_deadline FROM game_boss_room_activities
             WHERE instance_id=encode($1,'hex')::uuid AND state=2",
        )
        .bind(instance_id.as_slice())
        .fetch_one(&h.pool)
        .await?;
        // Only the return samples the virtual clock. The next fight still
        // admits and captures its native death in real database time.
        let return_clock = h.root.scoped_test_quest_clock((exit_deadline + 999) / 1000)?;
        let (_, reply, barrier) = super::boss_activity_fixtures::exchange_command(
            &owner,
            &mut admitted,
            key,
            true,
            wire::COMMAND_TYPE_BOSS_DEFEATED,
        )
        .await
        .map_err(|error| format!("{key}: defeated return: {error}"))?;
        drop(return_clock);
        assert!(matches!(reply, wire::BossActivityReply::Accepted { .. }));
        assert!(barrier.is_some(), "{key}: return snapshot");
        assert_eq!(
            admitted
                .item_fence
                .ok_or("returned World fence")?
                .runtime_scope,
            origin
        );
        check_taints(
            &owner,
            &mut admitted,
            soul_war,
            full_chain && index + 1 == chain.len(),
            u8::try_from(index + 1)?,
        )
        .await?;
    }

    if matches!(case, Journey::SoulWar) {
        claim_soul_reward(&h, &mut owner, &mut admitted).await?;
    }
    if matches!(case, Journey::RottenBlood) {
        let outfit = "oteryn:appearance-grant/quest/rotten-blood/decaying-defender-base";
        let rows: (i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_account_appearance_unlocks WHERE unlock_key=$1),
                    (SELECT count(*) FROM game_account_appearance_unlock_receipts WHERE unlock_key=$1)",
        ).bind(outfit).fetch_one(&h.pool).await?;
        assert_eq!(rows, (1, 1));
    }
    eprintln!("W11_WORLD_JOURNEY POSTGRES_CASE_COMPLETED family={name}");
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

async fn activate_quest(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    soul_war: bool,
) -> TestResult {
    let player = admitted.runtime_actor.ok_or("current World Player")?;
    let session = admitted.game_session_id;
    owner.admit_quest_session(admitted).await;
    let (npc_key, dialogue): (_, &[&str]) = if soul_war {
        ("oteryn:npc.flickering_soul", &["hi", "task", "yes"])
    } else {
        sqlx::query("INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT (id) DO NOTHING")
            .execute(&h.pool)
            .await?;
        (
            "oteryn:npc.bloodshade_sacrifice",
            &["hi", "quest", "detour", "yes", "yes"],
        )
    };
    let npc = super::rotten_blood_progression_fixtures::place_npc(owner, player, session, npc_key)
        .await?;
    for (number, text) in (40..).zip(dialogue) {
        advance_npc_or_use(owner)?;
        super::rotten_blood_progression_fixtures::talk(owner, player, session, npc, number, text)
            .await?;
    }
    let fence = current(owner, session).await?;
    if soul_war {
        assert!(
            h.root
                .read_soul_war_state(owner.character, owner.holder, fence)
                .await?
                .access()
        );
    } else {
        assert!(
            h.root
                .read_rotten_blood_state(owner.character, owner.holder, fence)
                .await?
                .access()
        );
        let fee: i64 = sqlx::query_scalar(
            "SELECT fee_gold_units FROM game_item_fee_burns WHERE cause_kind=15",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(u64::try_from(fee)?, rotten::ACCESS_PRICE);
    }
    admitted.item_fence = Some(fence.item_fence());
    owner
        .activity_runtimes
        .remember(*admitted)
        .map_err(|_| "current World connection")?;
    Ok(())
}

fn advance_npc_or_use(owner: &mut ComposedFreshAdmission<'_, '_, '_>) -> TestResult {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("action pace")?;
    Ok(())
}

/// The room's native creatures fight back while this journey waits for them.
/// A dead player has no Defeated return, so heal through the health owner.
async fn keep_player_alive(
    view: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    key: &str,
) -> TestResult {
    let player = admitted.runtime_actor.ok_or("current fight player")?;
    let session = admitted.game_session_id;
    let runtime = view.runtime.lock().await;
    let mut states = view.states.spell_states.lock().await;
    let state = states
        .get(&runtime, player, session)
        .ok_or("current fight player vitals")?;
    assert!(
        state.vitals().health > 0,
        "{key}: the player died in the room"
    );
    let maximum = state.character_facts().max_health;
    states
        .apply_health_gain(&runtime, player, session, u64::from(maximum))
        .ok_or("current fight player health credit")?;
    Ok(())
}

async fn await_creature(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    key: &str,
) -> TestResult<ExactActorRef> {
    tokio::time::timeout(Duration::from_secs(16), async {
        loop {
            keep_player_alive(owner, admitted, key).await?;
            super::srx3_native_source_cast_fixtures::settle_monster_melee_at(
                owner,
                owner.owner_now().get(),
            )
            .await?;
            let runtime = owner.runtime.lock().await;
            if let Some(actor) = runtime
                .current_live_creature_census()
                .map_err(debug)?
                .into_iter()
                .find(|actor| runtime.matches_live_creature_identity(*actor, key.as_bytes()))
            {
                return Ok(actor);
            }
            drop(runtime);
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .map_err(|_| format!("native actor did not appear: {key}"))?
}

async fn assert_malice_cage_cycle(
    view: &ComposedFreshAdmission<'_, '_, '_>,
    key: &str,
    clock: &NativeOwnerClock<'_>,
) -> TestResult {
    use super::srx3_native_source_cast_fixtures::settle_monster_melee_at;
    const CAGE: &str = "oteryn:creature.soul_cage";

    let now = view.owner_now().get();
    settle_monster_melee_at(view, now).await?;
    let boss = live_creature(view, key).await.ok_or("published Malice")?;
    let due = async || {
        view.states
            .spell_states
            .lock()
            .await
            .soul_war_callbacks
            .malice
            .as_ref()
            .and_then(|malice| malice.next_due_ms())
            .and_then(|millis| millis.checked_mul(1_000))
            .ok_or("published Malice Cage deadline")
    };
    let spawn = due().await?;
    let before_spawn = spawn.checked_sub(1).ok_or("before Cage deadline")?;
    assert!(
        before_spawn >= now,
        "newly entered Malice must schedule a future Cage"
    );
    clock.set(before_spawn);
    settle_monster_melee_at(view, before_spawn).await?;
    assert!(live_creature(view, CAGE).await.is_none());

    clock.set(spawn);
    settle_monster_melee_at(view, spawn).await?;
    let cage = live_creature(view, CAGE)
        .await
        .ok_or("published Soul Cage")?;
    assert_eq!(cage.runtime_scope(), boss.runtime_scope());
    let reflection = async || {
        view.runtime
            .lock()
            .await
            .soul_war_reflection(boss, "death")
            .map_err(debug)
    };
    assert_eq!(reflection().await?, 0);
    let remove = due().await?;
    assert_eq!(remove.checked_sub(spawn), Some(40_000_000));

    clock.set(remove);
    settle_monster_melee_at(view, remove).await?;
    assert!(live_creature(view, CAGE).await.is_none());
    assert_eq!(reflection().await?, 10);
    settle_monster_melee_at(view, remove).await?;
    assert_eq!(reflection().await?, 10);
    eprintln!("W11_WORLD_SOUL_MALICE_CAGE_CYCLE_CHECKED");
    Ok(())
}

async fn open_greed(
    view: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    clock: &NativeOwnerClock<'_>,
    next_combat_id: &mut u64,
) -> TestResult {
    // Global's Soul War Quest/Spoiler calls for five Greedbeast kills and
    // destroying the Soul Sphere. Drive both before the credited boss hit.
    for _ in 0..greed::GREEDBEAST_KILLS_FOR_SPHERE {
        if let Some(due) = view
            .states
            .spell_states
            .lock()
            .await
            .soul_war_callbacks
            .greed_spawn_due_for_test(greed::GREEDBEAST)
        {
            clock.set(view.owner_now().get().max(due));
        }
        drive_greed_until(view, clock, async || {
            live_creature(view, greed::GREEDBEAST).await.is_some()
        })
        .await?;
        let beast = live_creature(view, greed::GREEDBEAST)
            .await
            .ok_or("scheduled Greedbeast")?;
        defeat_phase_creature(view, admitted, beast, greed::GREEDBEAST, next_combat_id).await?;
    }
    // Stay inside native sight when Greed teleports from its starting cell.
    let at = greed::GreedMinion::Greedbeast.spawn_position();
    relocate(
        view,
        admitted.runtime_actor.ok_or("current Greed player")?,
        admitted.game_session_id,
        Position {
            x: u16::try_from(at.x)?,
            y: u16::try_from(at.y)?,
            floor: -i8::try_from(at.floor)?,
        },
    )
    .await?;
    drive_greed_until(view, clock, async || {
        live_creature(view, greed::SOUL_SPHERE).await.is_some()
    })
    .await?;
    let sphere = live_creature(view, greed::SOUL_SPHERE)
        .await
        .ok_or("Greed's Soul Sphere")?;
    defeat_phase_creature(view, admitted, sphere, greed::SOUL_SPHERE, next_combat_id).await?;
    drive_greed_until(view, clock, async || {
        let Some(boss) = live_creature(view, greed::GOSHNARS_GREED).await else {
            return false;
        };
        view.runtime
            .lock()
            .await
            .companion_snapshot(boss)
            .is_ok_and(|snapshot| {
                !snapshot.state.policy.damage_immunities.iter().any(|kind| kind == "physical")
            })
    })
    .await
}

async fn live_creature(view: &ComposedFreshAdmission<'_, '_, '_>, key: &str) -> Option<ExactActorRef> {
    let runtime = view.runtime.lock().await;
    runtime
        .current_live_creature_census()
        .ok()?
        .into_iter()
        .find(|actor| runtime.matches_live_creature_identity(*actor, key.as_bytes()))
}

async fn drive_greed_until(
    view: &ComposedFreshAdmission<'_, '_, '_>,
    clock: &NativeOwnerClock<'_>,
    mut observed: impl AsyncFnMut() -> bool,
) -> TestResult {
    tokio::time::timeout(NATIVE_TURN_TIMEOUT, async {
        loop {
            let due = next_native_melee_deadline(view).await?.max(view.owner_now().get());
            clock.set(due);
            if settle_monster_melee_at_until(view, due, &mut observed).await? {
                return Ok(());
            }
        }
    })
    .await
    .map_err(|_| "Greed's vulnerability phase did not advance")?
}

async fn step_off_megalomania_beam_axes(
    view: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult {
    use oteryn_protocol_oteryn::world_spatial::StepDisposition;

    let player = admitted
        .runtime_actor
        .ok_or("Megalomania Instance player")?;
    let session = admitted.game_session_id;
    // This south-west floor is off both beam axes of the pinned Purple spawn.
    let target = MovementLocalPosition {
        x: 33706,
        y: 31640,
        floor: 14,
    };
    let route = {
        let runtime = view.runtime.lock().await;
        let start = runtime
            .read_actor_position(player)
            .map_err(debug)?
            .position();
        assert_eq!(start.floor, target.floor);
        let occupied = runtime
            .visible_entities()
            .creatures
            .into_iter()
            .map(|c| runtime.read_actor_position(c.actor).map(|p| p.position()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(debug)?;
        super::srx3_primal_terminal::source_route(
            view.effective_movement_cells(),
            start,
            target,
            &occupied,
            false,
        )?
    };
    assert!(
        !route.is_empty(),
        "Megalomania requires real Instance movement"
    );
    let mut pause = None;
    for direction in route {
        if let Some(duration) = pause {
            tokio::time::sleep(duration).await;
        }
        let (step, duration) = view
            .ordinary_paced_step(player, session, direction, None, None)
            .await;
        assert_eq!(
            step.disposition,
            StepDisposition::Moved,
            "Megalomania sidestep"
        );
        pause = duration;
    }
    let runtime = view.runtime.lock().await;
    assert_eq!(
        runtime
            .read_actor_position(player)
            .map_err(debug)?
            .position(),
        target
    );
    Ok(())
}

async fn open_megalomania(
    view: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    next_combat_id: &mut u64,
) -> TestResult {
    // Global archive, Soul War Quest/Spoiler: "After a round of 4 Aspects
    // are killed, Goshnar's Megalomania becomes vulnerable for 70 seconds".
    for _ in 0..4 {
        let actor = await_creature(view, admitted, ASPECT).await?;
        keep_player_alive(view, admitted, ASPECT).await?;
        super::srx3_activity_source_fixture::drive_native_cycle(view).await?;
        defeat_phase_creature(view, admitted, actor, ASPECT, next_combat_id).await?;
    }
    Ok(())
}

async fn defeat_phase_creature(
    view: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    actor: ExactActorRef,
    key: &str,
    next_combat_id: &mut u64,
) -> TestResult {
    let player = admitted.runtime_actor.ok_or("current phase fight player")?;
    let session = admitted.game_session_id;
    let lineage = CommandRef::new(session, CommandId::new(*next_combat_id).map_err(debug)?);
    *next_combat_id += 1;
    let now = view.owner_now();
    {
        let mut runtime = view.runtime.lock().await;
        let damage = runtime.companion_snapshot(actor).map_err(debug)?.health;
        let hit = runtime
            .borrow_exact_actor_commit_at_us(now.get())
            .commit_swing_damage_for_bound_attacker(
                actor,
                player,
                lineage,
                0,
                OwnerDamageCommand {
                    target: key.as_bytes(),
                    occurrence: &[],
                    binding: if key == ASPECT { b"w11-aspect" } else { b"w11-greed" },
                    damage,
                },
            )
            .map_err(|error| format!("{key}: phase hit: {error:?}"))?;
        assert!(hit.applied && hit.health_after == 0);
        let contributor = runtime
            .borrow_combat_death()
            .top_damage_contributor(actor)
            .map_err(debug)?
            .present()
            .ok_or_else(|| format!("{key}: lethal phase hit needs a current player contributor"))?;
        assert_eq!(contributor.actor, player, "{key}");
        assert_eq!(contributor.session, session, "{key}");
        if key == ASPECT {
            // The Aspect has a native corpse row and this hit gives it player credit.
            // Its copied death needs the ordinary kill entry to own the corpse.
            let states = view.states.spell_states.try_lock().map_err(debug)?;
            let attack = view.states.attack.try_lock().map_err(debug)?;
            let activity = attack.shared_experience_cells();
            record_creature_kill(
                &mut runtime,
                KillSink {
                    prey: Some(&states),
                    activity: &activity,
                    queue: attack.kills(),
                    rewards: view.reward_table(),
                    charms: Some(view.imported_charms),
                },
                actor,
                crate::combat::CapturedRewardPrincipal {
                    character: contributor.character,
                    lease_generation: contributor.lease_generation,
                    session,
                    actor: player,
                },
                now.get() / 1_000,
                Some(now),
            );
            assert!(attack.kills().has_session(session), "{key}: actual lethal reward entry");
        } else {
            let receipt = runtime
                .borrow_combat_death()
                .committed_lethal_receipt(actor)
                .map_err(debug)?;
            runtime
                .borrow_combat_death()
                .project_committed_lethal(receipt)
                .map_err(debug)?;
        }
        let head = runtime
            .next_source_creature_death()
            .map_err(debug)?
            .ok_or("copied phase-creature death")?;
        assert_eq!(head.actor(), actor);
    }
    let clock = NativeOwnerClock::new(view);
    clock.set(now.get());
    if key == ASPECT {
        settle_credited_death(view, session, actor, key).await
    } else {
        settle_phase_death(view, actor).await
    }
}

async fn defeat(
    view: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    key: &str,
    combat_id: u64,
) -> TestResult {
    let boss = await_creature(view, admitted, key).await?;
    keep_player_alive(view, admitted, key).await?;
    super::srx3_activity_source_fixture::drive_native_cycle(view).await?;
    let native = view
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native combat content")?;
    let session = admitted.game_session_id;
    let player = admitted.runtime_actor.ok_or("current fight player")?;
    let now = view.owner_now();
    {
        let mut runtime = view.runtime.lock().await;
        let states = view.states.spell_states.try_lock().map_err(debug)?;
        let attack = view.states.attack.try_lock().map_err(debug)?;
        let lease = runtime
            .bound_attacker_lease(player, session)
            .map_err(debug)?;
        let snapshot = runtime.companion_snapshot(boss).map_err(debug)?;
        if key == greed::GOSHNARS_GREED {
            assert!(
                !snapshot.state.policy.damage_immunities.iter().any(|kind| kind == "physical"),
                "the credited Greed hit must follow the vulnerability phase"
            );
        }
        let damage = snapshot.health;
        let hit = runtime
            .borrow_exact_actor_commit_at_us(now.get())
            .commit_damage_for_bound_attacker(
                boss,
                player,
                CommandRef::new(session, CommandId::new(combat_id).map_err(debug)?),
                0,
                OwnerDamageCommand {
                    target: key.as_bytes(),
                    occurrence: key.as_bytes(),
                    binding: b"w11-world-fight",
                    damage,
                },
            )
            .map_err(debug)?;
        assert!(hit.applied && hit.health_before > 0 && hit.health_after == 0);
        let activity = attack.shared_experience_cells();
        record_creature_kill(
            &mut runtime,
            KillSink {
                prey: Some(&states),
                activity: &activity,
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
        assert!(
            attack.kills().has_session(session),
            "{key}: actual lethal reward entry"
        );
    }
    if let Some(head) = view
        .runtime
        .lock()
        .await
        .next_source_creature_death()
        .map_err(debug)?
    {
        assert_eq!(
            head.actor(),
            boss,
            "only this boss should have a queued death"
        );
    }
    settle_credited_death(view, session, boss, key).await
}

async fn settle_credited_death(
    view: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
    actor: ExactActorRef,
    key: &str,
) -> TestResult {
    // The production reward drain owns the credited death, including the
    // copied callbacks it must finish before taking the queued reward.
    let drained = await_reward_drain(
        key,
        super::srx3_native_source_cast_fixtures::NATIVE_TURN_TIMEOUT,
        async || {
            view.root.await_ready().await?;
            Ok(view.drain_kill_rewards(session).await)
        },
    )
    .await?;
    assert_eq!(drained, DrainOutcome::Drained, "{key}");
    {
        let runtime = view.runtime.lock().await;
        assert!(!runtime.has_pending_source_creature_deaths(), "{key}");
        assert!(
            !runtime.corpse_projection_pinned(actor),
            "{key}: the reward drain must acknowledge the exact corpse"
        );
    }
    assert!(
        view.states.spell_states.lock().await.source_death_corpse.is_none(),
        "{key}: no uncredited corpse may remain"
    );
    Ok(())
}

async fn await_reward_drain(
    key: &str,
    timeout: Duration,
    mut drain: impl AsyncFnMut() -> Result<DrainOutcome, crate::durability::DurabilityError>,
) -> TestResult<DrainOutcome> {
    let mut last_outcome = None;
    let drained = tokio::time::timeout(timeout, async {
        loop {
            let outcome = drain().await?;
            last_outcome = Some(outcome);
            if outcome == DrainOutcome::Drained {
                return Ok::<_, crate::durability::DurabilityError>(outcome);
            }
            // Match the activity owner's cadence between lifecycle passes.
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .map_err(|_| {
        let last = last_outcome.map_or_else(|| "none".into(), |outcome| format!("{outcome:?}"));
        format!("{key}: credited source death and reward settlement (last DrainOutcome: {last})")
    })??;
    Ok(drained)
}

async fn settle_phase_death(
    view: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
) -> TestResult {
    tokio::time::timeout(NATIVE_TURN_TIMEOUT, async {
        view.root.await_ready().await?;
        assert!(
            view.drive_head_source_death().await,
            "the native owner must acknowledge the copied phase-creature death"
        );
        assert!(!view.runtime.lock().await.has_pending_source_creature_deaths());
        // The uncredited writer releases this exact pin after its terminal ACK.
        while view.runtime.lock().await.corpse_projection_pinned(actor) {
            view.root.await_ready().await?;
            let permit = view.queued_spell_lane().await?;
            assert!(matches!(
                view.drain_uncredited_source_corpse(&permit).await,
                Ok(crate::gameplay_transport::source_death::KillOutcome::Worked)
            ));
            tokio::task::yield_now().await;
        }
        assert!(
            view.states.spell_states.lock().await.source_death_corpse.is_none(),
            "the uncredited corpse writer must clear its retained work"
        );
        Ok(())
    })
    .await
    .map_err(|_| "the native uncredited corpse writer did not acknowledge its projection")?
}

async fn check_taints(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    soul_war: bool,
    final_boss: bool,
    wins: u8,
) -> TestResult {
    let fence = current(owner, admitted.game_session_id).await?;
    let mut expected = wire::BossTaints {
        soul_war: 0,
        rotten_blood: 0,
        rotten_blood_flags: 0,
        rotten_blood_final: false,
    };
    if soul_war {
        let state = owner
            .root
            .read_soul_war_state(owner.character, owner.holder, fence)
            .await?;
        assert_eq!(state.completed(), final_boss);
        let count = if final_boss { 0 } else { wins };
        assert_eq!(state.defeated_bosses.count_ones(), u32::from(count));
        assert_eq!(state.first_taint_at.is_none(), final_boss);
        expected.soul_war = count;
    } else {
        let state = owner
            .root
            .read_rotten_blood_state(owner.character, owner.holder, fence)
            .await?;
        assert_eq!(
            (state.completed(), state.final_taint()),
            (final_boss, final_boss)
        );
        let count = if final_boss { 0 } else { wins };
        assert_eq!(state.regular_taints(), count);
        assert_eq!(state.child_flags().count_ones(), u32::from(count));
        expected.rotten_blood = count;
        expected.rotten_blood_flags = state.child_flags();
        expected.rotten_blood_final = final_boss;
    }
    let mut taint_field = Vec::new();
    wire::append_boss_taints(&mut taint_field, expected).map_err(debug)?;
    let id = admitted.continuity.next_command_id;
    let (status, payload) = super::boss_encounter_fixtures::exchange_kind(
        owner,
        admitted,
        id,
        wire::COMMAND_TYPE_BOSS_COOLDOWNS,
        &[16, 1],
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted);
    assert!(
        payload.ends_with(&taint_field),
        "fenced wire projection {expected:?}"
    );
    Ok(())
}

async fn claim_soul_reward(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    use oteryn_protocol_oteryn::world_object::{
        UseDisposition, WorldObjectTarget, decode_use_result, encode_use_intent,
    };
    // Crystal (Global silent), data-global/scripts/quests/soul_war/action-reward_soul_war.lua:4–28.
    let chest = Position {
        x: 33620,
        y: 31400,
        floor: -10,
    };
    let player = admitted.runtime_actor.ok_or("current reward player")?;
    relocate(
        owner,
        player,
        admitted.game_session_id,
        Position {
            x: chest.x - 1,
            ..chest
        },
    )
    .await?;
    let map = owner.bundle_map().ok_or("published chest map")?;
    let tile = crate::map::overlay::TilePos {
        x: chest.x,
        y: chest.y,
        floor: chest.floor,
    };
    use crate::map::view::{EntrySource, MapFacts, compose_tile};
    // Crystal registers this reward by position. The published tile
    // uses the stone block at base ordinal 1 as its interaction target.
    let tile = compose_tile(&map.overlay, &map.facts, tile)
        .map_err(debug)?
        .ok_or("published Soul War chest tile")?;
    let key = tile
        .entries
        .iter()
        .find_map(|entry| match entry.source {
            EntrySource::Base {
                ordinal: 1,
                placement_key,
                ..
            } if entry.facts.appearance_id == 15487 => Some(placement_key),
            _ => None,
        })
        .ok_or("published Soul War reward placement")?;
    let expected_revision = map.facts.object_revision(key);
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let request = encode_use_intent(&WorldObjectTarget {
        placement,
        expected_revision,
    })
    .map_err(debug)?;
    for expected in [UseDisposition::Committed, UseDisposition::Rejected] {
        advance_npc_or_use(owner)?;
        let number = admitted.continuity.next_command_id;
        let reply = super::quest_world_callbacks_fixtures::wire(
            owner,
            admitted,
            number,
            2,
            request.clone(),
        )
        .await?;
        assert_eq!(decode_use_result(&reply).map_err(debug)?, expected);
    }
    let fence = current(owner, admitted.game_session_id).await?;
    let state = h
        .root
        .read_soul_war_state(owner.character, owner.holder, fence)
        .await?;
    assert!(state.completed() && state.reward_claimed());
    let receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_reward_claim_mint_receipts WHERE claim_production_key=$1",
    )
    .bind(crate::durability::quest_state::soul_war::SOUL_WAR_REWARD_CLAIM)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(receipts, 1);
    Ok(())
}
