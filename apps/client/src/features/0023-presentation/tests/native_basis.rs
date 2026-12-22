//! Capability 385: the native coordinate basis from the join snapshot to the drawn cue.
use crate::play::tests::tests_audit::wire_admission;
use crate::play::{PlayView, play_channel, run_session};
use oteryn_session::test_support::wire::{self, native_map_cues, presentation};
use oteryn_session::{ActorPosition, PresentationEvent, PresentationEventKind};
use std::time::Duration;

type Error = Box<dyn std::error::Error + Send + Sync>;

#[test]
fn a_native_map_cue_is_drawn_on_the_session_basis_it_was_joined_with() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Error> { oteryn_client_runtime::ClientRuntime::new()?.block_on(native_cue())? })?
        .join()
        .map_err(|_| "native cue test thread panicked")?
}

async fn native_cue() -> Result<(), Error> {
    let native = native_map_cues::CAPABILITY_NATIVE_MAP_CUES_V1;
    let (session, mut peer) = wire_admission(1, &[6, 23, 30, native], None).await?;
    let session = session?;
    let mut view = PlayView::from_join(session.join_snapshot())?;
    let (own, floor) = (view.own(), view.floor());
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session, commands, outbox));

    // The ground floor is 7 in the native Global z and 0 in a floor count from the ground.
    assert_eq!(floor, 7);
    let position = ActorPosition { x: own.x + 1, y: own.y, floor };
    let payload = native_map_cues::encode_native_map_presentation_batch(&[PresentationEvent {
        decision_ordinal: 1,
        emission_ordinal: 1,
        kind: PresentationEventKind::MagicEffect {
            position,
            effect_id: 13,
            source: oteryn_session::PresentationSource::Creatures,
        },
    }])
    .map_err(|error| format!("{error:?}"))?;
    let quiet = view.scene().sprites().instances().to_vec();
    let delta = wire::encode_state_delta(
        1,
        41,
        presentation::STATE_DOMAIN_WORLD_PRESENTATION,
        1,
        2,
        native_map_cues::DELTA_TYPE_NATIVE_MAP_PRESENTATION_V1,
        &payload,
    )?;
    oteryn_session::write_frame(&mut peer, &delta).await?;
    tokio::time::timeout(Duration::from_secs(5), async {
        while view.scene().sprites().len() == quiet.len() {
            view.tick(&link).map_err(|error| format!("{error:?}"))?;
            tokio::task::yield_now().await;
        }
        Ok::<(), Error>(())
    })
    .await
    .map_err(|_| "the native cue was never drawn")??;
    assert!(matches!(
        view.visuals.as_slice(),
        [cue] if matches!(cue.kind, PresentationEventKind::MagicEffect { position: at, effect_id: 13, .. } if at == position)
    ));
    // The cue is a ring around the middle of its own tile.
    let [x, y] = view
        .scene()
        .view()
        .tile_to_screen(oteryn_renderer::TileCoord::new(position.x, position.y));
    let side = view.scene().view().tile_px() as f32;
    let quads = view.scene().sprites().instances();
    let ring: Vec<_> = quads.iter().filter(|quad| !quiet.contains(*quad)).collect();
    assert_eq!(ring.len(), quads.len() - quiet.len());
    for quad in ring {
        let at = [quad.position[0] - x, quad.position[1] - y];
        assert!(at.iter().all(|at| (0.0..side).contains(at)), "drawn on another tile: {at:?}");
    }
    drop(link);
    tokio::time::timeout(Duration::from_secs(5), task).await??;
    Ok(())
}
