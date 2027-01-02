//! Replay native observer snapshots before, during and after real staff invisibility.
use crate::capture_test_support::{self as replay, Capture, Epoch, Error};
use oteryn_client::play::{PlayView, Pushed};
use oteryn_session::{EntityKind, Look};

#[test]
fn q04_empty_outfit_suppresses_and_restores_captured_actor_pixels() -> Result<(), Error> {
    let Some(capture) = Capture::load("Q04_EMPTY_OUTFIT_CAPTURE_PATH")? else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            oteryn_client_runtime::ClientRuntime::new()?.block_on(replay_outfits(&capture))
        })?
        .join()
        .map_err(|_| "Q04 empty outfit replay panicked")???;
    eprintln!("Q04_EMPTY_OUTFIT_REPLAY_COMPLETED");
    Ok(())
}

async fn replay_outfits(capture: &Capture) -> Result<(), Error> {
    let identity = replay::hex(&capture.value["subject"])?;
    let stages = capture.value["stages"]
        .as_array()
        .ok_or("actual appearance stages")?;
    assert_eq!(stages.len(), 3);
    let mut before = None;
    for (stage, hidden) in stages.iter().zip([false, true, false]) {
        let Epoch {
            session,
            trigger,
            peer,
        } = replay::epoch(
            stage["admission"].clone(),
            capture.character,
            replay::frames(&stage["frames"])?,
            None,
            Vec::new(),
        )
        .await?;
        let subject = session
            .visible_appearances()
            .into_iter()
            .find(|look| look.entity.entity.identity.as_slice() == identity)
            .ok_or("actual observer sees the staff actor")?;
        assert_eq!(subject.entity.kind, EntityKind::Player);
        if let Some((reference, look)) = &before {
            assert_eq!(&subject.entity.entity, reference);
            if hidden {
                assert_eq!(subject.look, Some(Look::EmptyOutfit));
            } else {
                assert_eq!(&subject.look, look);
            }
        } else {
            assert!(matches!(subject.look, Some(Look::Outfit { .. })));
            before = Some((subject.entity.entity, subject.look.clone()));
        }

        let mut view = PlayView::from_join(session.join_snapshot())?;
        view.set_live_map(&session.world_map_snapshot().ok_or("native observer map")?)?;
        let baseline = view.scene().sprites().instances().to_vec();
        view.apply_pushed(&Pushed {
            appearances: Some(vec![subject]),
            ..Pushed::default()
        })?;
        if hidden {
            // The artwork shows an invisible actor as the poof effect; without it, as nothing.
            assert_eq!(
                view.scene().sprites().instances() != baseline,
                std::env::var_os(oteryn_client::map::ASSET_DIR_ENV).is_some()
            );
        } else {
            assert!(view.scene().sprites().instances().len() > baseline.len());
        }
        trigger.send(()).await?;
        trigger.send(()).await?;
        peer.await??;
    }
    Ok(())
}
