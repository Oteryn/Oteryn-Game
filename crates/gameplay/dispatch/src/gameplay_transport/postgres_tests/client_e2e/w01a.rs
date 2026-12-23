use std::time::Duration;

use super::super::{
    AdmittedSession,
    client_e2e_combat_wait as combat_wait,
    client_e2e_runtime::play_selected,
    srx3_native_source_cast_fixtures::{
        NativeOwnerClock, next_native_melee_deadline, settle_monster_melee_at,
    },
};
use super::{
    AttackCase, ComposedFreshAdmission, ExactActorRef, Harness, TestResult, assert_distant, debug,
    run_case, saved_vitals,
};
use crate::durability::DurabilityRoot;
use oteryn_session::EntityRef;

#[test]
fn client_e2e_w01a_rat_chases_then_flees_and_cannot_bite_at_range() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_case("client_e2e_w01a", AttackCase::ClientRat)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    monster: ExactActorRef,
) -> TestResult {
    let player = admitted.runtime_actor.ok_or("rat chase target")?;
    {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let state = states
            .get_mut(&runtime, player, admitted.game_session_id)
            .ok_or("rat chase target vitals")?;
        // With both pools full, a classed character saves NULL for health and mana.
        state.restore_saved_vitals(state.vitals().health, 0);
    }
    let rat = EntityRef {
        identity: monster.placement_identity(),
        generation: monster.actor_local_generation(),
    };
    let clock = NativeOwnerClock::new(owner);
    let start = owner.owner_now().get() + 2_000_000;
    clock.set(start);
    assert_eq!(owner.write_due_last_positions(true).await, 0);
    let saved = saved_vitals(h).await?;
    play_selected(owner, admitted, async |mut peer| {
        let player_position = peer.world_spatial().actor_position;
        let owner_distance = async || -> TestResult<u32> {
            let at = owner
                .runtime
                .lock()
                .await
                .read_actor_position(monster)
                .map_err(debug)?
                .position();
            Ok(player_position.x.abs_diff(at.x) + player_position.y.abs_diff(at.y))
        };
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
        let chased_at = drive_until(owner, &clock, start, async || {
            Ok(owner_distance().await? < initial)
        })
        .await?;
        assert_distant(owner, monster, player).await?;
        combat_wait::for_client_state(&mut peer, "rat chase", |peer| {
            distance(peer).is_ok_and(|distance| distance < initial)
        })
        .await?;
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
        let next = next_native_melee_deadline(owner).await?;
        assert!(next > chased_at);
        drive_until(owner, &clock, next, async || {
            let distance = owner_distance().await?;
            let fleeing = owner
                .states
                .spell_states
                .lock()
                .await
                .monster_melee
                .creature_ai
                .state(monster)
                .is_some_and(|state| state.is_fleeing());
            Ok(fleeing && distance > chased)
        })
        .await?;
        combat_wait::for_client_state(&mut peer, "rat retreat", |peer| {
            distance(peer).is_ok_and(|distance| distance > chased)
        })
        .await?;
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

async fn drive_until(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    clock: &NativeOwnerClock<'_>,
    mut now: u64,
    mut moved: impl AsyncFnMut() -> TestResult<bool>,
) -> TestResult<u64> {
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            clock.set(now);
            // The wire server shares this task. Its no-wait holder attempts must not forbid this
            // independent creature turn to wait for the holder.
            DurabilityRoot::with_holder_owner(settle_monster_melee_at(owner, now)).await?;
            if moved().await? {
                return Ok(now);
            }
            // Think can schedule a separate step after the instant just drained.
            now = next_native_melee_deadline(owner).await?;
        }
    })
    .await
    .map_err(|_| "timed out advancing Rat AI to the expected movement")?
}
