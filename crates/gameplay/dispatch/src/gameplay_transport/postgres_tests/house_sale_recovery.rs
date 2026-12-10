//! Channel sale recovery uses the issuing ordinal after PostgreSQL COMMIT faults.
use super::{
    Dependencies, TestResult,
    fixture::{Harness, debug, run},
    house_transfer_fixtures::{TRANSFER_TEST_HOUSE, prepare_owned_session},
    initialize_positioned_actor_with_lease, maintain_ready,
};
use crate::durability::{
    fresh_admission::FreshAdmissionStore, observe_house_command_commit, with_commit_transport_loss,
};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{ControlLossResult, FreshAdmissionAuthority},
};
use oteryn_protocol_oteryn::{CommandStatus, house_sale as wire};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

tokio::task_local! {
    static SALE_COMMIT_FAULT: (Arc<AtomicBool>, std::cell::Cell<bool>);
}

fn lose_sale_commit(_: CommandRef) {
    let _ = SALE_COMMIT_FAULT.try_with(|(armed, reached)| {
        reached.set(true);
        armed.store(true, Ordering::Release);
    });
}

#[test]
fn house_sale_channel_lost_ack_and_unreadable_receipt_settle_postgres() -> TestResult {
    recovery_case(SaleFault::LostCommitted)
}

#[test]
fn house_sale_channel_unknown_commit_and_receipt_miss_replay_refusal_postgres() -> TestResult {
    recovery_case(SaleFault::LostRolledBack)
}

#[test]
fn house_sale_channel_transaction_timeout_sequences_refusal_postgres() -> TestResult {
    recovery_case(SaleFault::Timeout)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SaleFault {
    LostCommitted,
    LostRolledBack,
    Timeout,
}

fn recovery_case(fault: SaleFault) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("house-sale-recovery", move || {
        run(async move |admin| {
            super::reset();
            let started = std::time::Instant::now();
            let h = Harness::create_with_admission_seed(admin, "house_sale_recovery", true, false)
                .await?;
            let result = scenario(&h, fault).await;
            h.cleanup().await?;
            result?;
            eprintln!(
                "PG_MARKER house-sale fault={fault:?} elapsed={:?}",
                started.elapsed()
            );
            Ok(())
        })
    })
}

