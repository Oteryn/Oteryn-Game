//! Frames published after a committed native movement step.
use super::*;
use crate::gameplay_transport::tcp_tls::queue_frame as write_frame;

/// The frames that follow one moved step of `actor`: with capability 6 the interest set's change
/// (VIS-3, a resync ends the connection), without it the v1 own-actor delta; the open corpse a
/// step out of reach or to another floor closes (ITEM-VIEW-1b §4.3); and the tiles the step
/// brought into, kept in or took out of view (MAP-WIRE-2). Open container trees are
/// reobserved at the committed position, closing external views that left reach. A client step sends them after its
/// result, a chase step (CHASE-1) on its own.
///
/// The step is committed, so its position is published even when the reads around it are slow
/// or busy: names, appearances, open containers and the map share one command window, and what
/// did not answer keeps its last sent state until the next refresh. An error names the part
/// that could not be published and ends the connection.
#[allow(clippy::too_many_arguments)]
pub(super) async fn moved_step_frames<S, A>(
    stream: &mut S,
    authority: &A,
    actor: ExactActorRef,
    admitted: &mut AdmittedSession,
    visibility: Option<&mut SessionVisibility>,
    item_view: Option<&mut SessionItemView>,
    container_views: Option<&mut ContainerViewState>,
    world_map: Option<&mut SessionMapView>,
    generation: u64,
    sequence: &mut u64,
    revision: &mut u64,
    appearances: &mut SessionAppearance,
    observation: WorldSpatialObservation,
) -> Result<(), &'static str>
where
    S: AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    let reads = super::super::operation_deadline(super::super::COMMAND_HOLDER_WINDOW);
    // A command that used up its own window still publishes the step it committed.
    let publish = tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW;
    crate::durability::outside_holder_deadline(super::super::within_operation(
        publish,
        moved_step_frames_at(
            stream,
            authority,
            actor,
            admitted,
            visibility,
            item_view,
            container_views,
            world_map,
            generation,
            sequence,
            revision,
            appearances,
            observation,
            reads,
        ),
    ))
    .await
    .unwrap_or(Err("deadline"))
}

/// Half of what is left of `reads`: one slow read leaves time for the next.
fn share(reads: tokio::time::Instant) -> tokio::time::Instant {
    let now = tokio::time::Instant::now();
    now + reads.saturating_duration_since(now) / 2
}

