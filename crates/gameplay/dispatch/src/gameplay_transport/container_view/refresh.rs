//! The shared post-commit refresh of this connection's open container views.

use super::super::connection::FreshAdmissionAuthority;
use super::super::item_view::{ItemViewDelta, ItemViewError, SessionItemView};
use super::super::{connection::AdmittedSession, item_view::ItemKey};
use super::ContainerViewState;
use crate::foundation::ExactActorRef;
use std::collections::BTreeSet;

pub(in super::super) async fn refresh<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: Option<AdmittedSession>,
    views: &mut ContainerViewState,
    view: &mut SessionItemView,
) -> Result<Option<ItemViewDelta>, ItemViewError> {
    let mut observed = Vec::new();
    let mut seen = BTreeSet::new();
    let before = views.containers();
    let fence = admitted.and_then(|session| session.item_fence);
    for key in before.iter().copied() {
        // Several IDs may browse one tile at independent page indexes. Read it once so all
        // aliases receive one authoritative observation, without repeated durable reads.
        if !seen.insert(key) {
            continue;
        }
        let Some(observation) = authority
            .observe_container_with_house_capacity(actor, fence, key, views.house_capacity_v2())
            .await
        else {
            // A busy/yielded background read is not evidence that the container
            // is gone. Keep this projection intact and retry on the next tick.
            view.inventory_refresh_pending = true;
            return Ok(None);
        };
        observed.push((key, Some(observation)));
    }
    let delta = views.refresh(view, &observed)?;
    if delta.is_some()
        && let Some(session) = admitted
    {
        notify_removed_sources(authority, session, before, views).ok_or(ItemViewError::Encode)?;
    }
    Ok(delta)
}
pub(in super::super) fn notify_removed_sources<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: AdmittedSession,
    before: Vec<ItemKey>,
    views: &ContainerViewState,
) -> Option<()> {
    // A container moved to another view is still visible.
    let retained = views.containers();
    for source in before {
        if matches!(source, ItemKey::Instance(_)) && !retained.contains(&source) {
            authority.player_trade_source_closed(admitted, source)?;
        }
    }
    Some(())
}
