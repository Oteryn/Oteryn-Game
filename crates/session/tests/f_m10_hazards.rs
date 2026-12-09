//! Replay the M10 presentation sequence over the real session transport.
#[path = "f_m10_hazards/f_m10_frames.rs"]
mod f_m10_frames;

use f_m10_frames::{Frames, TestResult, admit, frames, send_snapshot};
use oteryn_protocol_oteryn::actor_spell as vitals;
use oteryn_session::{SessionError, SessionEvent, write_frame};
use std::time::Duration;

#[test]
fn session_restores_dry_outfit_and_applies_hazard_updates_once() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?
                .block_on(replay())
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "M10 client replay thread panicked")??;
    Ok(())
}

async fn replay() -> TestResult {
    let Frames {
        snapshot,
        updates,
        initial,
        player,
        trap,
        dry,
        wet,
    } = frames()?;
    let (client, mut server) = tokio::io::duplex(64 * 1024);
    let send = tokio::spawn(async move {
        send_snapshot(&mut server, &snapshot).await?;
        for frame in &updates {
            write_frame(&mut server, frame).await?;
        }
        Ok::<(), SessionError>(())
    });
    let receive = async {
        let mut session = admit(client).await?;
        assert_eq!(session.actor_vitals(), Some(&initial));
        assert_eq!(
            session
                .visible_appearances()
                .iter()
                .find(|row| row.entity == player)
                .and_then(|row| row.look.as_ref()),
            Some(&dry)
        );

        let duplicate = session.service_liveness(Duration::from_secs(2)).await;
        assert!(
            matches!(
                duplicate,
                Err(SessionError::ServerSequenceMismatch {
                    expected: 46,
                    actual: 44
                })
            ),
            "replayed drowning frame: {duplicate:?}"
        );
        assert_eq!(session.last_server_sequence(), 45);
        let events = session.take_events();
        let [
            SessionEvent::Appearance(wet_event),
            SessionEvent::WorldSpatialEntities(transform),
            SessionEvent::ActorVitals(field),
            SessionEvent::ActorVitals(drown),
            SessionEvent::Appearance(dry_event),
        ] = events.as_slice()
        else {
            return Err(format!("unexpected M10 client events: {events:?}").into());
        };
        for (event, look) in [(wet_event, &wet), (dry_event, &dry)] {
            let oteryn_session::AppearanceUpdate::Mappings(mappings) = &event.value else {
                return Err("outfit update was not a mapping".into());
            };
            assert_eq!(
                mappings
                    .upserts
                    .as_slice()
                    .first()
                    .map(|binding| &binding.look),
                Some(look)
            );
        }
        assert_eq!(transform.value.update, [trap]);
        assert_eq!(
            session
                .world_entities()
                .and_then(|rows| rows.get(&trap.entity)),
            Some(&trap)
        );
        assert_eq!((field.value.health, drown.value.health), (130, 110));
        assert_eq!((field.new_revision, drown.new_revision), (2, 3));
        assert_eq!(
            session.actor_vitals(),
            Some(&vitals::ActorVitals {
                health: 110,
                ..initial
            })
        );
        assert_eq!(
            session
                .visible_appearances()
                .iter()
                .find(|row| row.entity == player)
                .and_then(|row| row.look.as_ref()),
            Some(&dry)
        );
        Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
    };
    let received = receive.await;
    send.await??;
    received
}
