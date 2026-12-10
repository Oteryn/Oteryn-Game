use std::time::Duration;

use super::super::{
    AdmittedSession,
    source_boss_handoff_fixtures::with_client_peer_policy,
    srx3_native_source_cast_fixtures::{NativeOwnerClock, settle_monster_melee_at},
};
use super::{
    AttackCase, ComposedFreshAdmission, ExactActorRef, Harness, TestResult, debug, run_case,
    saved_vitals,
};
use crate::gameplay_transport::connection::LivenessPolicy;
use oteryn_session::EntityRef;

#[test]
fn client_e2e_w01a_rat_chases_then_flees_and_cannot_bite_at_range() -> TestResult {
    run_case("client_e2e_w01a", AttackCase::ClientRat)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    monster: ExactActorRef,
) -> TestResult {
    let rat = EntityRef {
        identity: monster.placement_identity(),
        generation: monster.actor_local_generation(),
    };
    let clock = NativeOwnerClock::new(owner);
    let start = owner.owner_now().get() + 2_000_000;
    clock.set(start);
    assert_eq!(owner.write_due_last_positions(true).await, 0);
    let saved = saved_vitals(h).await?;
    let policy = LivenessPolicy {
        interval: Duration::from_millis(250),
        missed_limit: 12,
    };
    with_client_peer_policy(owner, admitted, policy, async |mut peer| {
        let distance = |peer: &oteryn_session::Session<_>| -> TestResult<u32> {
            let player = peer.world_spatial().actor_position;
            let rat_pos = peer
                .world_entities()
                .and_then(|entities| entities.get(&rat))
                .ok_or("visible rat")?
                .position;
            Ok(player.x.abs_diff(rat_pos.x) + player.y.abs_diff(rat_pos.y))
        };
        let initial = distance(&peer)?;
        assert_eq!(initial, 3);
        let health = peer.actor_vitals().ok_or("player health")?.health;
        settle_monster_melee_at(owner, start).await?;
        peer.service_liveness(Duration::from_millis(650)).await?;
        let chased = distance(&peer)?;
        assert!(chased < initial);
        assert_eq!(
            peer.actor_vitals()
                .ok_or("health after distant attempt")?
                .health,
            health
        );
        assert_eq!(owner.write_due_last_positions(true).await, 0);
        assert_eq!(saved_vitals(h).await?, saved);

        owner
            .runtime
            .lock()
            .await
            .set_test_creature_health(monster, 5)
            .map_err(debug)?;
        clock.set(start + 2_000_000);
        settle_monster_melee_at(owner, start + 2_000_000).await?;
        peer.service_liveness(Duration::from_millis(650)).await?;
        assert!(distance(&peer)? > chased);
        assert_eq!(
            peer.actor_vitals()
                .ok_or("health while the rat flees")?
                .health,
            health
        );
        assert_eq!(saved.0, Some(i64::from(health)));
        assert_eq!(owner.write_due_last_positions(true).await, 0);
        assert_eq!(saved_vitals(h).await?, saved);
        Ok(())
    })
    .await?;
    Ok(())
}
