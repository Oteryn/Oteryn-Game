use std::time::Duration;

use super::super::{
    AdmittedSession,
    client_e2e_runtime::play_selected,
    srx3_native_source_cast_fixtures::{NativeOwnerClock, settle_monster_melee_at},
};
use super::{
    AttackCase, ComposedFreshAdmission, ExactActorRef, Harness, TestResult, assert_distant,
    debug, player_health, run_case, saved_vitals,
};
use crate::durability::{DurabilityRoot, observe_checkout_refusal};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_protocol_oteryn::presentation::PresentationEventKind;
use oteryn_session::{Session, SessionEvent};

#[test]
fn client_e2e_w01c_hunter_arrow_damage_and_duplicate_turn_suppression() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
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
    let source = owner
        .runtime
        .lock()
        .await
        .read_actor_position(monster)
        .map_err(debug)?
        .position();
    play_selected(owner, admitted, async |mut peer| {
        let before = peer
            .actor_vitals()
            .ok_or("initial hunting target health")?
            .health;
        let mut hit = None;
        for tick in 0..32 {
            let now = start + tick * 2_000_000;
            clock.set(now);
            {
                let mut runtime = owner.runtime.lock().await;
                crate::movement::relocate::relocate_creature(
                    &mut runtime,
                    monster,
                    owner.movement_cells(),
                    &std::collections::BTreeSet::new(),
                    source,
                )
                .map_err(debug)?;
            }
            assert_distant(owner, monster, player).await?;
            // The wire server shares this task. Its no-wait holder attempts must not forbid this
            // independent creature turn to wait for the holder.
            DurabilityRoot::with_holder_owner(settle_monster_melee_at(owner, now)).await?;
            assert_distant(owner, monster, player).await?;
            let health = player_health(owner, player, session).await?;
            if health < before {
                hit = Some((now, health));
                break;
            }
        }
        let (now, health) = hit.ok_or("Hunter arrow dealt no damage")?;
        assert!((1..=100).contains(&(before - health)));
        let visuals = owner.observe_creature_visuals(0);
        let arrow = |event: &SessionEvent| matches!(
            event, SessionEvent::Presentation(batch) if batch.value.iter().any(|cue| matches!(
                cue.kind, PresentationEventKind::Missile { missile_id: 3, .. }
            ))
        );
        let events = tokio::time::timeout(Duration::from_secs(20), async {
            let mut events = Vec::new();
            while !events.iter().any(arrow)
                || !peer.actor_vitals().is_some_and(|vitals| vitals.health == health)
            {
                events.extend(peer.wait_for_events(Duration::from_secs(20)).await?);
            }
            Ok::<_, oteryn_session::SessionError>(events)
        })
        .await
        .map_err(|_| "timed out waiting for the Hunter arrow and health update")??;
        assert_eq!(
            peer.actor_vitals().ok_or("arrow damage in client")?.health,
            health
        );
        assert!(events.iter().any(arrow));
        checkpoint_positions(owner, &mut peer).await?;
        let saved = saved_vitals(h).await?;
        assert_eq!(saved.0, Some(i64::from(health)));

        DurabilityRoot::with_holder_owner(settle_monster_melee_at(owner, now)).await?;
        assert_eq!(player_health(owner, player, session).await?, health);
        assert_eq!(owner.observe_creature_visuals(0), visuals);
        // Process the first no-op reply's publication tail before the second reply.
        for _ in 0..2 {
            peer.use_object(b"fixture:absent-placement", 0).await?;
        }
        assert_eq!(
            peer.actor_vitals()
                .ok_or("health after duplicate pass")?
                .health,
            health
        );
        checkpoint_positions(owner, &mut peer).await?;
        assert!(peer.take_events().iter().all(|event| !matches!(
            event,
            SessionEvent::ActorVitals(_) | SessionEvent::Presentation(_)
        )));
        assert_eq!(saved_vitals(h).await?, saved);
        Ok(())
    })
    .await?;
    Ok(())
}

async fn checkpoint_positions(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    peer: &mut Session<tokio::io::DuplexStream>,
) -> TestResult {
    // A failed batch stays due. Retry only when that attempt observed a refused checkout,
    // since the live connection can take the holder between the fence read and the write.
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let (failed, busy) =
                observe_checkout_refusal(owner.write_due_last_positions(true)).await;
            if failed == 0 || busy.is_none() {
                assert_eq!(failed, 0, "Hunter position checkpoint");
                return Ok(());
            }

            peer.service_liveness(Duration::from_millis(50)).await?;
            if let Err(error) = owner.root.await_ready().await
                && !error.is_holder_unavailable()
            {
                return Err(error.into());
            }
        }
    })
    .await
    .map_err(|_| "timed out waiting for the Hunter position checkpoint")?
}
