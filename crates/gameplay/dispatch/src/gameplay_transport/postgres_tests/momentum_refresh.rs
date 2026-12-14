use super::*;
use crate::gameplay_transport::{
    actor_spell, attack::momentum::seeded_roll, equipment_move::equipment_effects_owner,
};
use crate::map::boot::tests::{floor_items, floor_pins, teleport_bundle};
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, SemanticTimeMicros, deterministic_decision_u64,
};
use std::sync::atomic::Ordering;

const INTERVAL: u64 = 2_000_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    ParkedLane,
    PendingEnchant,
    ProtectionZone,
    HelmetAndBoots,
    GemWithoutHelmet,
    NoHelmetCombatOverlap,
    NoHelmetVitalsOverlap,
}

#[test]
fn momentum_refresh_respects_parked_spell_lane() -> TestResult {
    scenario(Case::ParkedLane, "momentum_lane")
}

#[test]
fn momentum_refresh_respects_pending_enchant() -> TestResult {
    scenario(Case::PendingEnchant, "momentum_pending")
}

#[test]
fn momentum_refresh_respects_protection_zone() -> TestResult {
    scenario(Case::ProtectionZone, "momentum_pz")
}

#[test]
fn momentum_refresh_uses_helmet_and_boots_without_gem() -> TestResult {
    scenario(Case::HelmetAndBoots, "momentum_gear")
}

#[test]
fn momentum_refresh_refuses_gem_without_tiered_helmet() -> TestResult {
    scenario(Case::GemWithoutHelmet, "momentum_no_helmet")
}

#[test]
fn momentum_combat_refresh_with_no_helmet_finishes_while_spell_lane_is_held() -> TestResult {
    scenario(Case::NoHelmetCombatOverlap, "momentum_combat_overlap")
}

#[test]
fn momentum_vitals_refresh_with_no_helmet_finishes_while_spell_lane_is_held() -> TestResult {
    scenario(Case::NoHelmetVitalsOverlap, "momentum_vitals_overlap")
}

#[test]
fn combat_observation_leaves_runtime_available_while_attack_is_locked() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run("combat-runtime-lock", move || {
        crate::bestiary_postgres_harness::runtime()?.block_on(async move {
            let h = Harness::create_with_admission_seed(admin, "combat_runtime_lock", true, false).await?;
            let result = async {
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
                let deps = Dependencies::new()?;
                let owner = deps.owner(&h, &authority);
                let locked = owner.states.attack.lock().await;
                let mut read = std::pin::pin!(
                    owner.observe_actor_combat_state(deps.actor, deps.admitted.game_session_id)
                );
                assert!(std::future::poll_fn(|cx| {
                    std::task::Poll::Ready(std::future::Future::poll(read.as_mut(), cx).is_pending())
                }).await);
                assert!(owner.runtime.try_lock().is_ok(), "combat waited for attack while excluding unrelated runtime work");
                let mut second = std::pin::pin!(
                    owner.observe_actor_combat_state(deps.actor, deps.admitted.game_session_id)
                );
                assert!(std::future::poll_fn(|cx| {
                    std::task::Poll::Ready(std::future::Future::poll(second.as_mut(), cx).is_pending())
                }).await);
                drop(locked);
                let (first, second) = tokio::time::timeout(std::time::Duration::from_secs(1), async {
                    tokio::join!(read, second)
                }).await?;
                assert!(first.is_some() && second.is_some());
                Ok(())
            }.await;
            h.cleanup().await?;
            result
        })
    })
}

fn scenario(case: Case, name: &'static str) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| exercise(admin, case, name).await).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Momentum scenario panicked")??;
    Ok(())
}