async fn scenario(h: &Harness, fault: SaleFault) -> TestResult {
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
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let (current, _) = store.current_session_at(admitted.game_session_id).await?;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("sale fixture fence")?;
    admitted.item_fence = Some(fence);
    admitted.first_entry = crate::gameplay_transport::connection::FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[wire::CAPABILITY])
            .ok_or("sale capability")?;
    sqlx::query(include_str!(
        "../../../../../../apps/game-server/tests/support/owned_house_fixture.sql"
    ))
    .bind(admitted.world_id.as_bytes().as_slice())
    .bind(TRANSFER_TEST_HOUSE)
    .bind(fence.character_id.as_bytes().as_slice())
    .execute(&h.pool)
    .await?;
    let (revision, due): (i64, i64) = sqlx::query_as(
        "SELECT revision::bigint, floor(extract(epoch FROM (statement_timestamp() + interval '2 days')) * 1000)::bigint
         FROM game_house_properties WHERE house_key=$1",
    )
    .bind(TRANSFER_TEST_HOUSE)
    .fetch_one(&h.pool)
    .await?;
    let request = wire::HouseSaleRequest {
        action: 1,
        house: TRANSFER_TEST_HOUSE.to_owned(),
        expected_revision: u64::try_from(revision)?,
        due_at_unix_ms: due,
        recipient: String::new(),
        price: 0,
        after_house: String::new(),
    };
    let payload = wire::encode_request(&request).map_err(debug)?;
    let reference = CommandRef::new(
        admitted.game_session_id,
        CommandId::new(admitted.continuity.next_command_id).map_err(debug)?,
    );
    let commands = [(wire::COMMAND, payload)];
    if fault == SaleFault::Timeout {
        sqlx::raw_sql(
            "CREATE SEQUENCE sale_fault_hits;
             CREATE FUNCTION sale_timeout() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER AS $$
             BEGIN PERFORM nextval('sale_fault_hits'); RAISE EXCEPTION 'sale COMMIT rolled back'
             USING ERRCODE='25P04'; END $$;
             CREATE CONSTRAINT TRIGGER zz_sale_timeout AFTER INSERT ON game_house_sale_commands
             DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION sale_timeout();",
        )
        .execute(&h.pool)
        .await?;
        let replies = super::store_fixtures::serve(&owner, &mut admitted, &commands).await?;
        assert!(
            sqlx::query_scalar::<_, bool>("SELECT is_called FROM sale_fault_hits")
                .fetch_one(&h.pool)
                .await?,
            "the transaction must reach the deferred COMMIT fault"
        );
        assert_eq!(replies, vec![(CommandStatus::Rejected, Vec::new())]);
        assert!(
            !owner
                .states
                .command_ingress
                .pending_reconciliation(reference)
        );
        assert_eq!(sale_receipts(h).await?, 0);
        return Ok(());
    }
    let armed = Arc::new(AtomicBool::new(false));
    let replies = SALE_COMMIT_FAULT.scope((Arc::clone(&armed), std::cell::Cell::new(false)), async {
        use std::{future::Future, task::Poll};

        let serving = observe_house_command_commit(
            lose_sale_commit,
            super::store_fixtures::serve(&owner, &mut admitted, &commands),
        );
        if fault == SaleFault::LostRolledBack {
            let result = with_commit_transport_loss(Arc::clone(&armed), serving).await;
            assert!(SALE_COMMIT_FAULT.with(|(_, reached)| reached.get()), "the sale must reach its writer");
            assert!(!armed.load(Ordering::Acquire), "the fault must hit the sale COMMIT");
            return result;
        }
        let mut serving = std::pin::pin!(serving);
        let before_commit = std::future::poll_fn(|cx| match serving.as_mut().poll(cx) {
            Poll::Ready(reply) => Poll::Ready(Some(reply)),
            Poll::Pending if armed.load(Ordering::Acquire) => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        })
        .await;
        assert!(
            before_commit.is_none(),
            "the real command must reach its writer"
        );
        let (result, stalled) = crate::durability::with_stalled_commit_response(serving).await;
        assert!(
            stalled,
            "PostgreSQL must commit before the writer loses its reply"
        );
        result
    }).await?;
    let expected_receipts = i64::from(fault == SaleFault::LostCommitted);
    assert_eq!(sale_receipts(h).await?, expected_receipts);
    assert!(replies.is_empty(), "{replies:?}");
    assert!(
        owner
            .states
            .command_ingress
            .pending_reconciliation(reference)
    );
    maintain_ready(owner.root).await?;
    assert_eq!(
        owner
            .lose_control_for_cause(admitted, std::time::Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded,
    );
    let (current, _) = store.current_session_at(admitted.game_session_id).await?;
    let epoch = current
        .current_control_loss_epoch()
        .ok_or("sale loss epoch")?;
    let armed = Arc::new(AtomicBool::new(true));
    assert_eq!(
        with_commit_transport_loss(
            Arc::clone(&armed),
            owner.recover_pending_use_receipt_at_loss(&admitted, Some(epoch)),
        )
        .await,
        None
    );
    assert!(
        !armed.load(Ordering::Acquire),
        "the retained receipt read must reach its COMMIT"
    );
    assert!(
        owner
            .states
            .command_ingress
            .pending_reconciliation(reference)
    );
    maintain_ready(owner.root).await?;
    owner
        .recover_pending_use_receipt_at_loss(&admitted, Some(epoch))
        .await
        .ok_or("settle lost sale")?;
    use crate::gameplay_transport::session_ingress::{CommandAction, SessionCommandStream};
    let ingress = &owner.states.command_ingress;
    assert!(!ingress.pending_reconciliation(reference));
    ingress
        .recover_trade_continuity(&mut admitted)
        .ok_or("sale continuity")?;
    assert!(ingress.resumable(&admitted));
    let mut stream = SessionCommandStream::open(Some(ingress), &admitted).ok_or("sale stream")?;
    let Ok(CommandAction::Replay(frame, _)) = stream.begin(
        reference.command_id().get(),
        admitted.continuity.connection_generation,
        admitted.continuity.server_sequence,
        false,
    ) else {
        return Err("House Sale must replay the original result".into());
    };
    let envelope = oteryn_protocol_oteryn::decode_wire_envelope(&frame)?;
    let result =
        oteryn_protocol_oteryn::decode_command_result(envelope.payload()).map_err(debug)?;
    assert_eq!(result.status, CommandStatus::DuplicateReplay);
    if fault == SaleFault::LostCommitted {
        let reply = wire::decode_reply(result.payload).map_err(debug)?;
        assert_eq!(reply.rows[0].move_out_state, 1);
    } else {
        assert!(result.payload.is_empty(), "the exact missing receipt must replay a refusal");
    }
    assert_eq!(sale_receipts(h).await?, expected_receipts);
    Ok(())
}

async fn sale_receipts(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM game_house_sale_commands")
            .fetch_one(&h.pool)
            .await?,
    )
}
