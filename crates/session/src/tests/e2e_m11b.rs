//! M11b replay owner: `Session::apply_state_delta` in `crates/session/src/domain_dispatch.rs`
//! applies `WORLD_SPATIAL` and `ACTOR_VITALS`; `Session::world_spatial` and
//! `Session::actor_vitals` in `crates/session/src/session_access.rs` expose the result.
use super::*;
use crate::tests::{admission_with, block_on, join_peer_with};
use oteryn_protocol_oteryn::{actor_spell, encode_state_delta, presentation, world_spatial};

#[test]
#[ignore = "requires the live M11b.client qualification capture"]
fn e2e_m11b_magic_rope_replay() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let path = std::env::var_os("E2E_ALL_CAPTURE_DIR")
        .ok_or("M11b replay requires a live capture directory")?;
    let path = std::path::Path::new(&path);
    let spatial_before = std::fs::read(path.join("m11b-spatial-before.bin"))?;
    let spatial_delta = std::fs::read(path.join("m11b-spatial-delta.bin"))?;
    let vitals_before = std::fs::read(path.join("m11b-vitals-before.bin"))?;
    let vitals_delta = std::fs::read(path.join("m11b-vitals-delta.bin"))?;
    let teleport_capture = std::fs::read(path.join("m11b-teleport.bin"))?;
    let teleport = presentation::decode_presentation_batch(&teleport_capture)
        .map_err(|error| format!("rope presentation codec: {error:?}"))?;
    assert!(
        matches!(
            teleport.as_slice(),
            [event] if matches!(
                event.kind,
                presentation::PresentationEventKind::MagicEffect {
                    position: world_spatial::ActorPosition { x: 32296, y: 32335, floor: 7 },
                    effect_id: 11,
                    source: presentation::PresentationSource::Own,
                }
            )
        ),
        "expected exactly one own teleport cue at the rope landing: {teleport:?}"
    );
    block_on(async {
        let (client, mut server) = tokio::io::duplex(64 * 1024);
        let peer = tokio::spawn(async move {
            join_peer_with(
                &mut server,
                &[],
                &[],
                &[],
                (
                    world_spatial::SNAPSHOT_TYPE_WORLD_SPATIAL_V1,
                    spatial_before,
                ),
                &[(
                    actor_spell::STATE_DOMAIN_ACTOR_VITALS,
                    3,
                    actor_spell::SNAPSHOT_TYPE_ACTOR_VITALS_V1,
                    vitals_before,
                )],
            )
            .await
        });
        let mut session = Session::admit(client, admission_with(&[])?).await?;
        peer.await??;
        let initial_vitals = *session.actor_vitals().ok_or("missing initial vitals")?;
        let spatial_wire = encode_state_delta(
            1,
            41,
            world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
            5,
            6,
            world_spatial::DELTA_TYPE_WORLD_SPATIAL_V1,
            &spatial_delta,
        )?;
        let vitals_wire = encode_state_delta(
            1,
            42,
            actor_spell::STATE_DOMAIN_ACTOR_VITALS,
            3,
            4,
            actor_spell::DELTA_TYPE_ACTOR_VITALS_V1,
            &vitals_delta,
        )?;
        session.apply_state_delta(41, decode_wire_envelope(&spatial_wire)?.payload())?;
        session.apply_state_delta(42, decode_wire_envelope(&vitals_wire)?.payload())?;
        let position = session.world_spatial().actor_position;
        let vitals = session.actor_vitals().ok_or("missing replayed vitals")?;
        assert_eq!((position.x, position.y, position.floor), (32296, 32335, 7));
        let mut expected_vitals = initial_vitals;
        expected_vitals.mana = initial_vitals
            .mana
            .checked_sub(20)
            .ok_or("insufficient mana")?;
        assert_eq!(*vitals, expected_vitals);

        let before = (*session.world_spatial(), session.actor_vitals().cloned());
        let invalid = encode_state_delta(
            1,
            43,
            actor_spell::STATE_DOMAIN_ACTOR_VITALS,
            4,
            5,
            actor_spell::DELTA_TYPE_ACTOR_VITALS_V1,
            &[0xff],
        )?;
        assert!(
            session
                .apply_state_delta(43, decode_wire_envelope(&invalid)?.payload())
                .is_err()
        );
        assert_eq!(
            (*session.world_spatial(), session.actor_vitals().cloned()),
            before
        );
        Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
    })??;
    Ok(())
}
