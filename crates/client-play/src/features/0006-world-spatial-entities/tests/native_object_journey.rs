//! Project the object enter/update/leave from the PG corpse capture through the live scene.
use crate::capture_test_support::{self as replay, Capture, Command, Epoch, Error};
use oteryn_client::play::{PlayView, Pushed};
use oteryn_protocol_oteryn::attack;
use oteryn_session::{EntityDetail, EntityKind, SessionEvent, VisibleAppearance};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, time::Duration};

#[test]
fn q04_native_object_pixels_follow_captured_corpse_lifecycle() -> Result<(), Error> {
    let Some(capture) = Capture::load("Q04_NATIVE_OBJECT_CAPTURE_PATH")? else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            oteryn_client_runtime::ClientRuntime::new()?.block_on(replay_corpse(&capture))
        })?
        .join()
        .map_err(|_| "Q04 native object replay panicked")???;
    eprintln!("Q04_NATIVE_OBJECT_REPLAY_COMPLETED");
    Ok(())
}

async fn replay_corpse(capture: &Capture) -> Result<(), Error> {
    let command = Command::read(&capture.value["command"])?;
    assert_eq!(command.kind, attack::COMMAND_TYPE_ATTACK_TARGET_INTENT);
    let target = attack::decode_attack_target_intent(&command.payload)
        .map_err(|error| format!("captured ATTACK: {error:?}"))?
        .ok_or("captured attack target")?;
    let expected = capture.value["appearances"]
        .as_array()
        .ok_or("actual corpse stages")?;
    assert!(expected.len() > 1);
    let Epoch {
        mut session,
        trigger,
        peer,
    } = replay::epoch(
        capture.value["admission"].clone(),
        capture.character,
        capture.frames("initial_frames")?,
        Some(command),
        capture.frames("pushed_frames")?,
    )
    .await?;
    let admitted = session
        .world_entities()
        .ok_or("native admission entities")?;
    assert_eq!(
        admitted.get(&target).ok_or("admitted attack target")?.kind,
        EntityKind::Creature
    );
    assert!(
        admitted
            .others()
            .all(|entity| entity.kind != EntityKind::Corpse)
    );

    let mut view = PlayView::from_join(session.join_snapshot())?;
    view.set_live_map(&session.world_map_snapshot().ok_or("real native map")?)?;
    let baseline = view.scene().sprites().instances().to_vec();
    let reply = session.attack_target(Some(&target)).await?;
    assert_eq!(reply.disposition, attack::AttackIntentDisposition::Ok);

    tokio::time::timeout(Duration::from_secs(10), async {
        let mut corpse = None;
        let mut previous = None;
        let mut observed = 0;
        let mut drawings = BTreeSet::new();
        loop {
            for event in session.wait_for_events(Duration::from_secs(5)).await? {
                let SessionEvent::WorldSpatialEntities(delta) = event else {
                    continue;
                };
                for entry in delta
                    .value
                    .enter
                    .iter()
                    .chain(&delta.value.update)
                    .filter(|entry| entry.kind == EntityKind::Corpse)
                {
                    assert_eq!(*corpse.get_or_insert(entry.entity), entry.entity);
                    let EntityDetail::ObjectWithAppearance {
                        appearance_id,
                        item_definition_ref,
                        item_handle: Some(_),
                        ..
                    } = entry.detail
                    else {
                        return Err("captured corpse omitted native appearance or handle".into());
                    };
                    assert_ne!(u32::from(appearance_id.get()), item_definition_ref);
                    if previous == Some(appearance_id) {
                        continue;
                    }
                    assert_eq!(
                        Some(u64::from(appearance_id.get())),
                        expected.get(observed).and_then(serde_json::Value::as_u64)
                    );
                    view.apply_pushed(&Pushed {
                        appearances: Some(vec![VisibleAppearance {
                            entity: *entry,
                            look: None,
                            light: None,
                            forge_stacks: None,
                        }]),
                        ..Pushed::default()
                    })?;
                    assert!(
                        view.scene().sprites().instances().len() > baseline.len(),
                        "native appearance {appearance_id} must add scene quads"
                    );
                    drawings.insert(Sha256::digest(view.scene().atlas().rgba()));
                    observed += 1;
                    previous = Some(appearance_id);
                }
                if corpse.is_some_and(|key| delta.value.leave.contains(&key)) {
                    assert_eq!(observed, expected.len());
                    assert!(
                        drawings.len() > 1,
                        "appearance changes must alter native texture pixels"
                    );
                    assert!(
                        session
                            .world_entities()
                            .ok_or("live native entities")?
                            .others()
                            .all(|entity| Some(entity.entity) != corpse)
                    );
                    view.apply_pushed(&Pushed {
                        appearances: Some(Vec::new()),
                        ..Pushed::default()
                    })?;
                    assert_eq!(view.scene().sprites().instances(), baseline);
                    return Ok::<(), Error>(());
                }
            }
        }
    })
    .await??;
    trigger.send(()).await?;
    peer.await??;
    Ok(())
}
