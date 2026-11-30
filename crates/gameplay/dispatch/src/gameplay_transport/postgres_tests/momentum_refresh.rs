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
    let overlap = matches!(case, Case::NoHelmetCombatOverlap | Case::NoHelmetVitalsOverlap);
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
                let permit = owner.spell_lane_permit().await.ok_or("held writer lane")?;
                time.store(at, Ordering::Relaxed);
                tokio::time::timeout(std::time::Duration::from_secs(3), async {
                    assert!(owner.tick_actor_combat(actor, session).await.is_some());
                })
                .await
                .map_err(|_| "refresh with no tiered helmet waited for the spell lane")?;
                drop(permit);
            } else {
                overlap_vitals(&owner, actor, session, at).await?;
            }
        }
        drop(owner);
        drop(authority);
        drop(seal);
        return h.cleanup().await;
    }
    if case == Case::ParkedLane {
        let mut permit = owner
            .spell_lane_permit()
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
        let _ = owner.tick_actor_vitals(actor, session).await;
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
    at: u64,
) -> TestResult {
    use crate::foundation::{ApplicationFacts, ConditionDefinition, ConditionSourceKind, ConditionValues};
    use std::time::Duration;

    // Condition expiry happens after Momentum and before the fifth-taint writer.
    let definition = ConditionDefinition::new(
        "fixture:momentum_vitals",
        1,
        ConditionValues::Invisible { duration_ms: 1 },
    ).ok_or("expiry marker")?;
    {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let state = states.get_mut(&runtime, actor, session).ok_or("current actor")?;
        let before = state.owned_conditions().clone();
        let mut next = before.clone();
        assert!(before.instances().is_empty());
        next.apply(&definition, None, ConditionSourceKind::SelfUse, &[], &ApplicationFacts {
            now: at,
            base_speed: u16::try_from(state.owned_base_speed())?,
            mana_shield_capacity: 0,
            target_reentry_protected: false,
            source_reentry_protected: false,
            target_is_player: true,
            decision_root: &GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest()),
            occurrence: DecisionOccurrenceId::from_bytes(id(247)),
        }).map_err(debug)?;
        state.apply_batch_conditions(&before, &next).map_err(debug)?;
    }
    let permit = owner.spell_lane_permit().await.ok_or("held writer lane")?;
    owner.states.test_owner_time.store(at + 2_000, Ordering::Relaxed);
    let mut refresh = std::pin::pin!(owner.tick_actor_vitals(actor, session));
    let expiry = async {
        loop {
            {
                let runtime = owner.runtime.lock().await;
                let states = owner.states.spell_states.lock().await;
                let state = states.get(&runtime, actor, session).ok_or("current actor")?;
                if state.owned_conditions().instances().is_empty() {
                    return Ok::<_, Box<dyn std::error::Error>>(());
                }
            }
            tokio::task::yield_now().await;
        }
    };
    tokio::time::timeout(Duration::from_secs(3), async {
        tokio::select! {
            result = expiry => result,
            _ = &mut refresh => Err("vitals returned before its condition tick".into()),
        }
    })
    .await
    .map_err(|_| "refresh with no tiered helmet waited for the spell lane")??;
    drop(permit);
    let _ = tokio::time::timeout(Duration::from_secs(3), refresh).await?;
    Ok(())
}
