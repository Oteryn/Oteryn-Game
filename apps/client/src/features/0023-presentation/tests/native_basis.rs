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

    let payload = native_map_cues::encode_native_map_presentation_batch(&[PresentationEvent {
        decision_ordinal: 1,
        emission_ordinal: 1,
        kind: PresentationEventKind::MagicEffect {
            position: ActorPosition {
                x: own.x + 1,
                y: own.y,
                floor,
            },
            effect_id: 13,
            source: oteryn_session::PresentationSource::Creatures,
        },
    }])
    .map_err(|error| format!("{error:?}"))?;
    let quiet = view.scene().sprites().len();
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
        while view.scene().sprites().len() == quiet {
            view.tick(&link).map_err(|error| format!("{error:?}"))?;
            tokio::task::yield_now().await;
        }
        Ok::<(), Error>(())
    })
    .await
    .map_err(|_| "the native cue was never drawn")??;
    drop(link);
    task.await?;
    Ok(())
}
