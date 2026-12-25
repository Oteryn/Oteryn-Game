//! A retained ambiguous request must reconcile even after its item leaves custody.
use super::*;
use crate::durability::item_timed_runtime::{TimedOperation, TimedRequest};
use crate::gameplay_transport::timed_item::ItemClock;
use sha2::{Digest, Sha256};

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: AdmittedSession,
    payload: &[u8],
) -> TestResult {
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native")?;
    let definition = crate::durability::item_mint::TypedDefinitionRef {
        family: "Item".into(),
        production_key: "oteryn:item.tibia.i3081".into(),
        revision_ref: native
            .item_index()
            .and_then(|index| index.revision("oteryn:item.tibia.i3081"))
            .ok_or("revision")?
            .into(),
    };
    let (definition, target) = crate::gameplay_transport::timed_item::facts(native, &definition)
        .ok_or("timed definition")?;
    let request = TimedRequest {
        transaction_id: crate::gameplay_transport::npc_trade_command::derived(
            b"oteryn:timed-command:v1",
            admitted.game_session_id,
            9,
        ),
        event_id: crate::gameplay_transport::npc_trade_command::derived(
            b"oteryn:timed-event:v1",
            admitted.game_session_id,
            9,
        ),
        content_digest: native.source_digest(),
        binding: Sha256::digest(payload).into(),
        item: id(100),
        expected_revision: 4,
        definition,
        target,
        operation: TimedOperation::Use { elapsed_ms: 0 },
        occurred_at_unix_ms: 1,
    };
    // Model a commit whose acknowledgement was lost: the real dispatch above already
    // burned this item, while the owner's pending request still names its old custody.
    owner
        .states
        .timed_items
        .sessions
        .lock()
        .await
        .entry(admitted.game_session_id)
        .or_default()
        .items
        .insert(
            id(100),
            ItemClock {
                at_ms: 0,
                pending: Some((request, 1)), ..Default::default() },
        );
    let before: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_timed_state_writes")
        .fetch_one(&h.pool)
        .await?;
    owner.tick_timed_items().await;
    assert!(
        !owner
            .states
            .timed_items
            .sessions
            .lock()
            .await
            .get(&admitted.game_session_id)
            .ok_or("session clock")?
            .items
            .contains_key(&id(100)),
        "committed burn receipt retires its pending clock"
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_timed_state_writes")
            .fetch_one(&h.pool)
            .await?,
        before,
        "reconciliation never consumes twice"
    );
    Ok(())
}

pub(super) async fn exercise_refusal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: AdmittedSession,
    case: TimedRefusalCase,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("current actor")?;
    let item = id(90);
    use crate::durability::item_timed_state::TimedWriteError;

    let operation = match case {
        TimedRefusalCase::NoCharges => None,
        TimedRefusalCase::PendingReplay => Some(TimedOperation::Advance(1)),
        TimedRefusalCase::NestedUse => return Err("expected timed refusal fixture".into()),
    };

    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native content")?;
    let (definition, target) = crate::gameplay_transport::timed_item::facts(
        native,
        &crate::durability::item_mint::TypedDefinitionRef {
            family: "Item".into(),
            production_key: "oteryn:item.tibia.i6529".into(),
            revision_ref: "definition-r1".into(),
        },
    )
    .ok_or("timed boots")?;
    assert_eq!(definition.full.charges(), None);
    let full_ms = definition.full.remaining_ms().ok_or("boots time budget")?;
    let request = TimedRequest {
        transaction_id: id(79),
        event_id: id(89),
        content_digest: native.source_digest(),
        binding: [1; 32],
        item,
        expected_revision: 0,
        definition,
        target,
        operation: operation.unwrap_or(TimedOperation::Use { elapsed_ms: full_ms }),
        occurred_at_unix_ms: crate::gameplay_transport::npc_trade_command::unix_ms_now(),
    };
    let session = admitted.game_session_id;
    let fence = owner.current_quest_fence(session).await.map_err(|_| "current fence")?.ok_or("fence")?;
    let permit = owner.optional_spell_lane_permit().await.ok_or("clock lane")?;
    let result = owner.root.commit_timed_action(owner.character, owner.holder, fence, request.clone()).await;
    match case {
        TimedRefusalCase::NoCharges => {
            assert!(matches!(result, Err(TimedWriteError::NotAStoreableChange)), "{result:?}");
            assert!(owner.root.read_timed_row(owner.character, owner.holder, fence, item)
                .await.map_err(debug)?.is_none());
        }
        TimedRefusalCase::NestedUse => return Err("expected timed refusal fixture".into()),
        TimedRefusalCase::PendingReplay => {
            let result = result.map_err(debug)?;
            assert_eq!(result.disposition, TimedDisposition::Ok);
            assert_eq!(result.revision, 1);
            let mut conflicting = request;
            conflicting.binding = [2; 32];
            owner.states.timed_items.sessions.lock().await.entry(session).or_default().items.insert(
                item,
                ItemClock { at_ms: 0, pending: Some((conflicting, 1)), ..Default::default() },
            );
            drop(permit);
            assert!(owner.stop_timed_actor(actor, session).await);
            let clocks = owner.states.timed_items.sessions.lock().await;
            assert!(!clocks.get(&session).and_then(|clock| clock.items.get(&item))
                .is_some_and(|lane| lane.pending.is_some()));
        }
    }
    let expected_writes = i64::from(matches!(case, TimedRefusalCase::PendingReplay));
    assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_timed_state_writes")
        .fetch_one(&h.pool).await?, expected_writes);
    Ok(())
}
