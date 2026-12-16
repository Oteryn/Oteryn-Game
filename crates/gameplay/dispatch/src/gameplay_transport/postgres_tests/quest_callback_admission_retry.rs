use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::gameplay_transport::{
    connection::{FreshAdmissionAuthority, join_stage},
    fixture_checkout,
};
use std::future::{Future, poll_fn};
use std::task::Poll;
use std::time::Duration;
use tokio::time::Instant;

#[test]
fn grizzly_callback_lookup_keeps_the_spell_lane_outside_the_holder_wait() {
    let source = include_str!("../grizzly_boss/cleanup.rs");
    let (retry, _) = source
        .split_once("impl ComposedFreshAdmission")
        .unwrap_or_default();
    let (_, retry_step) = retry.split_once(".retry_unavailable(").unwrap_or_default();
    assert!(retry_step.contains("let Some(_lookup_permit) = acquire().await"));
    assert!(retry_step.contains("lookup()"));
    let (_, cold_lookup) = source
        .split_once("checked.contains(&session)")
        .unwrap_or_default();
    let (before_lookup, _) = cold_lookup
        .split_once(".pending_grizzly_boss_entry_for_session(")
        .unwrap_or_default();
    let (before_retry, retry_call) = before_lookup.split_once("retry_grizzly_lookup(").unwrap_or_default();
    assert!(!before_retry.contains(".optional_spell_lane_permit()"));
    assert!(retry_call.contains("async || self.optional_spell_lane_permit().await"));
}

#[test]
fn fresh_quest_callback_admission_retries_busy_grizzly_lookup_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let result = super::item_look_fixtures::large_stack(|| {
        run(async |admin| {
            let harness = Harness::create_with_admission_seed(
                admin,
                "quest_callback_admission_retry",
                true,
                false,
            )
            .await?;
            prepare_current_session(&harness).await?;
            let result = {
                let seal = harness.recovery.seal_current().map_err(debug)?;
                let authority = harness
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                let dependencies = Dependencies::new()?;
                let owner = dependencies.owner(&harness, &authority);
                let mut admitted = dependencies.admitted;
                assert!(!owner.has_pending_quest_callback(admitted.game_session_id));
                let holder =
                    fixture_checkout(harness.root.checkout_semantic_pass()).map_err(debug)?;
                eprintln!(
                    "PG_EXECUTED fresh_quest_callback_admission_retries_busy_grizzly_lookup_postgres: holder occupied"
                );
                let mut preparation = std::pin::pin!(join_stage(
                    Some(Instant::now() + Duration::from_secs(3)),
                    owner.prepare_quest_callback_resume(&mut admitted),
                ));
                let first =
                    poll_fn(|context| Poll::Ready(preparation.as_mut().poll(context))).await;
                let queued = harness.root.has_holder_waiter();
                let lane_free = owner.spell_lane.try_acquire_unparked().is_some();
                holder
                    .run(|_, _| Box::pin(async { Ok(()) }))
                    .await
                    .map_err(debug)?;
                let playable = match first {
                    Poll::Ready(result) => result,
                    Poll::Pending => preparation.await,
                };
                (first, queued, lane_free, playable)
            };
            harness.cleanup().await?;
            let (first, queued, lane_free, playable) = result;
            assert!(
                first.is_pending() && queued,
                "fresh admission did not join the holder queue for the Grizzly lookup: {first:?}"
            );
            assert!(lane_free, "holder wait must not reserve the spell lane");
            assert_eq!(playable, Some(true), "fresh admission must be playable");
            Ok(())
        })
    });
    if result.is_ok() {
        eprintln!("PG_CASE_RAN quest_callback_admission_retry {}", started.elapsed().as_millis());
    }
    result
}

#[test]
fn initial_chat_speaker_distinguishes_held_root_from_absent_session_postgres() -> TestResult {
    use crate::foundation::GameSessionId;
    use crate::gameplay_transport::{AdmissionRetryBudget, connection::AdmissionRefusal};

    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::item_look_fixtures::large_stack(|| {
        run(async |admin| {
            let harness = Harness::create_with_admission_seed(
                admin,
                "initial_chat_speaker_cause",
                true,
                false,
            )
            .await?;
            prepare_current_session(&harness).await?;
            let result = async {
                let seal = harness.recovery.seal_current().map_err(debug)?;
                let authority = harness
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                let dependencies = Dependencies::new()?;
                let owner = dependencies.owner(&harness, &authority);
                let session = dependencies.admitted.game_session_id;
                let holder =
                    fixture_checkout(harness.root.checkout_semantic_pass()).map_err(debug)?;
                let expired = join_stage(
                    Some(Instant::now() - Duration::from_millis(1)),
                    async {
                        let retry =
                            AdmissionRetryBudget::for_foreground_command(&harness.root)
                                .map_err(debug)?;
                        Ok::<_, Box<dyn std::error::Error>>(
                            owner.chat_admission_details_observed(session, &retry).await,
                        )
                    },
                )
                .await
                .ok_or("missing join stage")??;
                holder.run(|_, _| Box::pin(async { Ok(()) })).await?;
                assert!(matches!(
                    expired,
                    Err((AdmissionRefusal::Unavailable, "root_not_ready"))
                ));
                harness.root.await_ready().await?;
                let retry = AdmissionRetryBudget::for_foreground_command(&harness.root)
                    .map_err(debug)?;
                let approved = owner.chat_admission_details_observed(session, &retry).await;
                assert!(approved.is_ok(), "approved Character has durable speaker facts");
                let unused = GameSessionId::decode(&super::fixture::id(99)).map_err(debug)?;
                assert_ne!(session, unused);
                let absent = owner.chat_admission_details_observed(unused, &retry).await;
                assert!(matches!(
                    absent,
                    Err((AdmissionRefusal::Rejected, "facts_missing"))
                ));
                Ok::<_, Box<dyn std::error::Error>>(())
            }
            .await;
            harness.cleanup().await?;
            result?;
            eprintln!("POSTGRES_CASE_COMPLETED initial_chat_speaker_distinguishes_held_root_from_absent_session_postgres");
            Ok(())
        })
    })
}
