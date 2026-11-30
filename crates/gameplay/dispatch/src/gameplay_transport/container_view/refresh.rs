//! The shared post-commit refresh of this connection's open container views.

use super::super::COMMAND_HOLDER_WINDOW;
use super::super::connection::{AdmittedSession, FreshAdmissionAuthority};
use super::super::item_view::{ItemKey, ItemViewDelta, ItemViewError, SessionItemView};
use super::{ContainerObservation, ContainerViewState};
use crate::foundation::ExactActorRef;
use std::collections::BTreeSet;

pub(in super::super) async fn refresh<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: AdmittedSession,
    views: &mut ContainerViewState,
    view: &mut SessionItemView,
) -> Result<Option<ItemViewDelta>, ItemViewError> {
    let before = views.containers();
    let Some(observed) = observe(authority, actor, admitted, views, &before).await else {
        // A busy read does not prove that the container is gone.
        view.inventory_refresh_pending = true;
        return Ok(None);
    };
    let delta = views.refresh(view, &observed)?;
    if delta.is_some() {
        notify_removed_sources(authority, admitted, before, views).ok_or(ItemViewError::Encode)?;
    }
    Ok(delta)
}

pub(in super::super) async fn observe<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: AdmittedSession,
    views: &ContainerViewState,
    before: &[ItemKey],
) -> Option<Vec<(ItemKey, Option<ContainerObservation>)>> {
    // Foreground commands retry contention. A refresh has one budget for
    // the entire batch and defers on the first busy read.
    tokio::time::timeout(COMMAND_HOLDER_WINDOW, async {
        let mut observed = Vec::new();
        let mut seen = BTreeSet::new();
        for &key in before {
            // Several IDs may browse one tile at independent page indexes. Read it once so all
            // aliases receive one authoritative observation, without repeated durable reads.
            if !seen.insert(key) {
                continue;
            }
            let observation = authority
                .observe_container_with_house_capacity(
                    actor,
                    admitted.item_fence,
                    key,
                    views.house_capacity_v2(),
                )
                .await
                .filter(|read| !matches!(read, ContainerObservation::Retry))?;
            observed.push((key, Some(observation)));
        }
        Some(observed)
    })
    .await
    .ok()
    .flatten()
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
