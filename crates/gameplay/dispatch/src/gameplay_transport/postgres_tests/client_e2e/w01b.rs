use std::time::Duration;

use super::super::{
    AdmittedSession, ComposedFreshAdmission, client_e2e_combat_wait as combat_wait,
    fixture::Harness, maintain_ready, source_boss_handoff_fixtures::with_client_peer_policy,
};
use super::{MonsterRespawnJob, TestResult, WARNING_US, debug, run_combat_respawn};
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{FirstEntryOutcome, FreshAdmissionAuthority, LivenessPolicy},
    kill_reward::DrainOutcome,
};
use oteryn_dev_client::client_runtime::{
    combat::{CombatCommand, run_combat},
    spell::SpellFeedback,
};
use oteryn_gameplay_monster_ai::ai_think::CREATUREAI0_THINK_WINDOW_MICROS;
use oteryn_session::EntityRef;
use oteryn_simulation_determinism::SemanticTimeMicros;

#[test]
fn client_e2e_w01b_respawn_after_warning_and_stale_target_refusal() -> TestResult {
    run_combat_respawn(true)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    first: EntityRef,
    delay_ms: u64,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("respawn observer")?;
    let session = admitted.game_session_id;
    let fence = owner
        .current_quest_fence_durable(session)
        .await?
        .ok_or("observer fence")?;
    admitted.item_fence = Some(fence.item_fence());
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[6, 17])
            .ok_or("respawn client capabilities")?;
    let policy = LivenessPolicy {
        interval: Duration::from_millis(250),
        missed_limit: 12,
    };
    with_client_peer_policy(owner, admitted, policy, async |mut peer| {
        let seen = |peer: &oteryn_session::Session<_>, entity| {
            peer.world_entities()
                .is_some_and(|view| view.get(&entity).is_some())
        };
        let mut feedback = SpellFeedback::default();
        assert!(seen(&peer, first));
        assert_eq!(
            run_combat(&mut peer, &mut feedback, CombatCommand::Attack(first))
                .await?
                .text(),
            Some("Attacking")
        );
        let mut death = None;
        let start = owner
            .owner_now()
            .get()
            .div_ceil(CREATUREAI0_THINK_WINDOW_MICROS)
            * CREATUREAI0_THINK_WINDOW_MICROS;
        for turn in 0..64 {
            let now = SemanticTimeMicros::from_micros(start + turn * 3_000_000);
            owner.refresh_attack_weapon_at(actor, session, now).await;
            owner.drain_auto_attacks_at(now).await;
            if owner
                .states
                .attack
                .lock()
                .await
                .kills()
                .has_session(session)
            {
                death = Some(now.get());
                break;
            }
        }
        let death = death.ok_or("client attack never killed the Rat")?;
        let receipts =
            || sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_character_xp_receipts");
        for _ in 0..8 {
            if owner.drain_kill_rewards(session).await == DrainOutcome::Drained {
                break;
            }
            maintain_ready(&h.root).await?;
        }
        assert_eq!(receipts().fetch_one(&h.pool).await?, 1);

        let due = death + delay_ms * 1_000;
        let deadline = due + WARNING_US;
        let mut job = {
            let mut runtime = owner.runtime.lock().await;
            let mut job = MonsterRespawnJob::new(&runtime).map_err(debug)?;
            for time in [death, due, deadline - 1] {
                job.pass(&mut runtime, time, None).map_err(debug)?;
            }
            assert_eq!(runtime.spawn_point_creatures()[0].2, None);
            job
        };
        combat_wait::for_client_state(&mut peer, "dead Rat removal", |peer| {
            !seen(peer, first)
                && peer.world_entities().is_some_and(|view| {
                    view.iter()
                        .all(|entity| entity.kind != oteryn_session::EntityKind::Creature)
                })
        })
        .await?;
        // Keep a window in which an early replacement would arrive.
        peer.service_liveness(Duration::from_millis(650)).await?;
        assert_eq!(
            run_combat(&mut peer, &mut feedback, CombatCommand::Attack(first))
                .await?
                .text(),
            Some("Target not visible")
        );
        assert!(
            peer.combat_state()
                .is_some_and(|combat| combat.target.is_none())
        );
        // Checked after the refused attack's round trip.
        assert!(!seen(&peer, first));
        assert!(
            peer.world_entities()
                .ok_or("respawn view")?
                .iter()
                .all(|entity| entity.kind != oteryn_session::EntityKind::Creature)
        );
        assert_eq!(receipts().fetch_one(&h.pool).await?, 1);

        let successor = {
            let mut runtime = owner.runtime.lock().await;
            job.pass(&mut runtime, deadline, None).map_err(debug)?;
            let actor = runtime.spawn_point_creatures()[0]
                .2
                .ok_or("replacement at deadline")?;
            EntityRef {
                identity: actor.placement_identity(),
                generation: actor.actor_local_generation(),
            }
        };
        assert_ne!(successor, first);
        combat_wait::for_client_state(&mut peer, "replacement Rat", |peer| seen(peer, successor))
            .await?;
        assert!(seen(&peer, successor));
        assert!(!seen(&peer, first));
        assert_eq!(receipts().fetch_one(&h.pool).await?, 1);
        Ok(())
    })
    .await?;
    Ok(())
}
