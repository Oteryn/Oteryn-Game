//! C17b client replay.
//!
//! The owning client state is `Session::apply_state_delta` in
//! `crates/session/src/domain_dispatch.rs`; its visibility branch calls
//! `WorldEntities::after` in `crates/session/src/entities.rs` and publishes the result through
//! `Session::world_entities` in `crates/session/src/session_access.rs` (the state read by
//! `tools/dev-client/src/lib.rs::DevClientSession::world_entities`).
use super::*;
use oteryn_protocol_oteryn::world_spatial_entities::{
    EntityFields, EntityLights, WorldSpatialEntitiesDelta, WorldSpatialEntitiesSnapshot,
    encode_world_spatial_entities_delta_with_fields,
    encode_world_spatial_entities_snapshot_with_fields,
};

#[test]
fn duplicate_visibility_frame_fails_closed() -> Result<(), BoxError> {
    block_on(async {
        let target = actor(EntityKind::Player, 9, 3, at(1, 0));
        let snapshot = WorldSpatialEntitiesSnapshot {
            content_generation: CONTENT_GENERATION,
            actor_position: at(0, 0),
            own_identity: OWN,
            entities: vec![own(at(0, 0)), target],
        };
        let delta = WorldSpatialEntitiesDelta {
            content_generation: CONTENT_GENERATION,
            actor_position: at(0, 0),
            enter: vec![],
            update: vec![target],
            leave: vec![],
        };
        let fields = EntityFields::selected(&[6]);
        let snapshot = encode_world_spatial_entities_snapshot_with_fields(
            &snapshot,
            fields,
            &EntityLights::new(),
        )
        .map_err(|error| format!("{error:?}"))?;
        let payload =
            encode_world_spatial_entities_delta_with_fields(&delta, fields, &EntityLights::new())
                .map_err(|error| format!("{error:?}"))?;
        let frame = encode_state_delta(
            1,
            41,
            STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
            5,
            6,
            DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
            &payload,
        )?;
        let (client, peer) = entity_peer(
            (SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2, snapshot),
            &[6],
            vec![Step::SendTogether(vec![frame.clone(), frame])],
        );
        let mut session = Session::admit(client, entity_admission()?).await?;
        assert!(
            session
                .world_entities()
                .is_some_and(|view| view.get(&target.entity).is_some())
        );
        let result = session.service_liveness(Duration::from_secs(1)).await;
        assert!(matches!(
            result,
            Err(SessionError::ServerSequenceMismatch {
                expected: 42,
                actual: 41
            })
        ));
        assert_eq!(session.last_server_sequence(), 41);
        assert!(
            session
                .world_entities()
                .is_some_and(|view| view.get(&target.entity).is_some())
        );
        drop(session);
        peer.await??;
        Ok(())
    })?
}
