//! P22d: domain 98 pushes a tracker after a settled kill of a creature on it, on the
//! visibility cadence (Crystal iobestiary.cpp:504-507, io_bosstiary.cpp:194).
use super::*;
use oteryn_protocol_oteryn::cyclopedia_tracker as wire;

pub(super) async fn snapshot<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: AdmittedSession,
    domains: &mut Vec<crate::gameplay_transport::item_view::ItemViewSnapshotDomain>,
) -> Result<u64, ServeEnd> {
    if !admitted
        .continuity
        .selected_capabilities
        .domain_selected(wire::STATE_DOMAIN_CYCLOPEDIA_TRACKER)
    {
        return Ok(0);
    }
    let payload = authority
        .cyclopedia_tracker_join(admitted)
        .await
        .map_err(|()| ServeEnd::Disconnected)?
        .ok_or(ServeEnd::Disconnected)?;
    domains.push(
        crate::gameplay_transport::item_view::ItemViewSnapshotDomain {
            domain_id: wire::STATE_DOMAIN_CYCLOPEDIA_TRACKER,
            revision: 1,
            snapshot_type: wire::SNAPSHOT_TYPE_CYCLOPEDIA_TRACKER_V1,
            payload,
        },
    );
    Ok(1)
}

pub(super) async fn collect<A: FreshAdmissionAuthority>(authority: &A, session: &mut ServeState) {
    let selected = session
        .selected_capabilities
        .domain_selected(wire::STATE_DOMAIN_CYCLOPEDIA_TRACKER);
    for tracker in authority
        .cyclopedia_tracker_refresh(session.admitted, selected)
        .await
    {
        let kind = usize::from(tracker.boss);
        session.pending_cyclopedia_trackers[kind] = Some(tracker);
    }
}

pub(super) async fn emit<S: AsyncWrite + Unpin>(
    stream: &mut S,
    session: &mut ServeState,
) -> Result<(), ServeEnd> {
    for tracker in std::mem::take(&mut session.pending_cyclopedia_trackers)
        .into_iter()
        .flatten()
    {
        let payload = wire::encode_snapshot(&tracker).ok_or_else(|| {
            command::disconnected("cyclopedia_tracker.refresh.encode_snapshot", "none")
        })?;
        let sequence = session
            .sequence
            .checked_add(1)
            .ok_or_else(|| command::disconnected("cyclopedia_tracker.refresh.sequence", "none"))?;
        let base = session.cyclopedia_tracker_revision;
        let revision = base
            .checked_add(1)
            .ok_or_else(|| command::disconnected("cyclopedia_tracker.refresh.revision", "none"))?;
        let frame = oteryn_protocol_oteryn::encode_state_delta(
            session.generation,
            sequence,
            wire::STATE_DOMAIN_CYCLOPEDIA_TRACKER,
            base,
            revision,
            wire::DELTA_TYPE_CYCLOPEDIA_TRACKER_V1,
            &payload,
        )
        .map_err(|error| {
            command::disconnected(
                "cyclopedia_tracker.refresh.encode_delta",
                format_args!("{error:?}"),
            )
        })?;
        write_frame(stream, &frame).await.map_err(|error| {
            command::disconnected(
                "cyclopedia_tracker.refresh.write_delta",
                format_args!("{:?}", error.kind()),
            )
        })?;
        session.sequence = sequence;
        session.admitted.continuity.server_sequence = sequence;
        session.cyclopedia_tracker_revision = revision;
    }
    Ok(())
}