#[allow(clippy::too_many_arguments)]
async fn moved_step_frames_at<S, A>(
    stream: &mut S,
    authority: &A,
    actor: ExactActorRef,
    admitted: &mut AdmittedSession,
    visibility: Option<&mut SessionVisibility>,
    mut item_view: Option<&mut SessionItemView>,
    container_views: Option<&mut ContainerViewState>,
    world_map: Option<&mut SessionMapView>,
    generation: u64,
    sequence: &mut u64,
    revision: &mut u64,
    appearances: &mut SessionAppearance,
    observation: WorldSpatialObservation,
    reads: tokio::time::Instant,
) -> Result<(), &'static str>
where
    S: AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    let (frames_out, delta_sequence, new_revision) = if let Some(view) = visibility {
        let named = super::super::within_operation(
            share(reads),
            crate::gameplay_transport::entity_names::observe_result(
                authority,
                actor,
                admitted.continuity.selected_capabilities,
            ),
        )
        .await;
        let mut channel = match named {
            Ok(Ok(channel)) => channel,
            // A busy or slow name read, or a peer that left while it was named. The move's
            // committed position still publishes with the names previously observed.
            Ok(Err(_)) | Err(_) => {
                let selected = admitted.continuity.selected_capabilities;
                let without_names = selected.without_projection(
                    oteryn_protocol_oteryn::entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
                );
                let mut channel = authority
                    .observe_projected_entities(actor, without_names)
                    .await
                    .map_err(|_| "entities")?;
                // A client without the names capability never sees names, its own included.
                if selected != without_names {
                    view.defer_unnamed_actors(&mut channel);
                }
                channel
            }
        };
        // The step's committed position is the observer's own.
        let observer = channel.observer;
        for own in channel
            .entities
            .iter_mut()
            .filter(|entity| entity.identity == observer)
        {
            own.position = observation.actor_position;
        }
        // Its frames are written here, so the window bounds its reads and cancels nothing.
        let (next_sequence, next_revision) = crate::durability::with_holder_deadline(
            reads,
            appearances.refresh_result(
                stream,
                authority,
                actor,
                admitted,
                view,
                &channel,
                item_view.as_deref_mut(),
                (*sequence, *revision),
                (true, false),
            ),
        )
        .await
        .map_err(|_| "appearances")?;
        (Vec::new(), next_sequence, next_revision)
    } else {
        let (Some(delta_sequence), Some(new_revision)) =
            (sequence.checked_add(1), revision.checked_add(1))
        else {
            return Err("sequence");
        };
        let delta = encode_state_delta(
            generation,
            delta_sequence,
            STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
            *revision,
            new_revision,
            DELTA_TYPE_WORLD_SPATIAL_V1,
            &encode_world_spatial(&observation),
        )
        .map_err(|_| "encode")?;
        (vec![delta], delta_sequence, new_revision)
    };
    *sequence = delta_sequence;
    admitted.continuity.server_sequence = *sequence;
    for frame in &frames_out {
        write_frame(stream, frame).await.map_err(|_| "write")?;
    }
    // r4122508665: only record the new spatial revision once the delta that carries it has
    // actually been transmitted.
    *revision = new_revision;
    admitted.continuity.spatial_revision = *revision;
    if let Some(view) = item_view.as_deref_mut() {
        let closed = view.close(&CloseTrigger::Moved {
            to: observation.actor_position,
        });
        admitted.continuity.item_view = view.continuity();
        if let Some(delta) = closed.map_err(|_| "item_view")? {
            let (delta_sequence, frame) =
                item_view_delta(generation, *sequence, &delta).ok_or("item_view")?;
            *sequence = delta_sequence;
            admitted.continuity.server_sequence = *sequence;
            write_frame(stream, &frame).await.map_err(|_| "write")?;
        }
    }
    // Capability 14 views retain entry handles independently of the map view.
    // Revalidate after every committed move (client, chase or relocation), so
    // leaving Ground reach retires nested selections even while the root stays
    // in the wider map view. Carried views remain open. The view set is bounded
    // by MAX_CONTAINER_VIEWS; with no open views there are no owner reads.
    if let (Some(views), Some(view)) = (container_views, item_view.as_deref_mut()) {
        let refreshed = reobserve_containers(authority, actor, admitted, views, view, reads).await;
        if let Some(delta) = refreshed.map_err(|_| "containers")? {
            let (delta_sequence, frame) =
                item_view_delta(generation, *sequence, &delta).ok_or("containers")?;
            *sequence = delta_sequence;
            admitted.continuity.server_sequence = *sequence;
            write_frame(stream, &frame).await.map_err(|_| "write")?;
        }
    }
    if let (Some(view), Some(items)) = (world_map, item_view) {
        let open = items.open_map_corpse();
        let update =
            super::super::within_operation(reads, authority.observe_world_map(actor, view, items))
                .await;
        // The view changes only with its answer: an unanswered map is read by the next poll.
        let update = update.ok().flatten().unwrap_or(Ok(None));
        let update = world_map_update_frames(update, open, generation, *sequence, items);
        admitted.continuity.item_view = items.continuity();
        if let Some((next_sequence, frames)) = update.ok_or("world_map")? {
            *sequence = next_sequence;
            admitted.continuity.server_sequence = *sequence;
            admitted.continuity.world_map_revision = view.revision();
            for frame in frames {
                write_frame(stream, &frame).await.map_err(|_| "write")?;
            }
        }
    }
    Ok(())
}

pub(super) async fn reobserve_containers<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &mut AdmittedSession,
    views: &mut ContainerViewState,
    view: &mut SessionItemView,
    reads: tokio::time::Instant,
) -> Result<Option<ItemViewDelta>, crate::gameplay_transport::item_view::ItemViewError> {
    let refreshed = super::super::within_operation(
        share(reads),
        super::super::container_view::refresh::refresh(
            authority,
            actor,
            Some(*admitted),
            views,
            view,
        ),
    )
    .await;
    let refreshed = refreshed.unwrap_or_else(|_| {
        view.inventory_refresh_pending = true;
        Ok(None)
    });
    admitted.continuity.item_view = view.continuity();
    refreshed
}
