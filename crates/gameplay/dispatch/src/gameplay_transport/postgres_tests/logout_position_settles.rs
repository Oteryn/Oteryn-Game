use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::GameSessionState;
use crate::foundation::owner_timer::SemanticTimeMicros;
use crate::gameplay_transport::connection::{GraceExpiryResult, LogoutReply};
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::gameplay_transport::logout::{DURABILITY_RETRY_BARRIER, RetryBarrier};
use crate::gameplay_transport::{
    ComposedFreshAdmission, TerminalRelease, character_gameplay_fence, item_fence_of,
};
use oteryn_protocol_oteryn::logout::LogoutResult;
use std::time::Duration;

const FOOD_SECONDS: u16 = 144;

#[test]
fn logout_waits_for_a_settling_commit_and_saves_the_current_food() -> TestResult {
    logout_with_pending_commit(true, false)
}

#[test]
fn logout_completes_without_a_position_when_the_commit_never_settles() -> TestResult {
    logout_with_pending_commit(false, false)
}

/// Its memory shows what the refused save did not store, such as the healing of a potion that is
/// still in the backpack.
#[test]
fn a_release_after_a_refused_save_keeps_the_stored_values() -> TestResult {
    logout_with_pending_commit(true, true)
}

/// The player died in play that was refused for good. That death can never be stored, so the
/// release lets it go instead of trying it again for ever.
#[test]
fn a_release_after_a_refused_save_drops_a_death_of_that_play() -> TestResult {
    run_async(async move |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "logout_dead", true, false).await?;
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let owner = deps.owner(&harness, &authority);
        let (actor, session) = (deps.actor, deps.admitted.game_session_id);
        deps.initialize(&owner).await;
        deps.bind_current_lease(&owner).await?;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        let fence = character_gameplay_fence::current(&owner, session, false)
            .await
            .ok_or("gameplay fence")?;
        assert!(owner.track_restored(session, actor, &AdmissionPosition::FirstLogin, fence));
        let store = FreshAdmissionStore::from_root(harness.root.clone());
        let (current, _) = store.current_session_at(session).await?;
        let mut admitted = deps.admitted;
        admitted.item_fence = item_fence_of(current);
        owner.open_list(true).await.ok_or("the list")?;
        let (_, binding) = owner.logout_preflight(admitted).await.map_err(debug)?;
        let journal = owner.states.journal.get().ok_or("the open list")?;
        journal.drop_play_for_test(session);
        {
            let mut runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let now = SemanticTimeMicros::from_micros(owner.owner_now().get());
            states
                .apply_creature_damage(&mut runtime, actor, session, 100_000, now)
                .ok_or("damage")?;
            assert!(states.player_death(&runtime, actor, session).is_some());
        }
        let released =
            Box::pin(owner.release_terminal(admitted, TerminalRelease::Logout(binding.transport)))
                .await;
        assert_eq!(released, GraceExpiryResult::Released);
        let (row, _) = store.current_session_at(session).await?;
        assert_eq!(row.session_state(), GameSessionState::Terminal);
        let stored: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_character_pending_respawns WHERE character_id = encode($1, 'hex')::uuid",
        )
        .bind(id(41).as_slice())
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(
            stored, 0,
            "the death went with the play that was not stored"
        );
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

/// The player eats, and one commit of the actor is still pending when the session ends.
async fn eat_with_pending_commit(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
) -> TestResult {
    let (actor, session) = (deps.actor, deps.admitted.game_session_id);
    let now_ms = owner.owner_now().get() / 1_000;
    let runtime = deps.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    let state = states
        .get_mut(&runtime, actor, session)
        .ok_or("actor state")?;
    let fed = state.after_food(FOOD_SECONDS, now_ms).ok_or("fed actor")?;
    *state = fed;
    states.enchanting_pending.push((actor, session));
    Ok(())
}

