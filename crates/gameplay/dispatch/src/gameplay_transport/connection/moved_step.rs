//! Frames published after a committed native movement step.
use super::*;
use crate::gameplay_transport::tcp_tls::queue_frame as write_frame;

/// The frames that follow one moved step of `actor`: with capability 6 the interest set's change
/// (VIS-3, a resync ends the connection), without it the v1 own-actor delta; the open corpse a
/// step out of reach or to another floor closes (ITEM-VIEW-1b §4.3); and the tiles the step
/// brought into, kept in or took out of view (MAP-WIRE-2). Open container trees are
/// reobserved at the committed position, closing external views that left reach. A client step sends them after its
/// result, a chase step (CHASE-1) on its own. `None` ends the connection.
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
) -> Option<()>
where
    S: AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    let deadline = super::super::operation_deadline(super::super::COMMAND_HOLDER_WINDOW);
    super::super::within_operation(
        deadline,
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
        ),
    )
    .await
    .ok()
    .flatten()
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
) -> Option<()>
where
    S: AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    let (frames_out, delta_sequence, new_revision) = if let Some(view) = visibility {
        let mut channel = match crate::gameplay_transport::entity_names::observe_result(
            authority,
            actor,
            admitted.continuity.selected_capabilities,
        )
        .await
        {
            Ok(channel) => channel,
            Err(AdmissionRefusal::Unavailable) => {
                // The naming read already used its bounded retry. The move's committed
                // position can still publish with the exact names previously observed.
                let without_names = admitted
                    .continuity
                    .selected_capabilities
                    .without_projection(
                        oteryn_protocol_oteryn::entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
                    );
                let mut channel = authority
                    .observe_projected_entities(actor, without_names)
                    .await
                    .ok()?;
                view.defer_unnamed_actors(&mut channel);
                channel
            }
            Err(_) => return None,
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
        let (next_sequence, next_revision) = appearances
            .refresh_result(
                stream,
                authority,
                actor,
                admitted,
                view,
                &channel,
                item_view.as_deref_mut(),
                (*sequence, *revision),
                (true, false),
            )
            .await
            .ok()?;
        (Vec::new(), next_sequence, next_revision)
    } else {
        let (Some(delta_sequence), Some(new_revision)) =
            (sequence.checked_add(1), revision.checked_add(1))
        else {
            return None;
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
        .ok()?;
        (vec![delta], delta_sequence, new_revision)
    };
    *sequence = delta_sequence;
    admitted.continuity.server_sequence = *sequence;
    for frame in &frames_out {
        write_frame(stream, frame).await.ok()?;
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
        if let Some(delta) = closed.ok()? {
            let (delta_sequence, frame) = item_view_delta(generation, *sequence, &delta)?;
            *sequence = delta_sequence;
            admitted.continuity.server_sequence = *sequence;
            write_frame(stream, &frame).await.ok()?;
        }
    }
    // Capability 14 views retain entry handles independently of the map view.
    // Revalidate after every committed move (client, chase or relocation), so
    // leaving Ground reach retires nested selections even while the root stays
    // in the wider map view. Carried views remain open. The view set is bounded
    // by MAX_CONTAINER_VIEWS; with no open views there are no owner reads.
    if let (Some(views), Some(view)) = (container_views, item_view.as_deref_mut()) {
        let refreshed = super::super::container_view::refresh::refresh(
            authority,
            actor,
            Some(*admitted),
            views,
            view,
        )
        .await;
        admitted.continuity.item_view = view.continuity();
        if let Some(delta) = refreshed.ok()? {
            let (delta_sequence, frame) = item_view_delta(generation, *sequence, &delta)?;
            *sequence = delta_sequence;
            admitted.continuity.server_sequence = *sequence;
            write_frame(stream, &frame).await.ok()?;
        }
    }
    if let (Some(view), Some(items)) = (world_map, item_view) {
        let update = world_map_frames(authority, actor, generation, *sequence, view, items).await;
        admitted.continuity.item_view = items.continuity();
        if let Some((next_sequence, frames)) = update? {
            *sequence = next_sequence;
            admitted.continuity.server_sequence = *sequence;
            admitted.continuity.world_map_revision = view.revision();
            for frame in frames {
                write_frame(stream, &frame).await.ok()?;
            }
        }
    }
    Some(())
}
