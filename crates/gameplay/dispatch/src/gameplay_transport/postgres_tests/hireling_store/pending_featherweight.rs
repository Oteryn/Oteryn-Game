use super::{
    Case, Harness, Ledger, TestResult, command, debug, exercise_sword, id, new_hire, uuid,
};
use crate::durability::imbuement::{ImbuementCheckpoint, ImbuementElapsed};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::ItemWeightLookup;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::AdmittedSession;
use crate::gameplay_transport::item_ref_admission::NativeInboxItemWeights;
use crate::gameplay_transport::store;
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::store as wire;
use std::sync::Mutex;
use std::time::Duration;

#[test]
fn store_refuses_item_and_hireling_when_featherweight_becomes_pending() -> TestResult {
    if !super::enabled() {
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run(
        "store-pending-featherweight",
        || super::scenario(Case::PendingFeatherweight),
    )
}

pub(super) async fn scenario(
    harness: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    ledger: &Mutex<Ledger>,
) -> TestResult {
    // One pinned gold coin weighs 0.01 oz; a filler of coins needs more stacks than the
    // fixture has item ids.
    const ARROW: &str = "oteryn:item.tibia.i3447";
    let session = admitted.game_session_id;
    let fence = admitted.item_fence.ok_or("item fence")?;
    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native item weights")?;
    let weights = NativeInboxItemWeights::new(native, owner);
    let (base, carried) = owner
        .root
        .read_inventory_capacity(owner.character, owner.holder, fence, None, &weights)
        .await?
        .ok_or("base capacity")?;
    let item_weight = |key: &str| {
        weights
            .weight_of(&TypedDefinitionRef {
                family: "Item".into(),
                production_key: key.into(),
                revision_ref: "definition-r1".into(),
            })
            .map(u64::from)
            .map_err(debug)
    };
    let empty = carried + item_weight("oteryn:item.tibia.i2854")?;
    let arrow = item_weight(ARROW)?;
    assert!(arrow > 0);
    let mut arrows = base
        .checked_sub(empty)
        .ok_or("empty carrying capacity")?
        .div_ceil(arrow)
        + 1;
    let mut stacks = Vec::new();
    while arrows > 0 {
        let stack = arrows.min(100);
        stacks.push((ARROW, i64::try_from(stack)?));
        arrows -= stack;
    }
    super::super::item_look_fixtures::seed_main_backpack(harness, &stacks).await?;

    let remaining = 60_000;
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let occurrence: String = sqlx::query_scalar(
        "INSERT INTO game_item_imbuements(item_instance_id,slot,category,imbuement_key,imbuement_revision,tier,remaining_ms,applying_occurrence_id,applying_transaction_id)
         VALUES(encode($1,'hex')::uuid,0,8,'oteryn:imbuement.featherweight','r1',3,$2,game_character_uuid_v7(),game_character_uuid_v7())
         RETURNING applying_occurrence_id::text",
    )
    .bind(id(70).as_slice())
    .bind(i64::from(remaining))
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    let actor = admitted.runtime_actor.ok_or("admitted actor")?;
    let observe_worn = async || -> TestResult {
        let current = owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .ok_or("checkpoint fence")?;
        let _permit = owner.spell_lane_permit().await?;
        assert!(
            owner
                .checkpoint_imbuement_equipment(actor, session, current)
                .await
        );
        Ok(())
    };
    observe_worn().await?;

    for (index, (seed, (kind, payload))) in [
        (53, exercise_sword(53)?),
        (54, command(54, 25440, 150, Some(new_hire("Taylor Moon")))?),
    ]
    .into_iter()
    .enumerate()
    {
        let command_id = admitted.continuity.next_command_id + 2 * u64::try_from(index)?;
        let calls = ledger.lock().map_err(debug)?.calls;
        let mut blocker = harness.pool.begin().await?;
        let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *blocker)
            .await?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:store-purchase:'||encode($1,'hex'),0))")
            .bind(id(seed).as_slice()).execute(&mut *blocker).await?;
        let dispatch = |command_id| store::execute(owner, admitted, command_id, kind, &payload);
        let purchase = dispatch(command_id);
        tokio::pin!(purchase);
        tokio::select! {
            reply = &mut purchase => return Err(format!("Store skipped reservation barrier: {reply:?}").into()),
            waiting = super::super::store_fixtures::wait_for_advisory_waiter(&harness.pool, pid) => waiting?,
        }
        // The reservation is blocked after constructing its weight lookup. Retain a checkpoint
        // whose SQL write failed, and leave the durable lifetime positive. Since #3674 only a
        // failed write suspends a retained request; one still in flight stays available.
        let timed = &owner.states.timed_items;
        let now = owner.owner_now().get();
        timed
            .imbuement_clocks()
            .get_mut(&session)
            .ok_or("imbuement clock")?
            .retain_failed_request(
                now,
                ImbuementCheckpoint {
                    transaction_id: id(seed + 10),
                    changes: vec![ImbuementElapsed {
                        item: uuid(&id(70)),
                        occurrence: occurrence.clone(),
                        before_ms: remaining,
                        after_ms: 0,
                    }],
                },
            );
        blocker.rollback().await?;
        let refused = tokio::time::timeout(Duration::from_secs(3), &mut purchase).await?;
        assert_eq!(
            ledger.lock().map_err(debug)?.calls,
            calls,
            "pending Featherweight allowed request {seed} to reach Platform"
        );
        assert_eq!(refused.0, CommandStatus::Accepted);
        assert_eq!(
            wire::decode_purchase_result(&refused.1)
                .map_err(debug)?
                .code,
            wire::StorePurchaseCode::OfferUnavailable
        );

        // With active Featherweight, the same purchase fits. This also proves the
        // refusal left no retained answer that would prevent a retry.
        timed.imbuement_clocks().remove(&session);
        observe_worn().await?;
        let accepted = dispatch(command_id + 1).await;
        assert_eq!(accepted.0, CommandStatus::Accepted);
        assert_eq!(
            wire::decode_purchase_result(&accepted.1)
                .map_err(debug)?
                .code,
            wire::StorePurchaseCode::Accepted
        );
        assert_eq!(ledger.lock().map_err(debug)?.calls, calls + 1);
    }
    Ok(())
}
