use std::time::Duration;

use super::super::{
    AdmittedSession,
    source_boss_handoff_fixtures::with_client_peer_policy,
    srx3_native_source_cast_fixtures::{NativeOwnerClock, settle_monster_melee_at},
};
use super::{
    AttackCase, ComposedFreshAdmission, ExactActorRef, Harness, TestResult, assert_distant,
    player_health, run_case, saved_vitals,
};
use crate::gameplay_transport::connection::LivenessPolicy;
use oteryn_protocol_oteryn::presentation::PresentationEventKind;
use oteryn_session::SessionEvent;

#[test]
fn client_e2e_w01c_hunter_arrow_damage_and_duplicate_turn_suppression() -> TestResult {
    run_case("client_e2e_w01c", AttackCase::ClientHunter)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    monster: ExactActorRef,
) -> TestResult {
    let player = admitted.runtime_actor.ok_or("Hunter target")?;
    let session = admitted.game_session_id;
    let clock = NativeOwnerClock::new(owner);
    let start = owner.owner_now().get() + 2_000_000;
    clock.set(start);
    let policy = LivenessPolicy {
        interval: Duration::from_millis(250),
        missed_limit: 12,
    };
    with_client_peer_policy(owner, admitted, policy, async |mut peer| {
        let before = peer
            .actor_vitals()
            .ok_or("initial hunting target health")?
            .health;
        let mut hit = None;
        for tick in 0..32 {
            let now = start + tick * 2_000_000;
            clock.set(now);
            assert_distant(owner, monster, player).await?;
            settle_monster_melee_at(owner, now).await?;
            assert_distant(owner, monster, player).await?;
            let health = player_health(owner, player, session).await?;
            if health < before {
                hit = Some((now, health));
                break;
            }
        }
        let (now, health) = hit.ok_or("Hunter arrow dealt no damage")?;
        assert!((1..=100).contains(&(before - health)));
        peer.service_liveness(Duration::from_millis(700)).await?;
        assert_eq!(
            peer.actor_vitals().ok_or("arrow damage in client")?.health,
            health
        );
        assert!(peer.take_events().iter().any(|event| matches!(
            event, SessionEvent::Presentation(batch) if batch.value.iter().any(|cue| matches!(
                cue.kind, PresentationEventKind::Missile { missile_id: 3, .. }
            ))
        )));
        assert_eq!(owner.write_due_last_positions(true).await, 0);
        let saved = saved_vitals(h).await?;
        assert_eq!(saved.0, Some(i64::from(health)));

        settle_monster_melee_at(owner, now).await?;
        peer.service_liveness(Duration::from_millis(700)).await?;
        assert_eq!(
            peer.actor_vitals()
                .ok_or("health after duplicate pass")?
                .health,
            health
        );
        assert!(peer.take_events().iter().all(|event| !matches!(
            event,
            SessionEvent::ActorVitals(_) | SessionEvent::Presentation(_)
        )));
        assert_eq!(owner.write_due_last_positions(true).await, 0);
        assert_eq!(saved_vitals(h).await?, saved);
        Ok(())
    })
    .await?;
    Ok(())
}
