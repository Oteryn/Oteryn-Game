//! Original dispatch envelopes from f_m11a_wire.rs. Only the bootstrap
//! acceptance is reconstructed from the captured admitted-session metadata.
use crate::play::capture_test_support::{self as replay, Command, Epoch, Error};
use crate::play::{BarAction, PlayView, play_channel, run_session};
use serde_json::Value;
use std::{num::NonZeroU32, time::Duration};

#[test]
fn f_m11a_native_bad_direction_keeps_position_and_shows_private_feedback() -> Result<(), Error> {
    run("sideways", false)
}

#[test]
fn f_m11a_native_success_applies_authoritative_floor_and_clears_prediction() -> Result<(), Error> {
    run("up", true)
}

fn run(direction: &'static str, moved: bool) -> Result<(), Error> {
    let directory = std::env::var_os("OTERYN_M11A_CAPTURE_DIR")
        .ok_or("set OTERYN_M11A_CAPTURE_DIR to the dispatch PostgreSQL captures")?;
    let capture = std::fs::read_to_string(
        std::path::Path::new(&directory).join(format!("m11a-{direction}.json")),
    )?;
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    tokio::time::timeout(Duration::from_secs(10), async {
                        let capture: Value = serde_json::from_str(&capture)?;
                        let character = replay::hex(&capture["character_id"])?
                            .try_into()
                            .map_err(|_| "invalid captured character")?;
                        let epoch = replay::epoch(
                            capture["metadata"].clone(),
                            character,
                            replay::frames(&capture["initial"])?,
                            Some(Command::read(&capture["command"])?),
                            replay::frames(&capture["frames"])?,
                        )
                        .await?;
                        let mut view = PlayView::from_join(epoch.session.join_snapshot())?;
                        let before = epoch
                            .session
                            .actor_vitals()
                            .copied()
                            .ok_or("initial vitals")?;
                        let origin = view.own();
                        let floor = view.floor;
                        if moved {
                            let predicted = oteryn_renderer::TileCoord::new(origin.x + 1, origin.y);
                            view.place(oteryn_session::ActorPosition {
                                x: predicted.x,
                                y: predicted.y,
                                floor,
                            });
                            view.prewalk = Some((
                                oteryn_session::ActorPosition {
                                    x: origin.x,
                                    y: origin.y,
                                    floor,
                                },
                                predicted,
                            ));
                            view.walk = oteryn_client_simulation::walk::Glide::new(
                                origin,
                                predicted,
                                Duration::from_secs(1),
                            )
                            .map(|glide| (glide, std::time::Instant::now()));
                            assert!(view.walk.is_some());
                        }
                        let (link, commands, outbox) = play_channel();
                        let Epoch {
                            session,
                            trigger,
                            peer,
                        } = epoch;
                        let runner = tokio::spawn(run_session(session, commands, outbox));
                        while !link
                            .spell_catalog_panel()
                            .catalog
                            .entries()
                            .iter()
                            .any(|spell| spell.name == "Levitate")
                        {
                            tokio::task::yield_now().await;
                        }
                        assert!(link.assign_bar_action(
                            0,
                            BarAction::Text {
                                text: format!("exani hur \"{direction}\""),
                                send_automatically: true
                            },
                        ));
                        link.cast_spell_slot(NonZeroU32::MIN);
                        loop {
                            view.tick(&link)
                                .map_err(|error| format!("native render: {error:?}"))?;
                            if moved {
                                if view.floor != floor
                                    && link
                                        .actor_vitals()
                                        .is_some_and(|value| value.mana == before.mana - 50)
                                {
                                    assert_eq!(view.floor, floor - 1);
                                    assert_eq!(
                                        view.own(),
                                        oteryn_renderer::TileCoord::new(origin.x, origin.y - 1)
                                    );
                                    assert!(link.spell_parameter_feedback().is_none());
                                    break;
                                }
                            } else if let Some(feedback) = link.spell_parameter_feedback() {
                                assert_eq!(feedback, "Sorry, not possible.");
                                assert_eq!((view.own(), view.floor), (origin, floor));
                                assert_eq!(link.actor_vitals(), Some(before));
                                break;
                            }
                            tokio::task::yield_now().await;
                        }
                        assert!(view.prewalk.is_none());
                        assert!(view.walk.is_none());
                        assert!(!view.in_flight);
                        assert!(view.inputs.is_empty());
                        drop(link);
                        runner.await?;
                        trigger.send(()).await?;
                        peer.await??;
                        Ok::<(), Error>(())
                    })
                    .await?
                })
        })?
        .join()
        .map_err(|_| "M11a native replay thread panicked")?
}
