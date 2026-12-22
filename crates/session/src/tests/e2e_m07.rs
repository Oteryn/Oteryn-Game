//! M07 client replay coverage.
//!
//! The production consumer is `Session::apply_state_delta` in
//! `crates/session/src/domain_dispatch.rs`; its capability-6 branch calls
//! `decode_world_spatial_entities_delta_with_icons`, updates
//! `Session::world_spatial.actor_position`, and exposes it through
//! `Session::world_spatial` in `crates/session/src/session_access.rs`.
use super::*;

#[test]
fn e2e_m07_rope_ascent_spatial_replay() -> Result<(), BoxError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(replay)?
        .join()
        .map_err(|_| "M07 replay thread panicked")?
}

fn replay() -> Result<(), BoxError> {
    block_on(async {
        use oteryn_protocol_oteryn::world_spatial_entities::*;
        let (payload, metadata, captured) =
            if let Some(path) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
                let path = std::path::Path::new(&path);
                (
                    std::fs::read(path.join("m07-spatial.bin"))?,
                    std::fs::read_to_string(path.join("m07-expected.txt"))?,
                    Some((
                        std::fs::read(path.join("m07-entities.bin"))?,
                        crate::tests::replay_session::captured_priors(path, "m07")?,
                    )),
                )
            } else {
                let after = ActorPosition {
                    x: 11,
                    y: 19,
                    floor: 7,
                };
                let delta = WorldSpatialEntitiesDelta {
                    content_generation: CONTENT_GENERATION,
                    actor_position: after,
                    enter: vec![],
                    update: vec![own(after)],
                    leave: vec![],
                };
                (
                    encode_world_spatial_entities_delta_with_item_handles(&delta)
                        .map_err(|error| format!("{error:?}"))?,
                    "11 19 8\n11 19 7\n42 5 6 41\n".into(),
                    None,
                )
            };
        let values = metadata
            .split_whitespace()
            .map(str::parse::<i64>)
            .collect::<Result<Vec<_>, _>>()?;
        let [
            before_x,
            before_y,
            before_floor,
            after_x,
            after_y,
            after_floor,
            sequence,
            base,
            new,
            _command_sequence,
        ] = values.as_slice()
        else {
            return Err("invalid M07 expected metadata".into());
        };
        let decoded = decode_world_spatial_entities_delta_with_item_handles(&payload)
            .map_err(|error| format!("{error:?}"))?;
        let before = ActorPosition {
            x: i32::try_from(*before_x)?,
            y: i32::try_from(*before_y)?,
            floor: i16::try_from(*before_floor)?,
        };
        // A capture brings the entities the real session held; the fixture holds the actor alone.
        let (snapshot, priors) = match captured {
            Some(captured) => captured,
            None => (
                encode_world_spatial_entities_snapshot_with_item_handles(
                    &WorldSpatialEntitiesSnapshot {
                        content_generation: decoded.content_generation,
                        actor_position: before,
                        own_identity: OWN,
                        entities: vec![own(before)],
                    },
                )
                .map_err(|error| format!("{error:?}"))?,
                Vec::new(),
            ),
        };
        let (mut session, _server) = crate::tests::replay_session::join(
            vec![4, 6],
            (SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2, snapshot),
            priors
                .first()
                .map_or(u64::try_from(*base)?, |prior| prior.0),
            Vec::new(),
        )
        .await?;
        for (prior_base, prior_new, prior) in &priors {
            let frame = encode_state_delta(
                1,
                41,
                STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                *prior_base,
                *prior_new,
                DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                prior,
            )?;
            session.apply_state_delta(41, decode_wire_envelope(&frame)?.payload())?;
        }
        assert_eq!(session.world_spatial().actor_position, before);
        let frame = encode_state_delta(
            1,
            u64::try_from(*sequence)?,
            STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
            u64::try_from(*base)?,
            u64::try_from(*new)?,
            DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
            &payload,
        )?;
        session.apply_state_delta(
            u64::try_from(*sequence)?,
            decode_wire_envelope(&frame)?.payload(),
        )?;
        assert_eq!(
            session.world_spatial().actor_position,
            ActorPosition {
                x: i32::try_from(*after_x)?,
                y: i32::try_from(*after_y)?,
                floor: i16::try_from(*after_floor)?
            }
        );
        let unchanged = session.world_spatial().actor_position;
        let malformed = encode_state_delta(
            1,
            u64::try_from(*sequence + 1)?,
            STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
            u64::try_from(*new)?,
            u64::try_from(*new + 1)?,
            DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
            &[0xff],
        )?;
        assert!(
            session
                .apply_state_delta(
                    u64::try_from(*sequence + 1)?,
                    decode_wire_envelope(&malformed)?.payload()
                )
                .is_err()
        );
        assert_eq!(session.world_spatial().actor_position, unchanged);
        Ok(())
    })?
}
