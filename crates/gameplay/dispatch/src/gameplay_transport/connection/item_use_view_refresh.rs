//! Send the inventory and open-container changes of one committed USE in the same turn.

use super::*;

pub(super) async fn refresh<S: AsyncWrite + Unpin, A: FreshAdmissionAuthority>(
    stream: &mut S,
    authority: &A,
    actor: ExactActorRef,
    admitted: &mut AdmittedSession,
    view: &mut SessionItemView,
    views: Option<&mut ContainerViewState>,
    sequence: &mut u64,
) -> Option<()> {
    view.inventory_refresh_pending = true;
    let Some(inventory) =
        item_move::observe_inventory(authority, actor, admitted.game_session_id, view).await
    else {
        // The source already committed. Retain handles/revisions and retry this display
        // read later; every subsequent item write still revalidates its own authority.
        return Some(());
    };
    let changed = view.inventory_committed(inventory);
    let inventory_delta = changed.ok()?;
    let mut deltas = Vec::new();
    if view.corpse_refresh_pending {
        deltas.extend(item_move::refresh_corpse_projection(authority, actor, view).await);
    }
    admitted.continuity.item_view = view.continuity();
    deltas.extend(inventory_delta);
    view.inventory_refresh_pending = false;
    if let Some(views) = views {
        let refreshed = super::super::container_view::refresh::refresh(
            authority,
            actor,
            admitted.item_fence,
            views,
            view,
        )
        .await;
        admitted.continuity.item_view = view.continuity();
        deltas.extend(refreshed.ok()?);
    }
    for delta in deltas {
        let (delta_sequence, frame) =
            item_view_delta(admitted.continuity.connection_generation, *sequence, &delta)?;
        *sequence = delta_sequence;
        admitted.continuity.server_sequence = *sequence;
        write_frame(stream, &frame).await.ok()?;
    }
    Some(())
}

/// Publish a committed background inventory change, including a Newhaven kit or combat expiry.
/// A failed read retains the existing pending-refresh retry; no lane/Runtime lock is held.
pub(in crate::gameplay_transport) async fn refresh_newhaven_inventory<
    S: AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
>(
    stream: &mut S,
    authority: &A,
    actor: ExactActorRef,
    admitted: &mut AdmittedSession,
    view: Option<&mut SessionItemView>,
    views: Option<&mut ContainerViewState>,
    sequence: &mut u64,
) -> Option<()> {
    if authority.take_newhaven_inventory_changed(admitted.game_session_id)
        && let Some(view) = view
    {
        refresh(stream, authority, actor, admitted, view, views, sequence).await?;
    }
    Some(())
}