fn logout_with_pending_commit(settles: bool, refused_save: bool) -> TestResult {
    run_async(async move |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "logout_position", true, false).await?;
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let owner = deps.owner(&harness, &authority);
        let (actor, session) = (deps.actor, deps.admitted.game_session_id);
        deps.initialize(&owner).await;
        deps.bind_current_lease(&owner).await?;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        let fence = character_gameplay_fence::current(&owner, session, false)
            .await
            .ok_or("gameplay fence")?;
        assert!(owner.track_restored(session, actor, &AdmissionPosition::FirstLogin, fence));
        let store = FreshAdmissionStore::from_root(harness.root.clone());
        let (current, _) = store.current_session_at(session).await?;
        let mut admitted = deps.admitted;
        admitted.item_fence = item_fence_of(current);

        if refused_save {
            owner.open_list(true).await.ok_or("the list")?;
            let journal = owner.states.journal.get().ok_or("the open list")?;
            journal.drop_play_for_test(session);
        }

        let barrier = RetryBarrier::default();
        if settles {
            let (_, binding) = owner.logout_preflight(admitted).await.map_err(debug)?;
            eat_with_pending_commit(&owner, &deps).await?;
            // The release meets the pending commit; the commit settles while it waits.
            let release = Box::pin(DURABILITY_RETRY_BARRIER.scope(
                (
                    "release_position_pending",
                    std::cell::Cell::new(Some(barrier.clone())),
                ),
                owner.release_terminal(admitted, TerminalRelease::Logout(binding.transport)),
            ));
            let settle = async {
                tokio::time::timeout(Duration::from_secs(10), barrier.0.notified())
                    .await
                    .map_err(|_| "the release never waited for the pending commit")?;
                assert!(deps.runtime.try_lock().is_ok(), "the wait holds no runtime");
                owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .enchanting_pending
                    .retain(|entry| *entry != (actor, session));
                barrier.1.notify_one();
                Ok::<_, Box<dyn std::error::Error>>(())
            };
            let (released, settled) = tokio::join!(release, settle);
            // Nothing is captured for a refused save, so its release does not wait either.
            if !refused_save {
                settled?;
            }
            assert_eq!(released, GraceExpiryResult::Released);
        } else {
            // The commit appears after the preflight, which refuses a logout that it finds.
            let logout = Box::pin(DURABILITY_RETRY_BARRIER.scope(
                (
                    "before_logout_release",
                    std::cell::Cell::new(Some(barrier.clone())),
                ),
                owner.logout_session(admitted),
            ));
            let eat = async {
                tokio::time::timeout(Duration::from_secs(10), barrier.0.notified())
                    .await
                    .map_err(|_| "the logout never reached its release")?;
                eat_with_pending_commit(&owner, &deps).await?;
                barrier.1.notify_one();
                Ok::<_, Box<dyn std::error::Error>>(())
            };
            let (reply, eaten) = tokio::join!(logout, eat);
            eaten?;
            assert_eq!(reply, LogoutReply::Result(LogoutResult::Accepted));
        }

        let (row, _) = store.current_session_at(session).await?;
        assert_eq!(row.session_state(), GameSessionState::Terminal);
        // The food column counts down with the owner clock, so only its size is fixed.
        let food: Option<i32> = sqlx::query_scalar(
            "SELECT rest[2] FROM game_character_last_positions WHERE character_id = encode($1, 'hex')::uuid",
        )
        .bind(id(41).as_slice())
        .fetch_optional(&harness.pool)
        .await?
        .flatten();
        let full = i32::from(FOOD_SECONDS) * 1_000;
        if refused_save {
            assert_eq!(food.unwrap_or(0), 0, "the live values were not saved");
            // The conditions of a drink that is still in the backpack are not stored either.
            let conditions: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_character_condition_snapshots WHERE character_id = encode($1, 'hex')::uuid",
            )
            .bind(id(41).as_slice())
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(conditions, 0, "the live conditions were not saved");
        } else if settles {
            let food = food.ok_or("the release wrote no last position")?;
            assert!((full / 2..=full).contains(&food), "saved food {food}");
        } else {
            assert_eq!(food.unwrap_or(0), 0, "a hidden state is not saved");
        }
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}
