use super::fixture::{Harness, debug};
use super::srx3_native_source_cast_fixtures::NativeOwnerClock;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::gameplay_transport::attack::CombatContinuity;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_protocol_oteryn::{attack, decode_state_delta, decode_wire_envelope};
use std::future::{Future, poll_fn};
use std::task::Poll;
use std::time::Duration;

#[test]
fn fight_projection_clears_when_owner_wait_crosses_the_last_hit_deadline() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run("combat-projection", move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(Box::pin(async move {
                let h =
                    Harness::create_with_admission_seed(admin, "combat_projection", false, false)
                        .await?;
                let result = exercise(&h).await;
                result.and(h.cleanup().await)
            }))
    })
}

async fn exercise(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let owner = deps.owner(h, &authority);
    let actor = deps.actor;
    let session = deps.admitted.game_session_id;
    let clock = NativeOwnerClock::new(&owner);
    clock.set(1_000_000);
    let first_deadline = {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        let mut attack = owner.states.attack.lock().await;
        attack.record_hit_taken(&runtime, actor, session, owner.owner_now());
        let first_deadline = attack
            .in_fight_until(actor, session, owner.owner_now())
            .ok_or("first fight deadline")?;
        clock.set(2_000_000);
        attack.record_hit_taken(&runtime, actor, session, owner.owner_now());
        first_deadline
    };
    let final_deadline = owner
        .combat_lock_fact(actor, session)
        .await
        .pve_in_fight_until
        .ok_or("renewed fight deadline")?;
    assert!(final_deadline > first_deadline);

    let step = Duration::from_millis(1);
    let step_micros = u64::try_from(step.as_micros())?;
    let before_expiry = final_deadline.get() - step_micros;
    clock.set(before_expiry);
    let before = owner
        .observe_combat_state(actor, session)
        .await
        .ok_or("combat state")?;
    assert!(
        before.in_fight,
        "the last hit must renew the flag through its deadline"
    );
    let mut continuity = CombatContinuity::FRESH;
    let (base, _) = continuity.snapshot(&before).ok_or("combat snapshot")?;
    continuity.snapshot_sent(base, before);

    let attack = owner.states.attack.lock().await;
    tokio::time::pause();
    let paused_at = tokio::time::Instant::now();
    let mut projection = std::pin::pin!(owner.observe_combat_state(actor, session));
    let waiting = poll_fn(|cx| Poll::Ready(projection.as_mut().poll(cx).is_pending())).await;
    tokio::time::advance(step).await;
    let elapsed = paused_at.elapsed();
    clock.set(final_deadline.get());
    drop(attack);
    let expired = projection.await;
    tokio::time::resume();

    assert!(waiting, "projection must wait on the attack owner");
    assert_eq!(elapsed, step);
    let expired = expired.ok_or("expired combat state")?;
    assert!(
        !expired.in_fight,
        "a projection resumed at the last renewal deadline must clear in_fight"
    );
    let (_, frame) = continuity
        .delta(1, 0, expired)
        .flatten()
        .ok_or("fight-clear frame")?;
    let envelope = decode_wire_envelope(&frame).map_err(debug)?;
    let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
    assert_eq!(delta.domain_id, attack::STATE_DOMAIN_ACTOR_COMBAT_STATE);
    assert_eq!(delta.base_revision, base);
    assert_eq!(
        attack::decode_actor_combat_state(delta.payload).map_err(debug)?,
        expired
    );
    Ok(())
}
