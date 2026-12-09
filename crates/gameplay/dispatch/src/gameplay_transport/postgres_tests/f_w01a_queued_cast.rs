//! W01a: a retained profile proposal still addresses the original exact actor.
use super::fixture::{Harness, debug, id};
use super::loop_monster_fixtures::fixture::{dependencies, run_case};
use super::{TestResult, prepare_current_session};
use crate::foundation::ExactActorRef;
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::time::Duration;

#[test]
fn f_w01a_pending_cast_refuses_replaced_target_then_commits_one_fresh_occurrence() -> TestResult {
    run_case(async |harness| {
        prepare_current_session(harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_loop_monster(world, true);
        let active = controller.active().ok_or("active content")?;
        let (deps, rat) = dependencies(active, &pin)?;
        let mut owner = deps.owner(harness, &authority);
        owner.active_generation = Some(active);
        owner.movement_cells = deps.room.movement_cells().into();
        let session = deps.admitted.game_session_id;
        deps.initialize_player(&owner, deps.actor, session).await;

        let signal = owner
            .states
            .spell_states
            .lock()
            .await
            .native_profile_pass
            .pause_after_physical_for_test(1)
            .map_err(|()| "arm retained profile boundary")?;
        let now = SemanticTimeMicros::from_micros(10_000_000);
        // Dropping the live drain at this notification leaves the original Item consumer queued.
        tokio::time::timeout(Duration::from_secs(30), async {
            tokio::select! {
                biased;
                () = signal.notified() => Ok(()),
                () = owner.drain_monster_melee_at(now) => Err("drain returned before the retained boundary"),
            }
        }).await??;
        let paused = owner
            .states
            .spell_states
            .lock()
            .await
            .native_profile_pass
            .snapshot_for_test()
            .ok_or("retained source spell")?;
        let [(pending, _)] = paused.proposals.as_slice() else {
            return Err("expected one queued source proposal".into());
        };
        assert_eq!((pending.issuer, pending.target), (rat, deps.actor));
        assert!(committed_occurrences(harness, rat).await?.is_empty());

        let replacement = {
            let mut runtime = deps.runtime.lock().await;
            let at = runtime
                .read_actor_position(deps.actor)
                .map_err(debug)?
                .position();
            runtime
                .remove_terminal_session(session, deps.actor)
                .map_err(debug)?;
            let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
            let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime
                .initialize_source_pinned_lab_player_position(actor, session, at)
                .map_err(debug)?;
            assert_eq!(
                actor.chain_local_actor_id(),
                deps.actor.chain_local_actor_id()
            );
            assert!(actor.actor_local_generation() > deps.actor.actor_local_generation());
            actor
        };
        deps.initialize_player(&owner, replacement, session).await;
        // The cancelled drain relinquished the durable lane. Run its actual readiness pump.
        harness.root.request_ready();
        harness.root.maintain_ready_once().await?;
        owner.drain_monster_melee_at(now).await;
        assert!(
            !owner
                .states
                .spell_states
                .lock()
                .await
                .native_profile_pass
                .has_pending()
        );
        assert!(
            committed_occurrences(harness, rat).await?.is_empty(),
            "an Item spell selected for the retired generation cannot commit on its replacement"
        );

        // The new occurrence must execute normally on the next admitted turn.
        let mut accepted = None;
        for second in 11..=18 {
            let at = SemanticTimeMicros::from_micros(second * 1_000_000);
            owner.drain_monster_melee_at(at).await;
            let occurrences = committed_occurrences(harness, rat).await?;
            if !occurrences.is_empty() {
                accepted = Some((at, occurrences));
                break;
            }
        }
        let (at, occurrences) = accepted.ok_or("replacement was never targeted by a fresh cast")?;
        assert_eq!(occurrences.len(), 1);
        let states = owner.states.spell_states.lock().await;
        assert_eq!(
            states
                .monster_melee
                .creature_ai
                .state(rat)
                .and_then(|state| state.target()),
            Some(replacement)
        );
        drop(states);
        owner.drain_monster_melee_at(at).await;
        assert_eq!(committed_occurrences(harness, rat).await?, occurrences);
        eprintln!(
            "POSTGRES_CASE_COMPLETED f_w01a_pending_cast_refuses_replaced_target_then_commits_one_fresh_occurrence"
        );
        Ok(())
    })
}

async fn committed_occurrences(harness: &Harness, rat: ExactActorRef) -> TestResult<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT creature_occurrence FROM game_spell_item_receipts WHERE cause_kind=1 AND creature_placement=$1 AND spell_production_key='oteryn:ability.creature.angry_demon.attack-4' ORDER BY creature_occurrence",
    )
    .bind(rat.placement_identity().as_slice())
    .fetch_all(&harness.pool)
    .await?)
}
