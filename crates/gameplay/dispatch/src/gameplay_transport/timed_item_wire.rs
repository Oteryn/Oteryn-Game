//! Timed results and the item-view deltas of a known committed command.
use super::connection::FreshAdmissionAuthority;
use super::item_view::{ItemViewDelta, SessionItemView};
use crate::foundation::{ExactActorRef, GameSessionId};
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::timed_item::{
    TimedDisposition, TimedItemResult, decode_timed_item_result,
    decode_timed_item_result_with_refusal_revision, encode_timed_item_result,
};

// Keep negotiation scoped to this dispatch across the shared authority interface.
tokio::task_local! {
    static ALLOW_REFUSAL_REVISION: bool;
}

pub(super) fn refusal_revision_selected() -> bool {
    ALLOW_REFUSAL_REVISION.try_get().unwrap_or_default()
}

pub(super) fn reply(
    payload: Vec<u8>,
    allow_refusal_revision: bool,
) -> Option<(CommandStatus, Vec<u8>)> {
    let Ok(result) = decode_timed_item_result_with_refusal_revision(&payload) else {
        return Some((CommandStatus::Rejected, payload));
    };
    if result.disposition == TimedDisposition::Ok {
        return Some((CommandStatus::Accepted, payload));
    }
    // Durable results retain the authoritative revision, including on replay.
    // Project the refusal to the capability-39 layout for this connection only.
    let payload = if !allow_refusal_revision && result.revision != 0 {
        encode_timed_item_result(TimedItemResult::refused(result.disposition)).ok()?
    } else {
        payload
    };
    Some((CommandStatus::Rejected, payload))
}

fn accepted(payload: &[u8]) -> bool {
    decode_timed_item_result(payload).is_ok_and(|result| result.disposition == TimedDisposition::Ok)
}

pub(super) async fn refresh<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    session: GameSessionId,
    payload: &[u8],
    view: Option<&mut SessionItemView>,
) -> Option<Vec<ItemViewDelta>> {
    let mut deltas = Vec::new();
    if accepted(payload)
        && let Some(view) = view
    {
        // The timed result is already durable.  A presentation read cannot turn that
        // result into an ambiguous command or tear down its connection; the regular
        // inventory cadence will retry the observation.
        if let Some(inventory) =
            super::item_move::observe_inventory(authority, actor, session, view).await
        {
            deltas.extend(view.inventory_committed(inventory).ok()?);
        } else {
            view.inventory_refresh_pending = true;
        }
    }
    Some(deltas)
}

/// The bounded command boundary, kept outside the shared connection loop.
pub(super) async fn dispatch<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    command: super::connection::UseCommand,
    payload: &[u8],
    view: Option<&mut SessionItemView>,
    allow_refusal_revision: bool,
) -> Option<(Vec<u8>, Vec<ItemViewDelta>)> {
    let target = oteryn_protocol_oteryn::timed_item::decode_timed_item_intent(payload)
        .ok()
        .and_then(|intent| view.as_ref().and_then(|view| view.resolve(intent.target)));
    let payload = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        ALLOW_REFUSAL_REVISION.scope(
            allow_refusal_revision,
            authority.timed_item(actor, command, payload, target),
        ),
    )
    .await
    .ok()??;
    let deltas = refresh(authority, actor, command.game_session_id, &payload, view).await?;
    Some((payload, deltas))
}
