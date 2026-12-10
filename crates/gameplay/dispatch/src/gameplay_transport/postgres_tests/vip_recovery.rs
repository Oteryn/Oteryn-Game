use super::{
    Dependencies, TestResult,
    fixture::{Harness, debug, run},
    house_transfer_fixtures::prepare_owned_session,
    initialize_positioned_actor_with_lease,
};
use crate::durability::{fresh_admission::FreshAdmissionStore, with_commit_transport_loss};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::{
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    connection::{ControlLossResult, FirstEntryOutcome},
};
use oteryn_protocol_oteryn::vip as wire;
use std::{
    future::{Future, poll_fn},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    task::Poll,
};

#[test]
fn vip_lost_commit_reply_and_unreadable_receipt_recover_original_ordinal() -> TestResult {
    run_case(false)
}

#[test]
fn vip_rolled_back_commit_replays_encoded_refusal() -> TestResult {
    run_case(true)
}

fn run_case(rollback: bool) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("vip-recovery", move || {
        run(async move |admin| {
            super::reset();
            let started = std::time::Instant::now();
            let h = Harness::create_with_admission_seed(admin, "vip_recovery", true, false).await?;
            let result = scenario(&h, rollback).await;
            h.cleanup().await?;
            result?;
            eprintln!(
                "PG_MARKER vip original receipt recovered elapsed={:?}",
                started.elapsed()
            );
            Ok(())
        })
    })
}

async fn scenario(h: &Harness, rollback: bool) -> TestResult {
    prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let owner = deps.owner(h, &authority);
    initialize_positioned_actor_with_lease(&owner, &deps).await?;
    let mut admitted = deps.admitted;
    let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(admitted.game_session_id)
        .await?;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("VIP fence")?;
    admitted.item_fence = Some(fence);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[wire::CAPABILITY_VIP_V1])
            .ok_or("VIP capability")?;
    let command = wire::encode_request(&wire::Request {
        operation: wire::Operation::FriendDisclosure,
        number: 1,
        text: String::new(),
        icon: 0,
        notify: false,
        groups: vec![1],
    })
    .map_err(debug)?;
    assert!(admitted.continuity.selected_capabilities.command_selected(command.0));
    let commands = [command];
    let reference = CommandRef::new(
        admitted.game_session_id,
        CommandId::new(admitted.continuity.next_command_id).map_err(debug)?,
    );
    let ingress = &owner.states.command_ingress;
    let serving = async {
        let mut operation = std::pin::pin!(super::store_fixtures::serve(
            &owner,
            &mut admitted,
            &commands
        ));
        let before_write = poll_fn(|cx| match operation.as_mut().poll(cx) {
            Poll::Ready(result) => Poll::Ready(Some(result)),
            // The lookup returns None while a bound original still has an active transport.
            Poll::Pending
                if ingress
                    .pending_use_receipt(reference.game_session_id(), Some(fence))
                    .is_none() =>
            {
                Poll::Ready(None)
            }
            Poll::Pending => Poll::Pending,
        })
        .await;
        if let Some(result) = before_write {
            return Err(format!("VIP completed before binding the ordinal: {result:?}").into());
        }
        let replies = if rollback {
            let armed = Arc::new(AtomicBool::new(true));
            let replies = with_commit_transport_loss(Arc::clone(&armed), operation).await;
            assert!(!armed.load(Ordering::Acquire), "the VIP write reached COMMIT");
            replies
        } else {
            let (replies, stalled) = crate::durability::with_stalled_commit_response(operation).await;
            assert!(stalled, "the real VIP writer must commit before losing its reply");
            replies
        };
        assert!(replies?.is_empty());
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    tokio::time::timeout(std::time::Duration::from_secs(20), serving).await??;
    assert!(ingress.pending_reconciliation(reference));
    owner.root.await_ready().await?;
    assert_eq!(
        owner
            .lose_control_for_cause(admitted, std::time::Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded,
    );
    let armed = Arc::new(AtomicBool::new(true));
    assert_eq!(
        with_commit_transport_loss(
            Arc::clone(&armed),
            owner.recover_pending_use_receipt(&admitted)
        )
        .await,
        None,
    );
    assert!(
        !armed.load(Ordering::Acquire),
        "exercise the actual VIP receipt read"
    );
    assert!(ingress.pending_reconciliation(reference));
    owner.root.await_ready().await?;
    let (_, payload) = super::item_mutation_receipt::recover(&owner, admitted, reference).await?;
    if rollback {
        assert_eq!(payload, wire::encode_result(10, 0, 0, 0, "").map_err(debug)?);
    } else {
        assert_eq!(wire::decode_result(&payload).map_err(debug)?.code, 1);
    }
    let effects: (i64, bool) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_account_friend_receipts),
         EXISTS(SELECT 1 FROM game_account_social_profiles WHERE public_main AND account_id =
           (SELECT account_id FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid))",
    ).bind(fence.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(effects, if rollback { (0, false) } else { (1, true) });
    Ok(())
}
