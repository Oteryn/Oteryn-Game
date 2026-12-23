//! Replays a captured session. What the real server chose (content generation, selected
//! capabilities, domain revisions) is read from the row's capture, never assumed; server
//! sequences are the replay connection's own, counted from its join snapshot.
use super::*;

/// The `server_sequence` of the replay's join snapshot.
pub(crate) const JOIN_SEQUENCE: u64 = 40;

/// The `relevant` capabilities that the captured session selected, from the
/// `capabilities=4,6,..` line of its `<row>-session.txt`.
pub(crate) fn captured_capabilities(
    path: &std::path::Path,
    relevant: &[u32],
) -> Result<Vec<u32>, BoxError> {
    let text = std::fs::read_to_string(path)?;
    let recorded = text
        .lines()
        .find_map(|line| line.strip_prefix("capabilities="))
        .ok_or("session capture lacks capabilities")?
        .split(',')
        .map(str::parse::<u32>)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(relevant
        .iter()
        .copied()
        .filter(|capability| recorded.contains(capability))
        .collect())
}

/// Admits a session that selected `selected`, joined with `spatial` at `spatial_revision` and
/// the other `domains`. The returned peer end writes from sequence `JOIN_SEQUENCE + 1`.
pub(crate) async fn join(
    selected: Vec<u32>,
    spatial: (u32, Vec<u8>),
    spatial_revision: u64,
    domains: Vec<(u32, u64, u32, Vec<u8>)>,
) -> Result<(Session<DuplexStream>, DuplexStream), BoxError> {
    let (client, mut server) = tokio::io::duplex(1024 * 1024);
    let peer = tokio::spawn(async move {
        join_peer_with_spatial_baseline(
            &mut server,
            CLIENT_SUPPORTED_CAPABILITIES,
            &selected,
            &[],
            spatial,
            &domains,
            (spatial_revision, JOIN_SEQUENCE),
        )
        .await?;
        Ok::<_, BoxError>(server)
    });
    match Session::admit(client, admission_with(CLIENT_SUPPORTED_CAPABILITIES)?).await {
        Ok(session) => Ok((session, peer.await??)),
        Err(error) => {
            peer.abort();
            let peer_error = peer.await.map(|server| server.map(drop));
            Err(format!("replay admission: {error:?}; peer={peer_error:?}").into())
        }
    }
}

/// A join snapshot of the own actor alone, in the captured content generation.
pub(crate) fn own_actor_snapshot(
    content_generation: [u8; 32],
    identity: [u8; 16],
    position: ActorPosition,
) -> Result<(u32, Vec<u8>), BoxError> {
    let payload = world_spatial_entities::encode_world_spatial_entities_snapshot_with_item_handles(
        &WorldSpatialEntitiesSnapshot {
            content_generation,
            actor_position: position,
            own_identity: identity,
            entities: vec![WorldSpatialEntity {
                motion: None,
                display_name: None,
                kind: EntityKind::Player,
                entity: EntityRef {
                    identity,
                    generation: 1,
                },
                position,
                detail: EntityDetail::Actor {
                    direction: StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
            }],
        },
    )
    .map_err(|error| format!("{error:?}"))?;
    Ok((SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2, payload))
}

/// Entity deltas the row saw between its entity snapshot and the asserted delta, oldest first,
/// as `(base_revision, new_revision, payload)`: `<row>-prior.txt` and `<row>-prior-<n>.bin`.
pub(crate) fn captured_priors(
    directory: &std::path::Path,
    row: &str,
) -> Result<Vec<(u64, u64, Vec<u8>)>, BoxError> {
    std::fs::read_to_string(directory.join(format!("{row}-prior.txt")))?
        .lines()
        .enumerate()
        .map(|(index, line)| {
            let (base, new) = line.split_once(' ').ok_or("prior line lacks revisions")?;
            Ok((
                base.parse()?,
                new.parse()?,
                std::fs::read(directory.join(format!("{row}-prior-{index}.bin")))?,
            ))
        })
        .collect()
}