async fn exercise(admin: String, case: Case, name: &'static str) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, name, false, false).await?;
    prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let channel = crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?;
    let room = crate::content::qualify_native_entry_room(world).map_err(debug)?;
    let (bytes, pins) = teleport_bundle();
    let map = crate::map::boot::boot(&bytes, &floor_pins(pins), world, channel, floor_items)
        .map_err(debug)?;
    let cells = map.movement_cells(room.movement_cells()).map_err(debug)?;
    let inside = case == Case::ProtectionZone;
    let pin = ChannelContentPin::from_activation(
        world,
        1,
        room.compiled().server_digest(),
        room.compiled().client_digest(),
        map.frame_binding_digest(world),
        map.map_revision_digest(),
        if inside { (5, 1, 8) } else { (6, 1, 8) },
    );
    let root = GameplayDecisionRoot::from_bytes(pin.server_artifact_digest());
    let deps = Dependencies::with_content(
        pin,
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let mut owner = deps.owner(&h, &authority);
    owner.movement_cells = (&cells).into();
    let (actor, session) = (deps.actor, deps.admitted.game_session_id);
    // A roll that needs tier-1 Amplification to lift tier-1 Momentum above 2%.
    let occurrence = DecisionOccurrenceId::from_bytes(actor.placement_identity());
    let due = (3..1_000)
        .filter(|&interval| {
            // The old spell-side timer would win too, so this case catches a double proc.
            deterministic_decision_u64(&root, occurrence, "tier_momentum", interval)
                .is_ok_and(|roll| roll % 10_000 < 205)
        })
        .find_map(|interval| {
            let start = interval * INTERVAL;
            (start..start + INTERVAL / 2 - 1).find(|&tick| {
                seeded_roll(&root, actor, tick).is_some_and(|roll| (2_000..2_050).contains(&roll))
            })
        })
        .ok_or("deterministic amplified trial")?;
    let start = due - INTERVAL;
    let deadline = SemanticTimeMicros::from_micros(due + 3 * INTERVAL);
    let time = &owner.states.test_owner_time;
    time.store(start + 1, Ordering::Relaxed);
    let overlap = matches!(
        case,
        Case::NoHelmetCombatOverlap | Case::NoHelmetVitalsOverlap
    );
    let offence = equipment_effects_owner::tests::momentum_equipment(
        case != Case::GemWithoutHelmet && !overlap,
    )?;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        assert_eq!(
            actor_spell::qualified_protection_zone(&mut runtime, &cells, actor),
            Some(inside)
        );
        let mut states = owner.states.spell_states.lock().await;
        states
            .initialize(
                &runtime,
                actor,
                session,
                crate::spell::cast::CharacterCastFacts {
                    level: 500,
                    ..actor_spell::tests::FACTS
                },
                (0, 0),
                owner.owner_now(),
            )
            .ok_or("initialize player")?;
        let state = states.get_mut(&runtime, actor, session).ok_or("player")?;
        state.install_equipped_offence(offence);
        state.cooldowns.groups.insert("focus".into(), deadline);
        if case != Case::HelmetAndBoots {
            state
                .apply_owner_promotion_transition(true, true, Some(u64::MAX))
                .map_err(debug)?;
            let mut wheel =
                oteryn_gameplay_progression::wheel_effects::WheelRuntimeEffects::default();
            wheel
                .sockets
                .gem_values_milli
                .insert(("momentum_chance".into(), String::new()), 100_000);
            state.install_wheel_effects(wheel);
        }
        if case == Case::HelmetAndBoots {
            crate::gameplay_transport::pvp_live::lock_mut(&mut states, actor, session)
                .on_pvp_hit(owner.owner_now());
        }
        owner.states.attack.lock().await.record_hit_taken(
            &runtime,
            actor,
            session,
            owner.owner_now(),
        );
    }
    let combat = owner
        .tick_actor_combat(actor, session)
        .await
        .ok_or("start combat cadence")?;
    assert!(combat.in_fight);
    if overlap {
        for tick in 0..3 {
            let at = due + 1 + 250_000 * tick;
            if case == Case::NoHelmetCombatOverlap {
                let permit = owner.optional_spell_lane_permit().await.ok_or("held writer lane")?;
                time.store(at, Ordering::Relaxed);
                tokio::time::timeout(std::time::Duration::from_secs(3), async {
                    assert!(owner.tick_actor_combat(actor, session).await.is_some());
                })
                .await
                .map_err(|_| "refresh with no tiered helmet waited for the spell lane")?;
                drop(permit);
            } else {
                overlap_vitals(&owner, actor, session, &deps.admitted.continuity, at).await?;
            }
        }
        drop(owner);
        drop(authority);
        drop(seal);
        return h.cleanup().await;
    }
    if case == Case::ParkedLane {
        let mut permit = owner
            .optional_spell_lane_permit()
            .await
            .ok_or("initial spell lane")?;
        // A retained attempt that the resolver cannot install must keep the lane parked.
        permit.open_commit_window((), |_| Box::new(())).park();
    }
    if case == Case::PendingEnchant {
        owner
            .states
            .spell_states
            .lock()
            .await
            .enchanting_pending
            .push((actor, session));
    }
    time.store(due + 1, Ordering::Relaxed);
    if case == Case::HelmetAndBoots {
        // Cooldown changes can leave vitals unchanged.
        let _ = owner
            .tick_actor_vitals(actor, session, &deps.admitted.continuity)
            .await;
        let combat = owner
            .tick_actor_combat(actor, session)
            .await
            .ok_or("combat refresh after vitals")?;
        assert!(combat.in_fight);
    } else {
        let combat = owner
            .tick_actor_combat(actor, session)
            .await
            .ok_or("due combat refresh")?;
        assert!(combat.in_fight);
    }
    let runtime = deps.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let expected = if case == Case::HelmetAndBoots {
        SemanticTimeMicros::from_micros(deadline.get() - INTERVAL)
    } else {
        deadline
    };
    assert_eq!(
        states
            .get(&runtime, actor, session)
            .ok_or("player")?
            .cooldowns
            .group_ready_at("focus"),
        Some(expected)
    );
    Ok(())
}

async fn overlap_vitals(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
    continuity: &crate::gameplay_transport::connection::SessionContinuity,
    at: u64,
) -> TestResult {
    use std::time::Duration;

    let permit = owner.optional_spell_lane_permit().await.ok_or("held writer lane")?;
    owner.states.test_owner_time.store(at, Ordering::Relaxed);
    let mut refresh = std::pin::pin!(owner.tick_actor_vitals(actor, session, continuity));
    // The production refresh still has other spell work after Momentum.
    tokio::time::timeout(Duration::from_secs(3), async {
        tokio::select! {
            _ = owner.states.test_vitals_momentum_checked.notified() => Ok(()),
            _ = &mut refresh => Err("vitals returned before its Momentum check"),
        }
    })
    .await
    .map_err(|_| "refresh with no tiered helmet waited for the spell lane")??;
    drop(permit);
    let _ = tokio::time::timeout(Duration::from_secs(3), refresh).await?;
    Ok(())
}
