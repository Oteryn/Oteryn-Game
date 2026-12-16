//! Original dispatch frames from f_m03_native_frames.rs, captured with OTERYN_M03_RECORD_FRAMES.
//! Client step and cast commands end with field 16, the GameSession id from ServerAccepted field 1.
use oteryn_client::combat_input::CombatCommand;
use oteryn_client::input::StepDir;
use oteryn_client::play::{PlayView, play_channel, run_session};
use oteryn_protocol_oteryn::actor_motion::ActorMotion;
use oteryn_session::{Admission, CharacterId, Session, read_frame, write_frame};
use std::num::NonZeroU32;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, DuplexStream};

type Error = Box<dyn std::error::Error + Send + Sync>;
type Position = (i32, i32, i16);

const DEADLINE: Duration = Duration::from_secs(5);

struct Tape {
    character: &'static str,
    startup: &'static [&'static str],
    step: &'static str,
    move_frames: &'static [&'static str],
    cast: &'static str,
    cast_frames: &'static [&'static str],
}

fn bytes(hex: &str) -> Result<Vec<u8>, Error> {
    hex.as_bytes()
        .chunks(2)
        .map(|pair| Ok(u8::from_str_radix(std::str::from_utf8(pair)?, 16)?))
        .collect()
}

async fn peer(mut server: DuplexStream, tape: &'static Tape) -> Result<(), Error> {
    read_frame(&mut server).await?;
    for frame in tape.startup {
        write_frame(&mut server, &bytes(frame)?).await?;
    }
    for (intent, frames) in [(tape.step, tape.move_frames), (tape.cast, tape.cast_frames)] {
        assert_eq!(read_frame(&mut server).await?, bytes(intent)?);
        for frame in frames {
            write_frame(&mut server, &bytes(frame)?).await?;
        }
    }
    let mut byte = [0];
    assert_eq!(server.read(&mut byte).await?, 0);
    Ok(())
}

fn replay(
    tape: &'static Tape,
    direction: StepDir,
    predicted: Position,
    landing: Position,
) -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let (client, server) = tokio::io::duplex(64 * 1024);
                    let peer = tokio::spawn(peer(server, tape));
                    let session = Session::admit(
                        client,
                        Admission {
                            appearance_items: None,
                            schema_revision: 1,
                            character_id: CharacterId::decode(&bytes(tape.character)?)?,
                            admission_material: b"m03-native-replay",
                            client_build_id: "m03-native-replay",
                            supported_capabilities: &[6],
                            deadline: DEADLINE,
                        },
                    )
                    .await?;
                    let mut view = PlayView::from_join(session.join_snapshot())?;
                    let own_identity = *session
                        .world_entities()
                        .ok_or("entity snapshot")?
                        .own_identity();
                    view.set_own_identity(own_identity);
                    // The capture uses capability 6. Seed a prewalk forecast in the view to
                    // exercise reconciliation of an in-flight prediction against the recorded reply.
                    let mut appearances = session.visible_appearances();
                    let own = appearances
                        .iter_mut()
                        .find(|entry| entry.entity.entity.identity == own_identity)
                        .ok_or("own entity in the recorded snapshot")?;
                    own.entity.motion = Some(ActorMotion {
                        prewalk_ms: [550; 8],
                        ..ActorMotion::default()
                    });
                    view.set_presentations(appearances)?;

                    let (link, commands, outbox) = play_channel();
                    view.arrow(direction);
                    view.tick(&link).map_err(|end| format!("{end:?}"))?;
                    assert_eq!(
                        view.map_center(),
                        predicted,
                        "adjacent tile predicted before reply"
                    );
                    assert!(view.camera_offset(Instant::now()).is_some());

                    let task = tokio::spawn(run_session(session, commands, outbox));
                    let projected = tokio::time::timeout(DEADLINE, async {
                        while view.map_center() != landing {
                            view.tick(&link).map_err(|end| format!("{end:?}"))?;
                            tokio::task::yield_now().await;
                        }
                        Ok::<(), Error>(())
                    })
                    .await;
                    assert_eq!(
                        view.map_center(),
                        landing,
                        "recorded displacement owns the camera"
                    );
                    projected??;
                    assert!(
                        view.camera_offset(Instant::now()).is_none(),
                        "landing cleared the prewalk glide"
                    );

                    link.request_combat(CombatCommand::Cast(NonZeroU32::MIN));
                    tokio::time::timeout(DEADLINE, async {
                        while !view.combat_status().contains("Spell is cooling down") {
                            view.tick(&link).map_err(|end| format!("{end:?}"))?;
                            tokio::task::yield_now().await;
                        }
                        Ok::<(), Error>(())
                    })
                    .await??;
                    assert_eq!(view.map_center(), landing);

                    drop(link);
                    tokio::time::timeout(DEADLINE, task).await??;
                    tokio::time::timeout(DEADLINE, peer).await???;
                    Ok(())
                })
        })?
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

#[test]
fn stair_wire_landing_resets_native_prediction_and_shows_cooldown() -> Result<(), Error> {
    replay(&STAIR, StepDir::East, (1, 0, 8), (2, 0, 7))
}

#[test]
fn teleport_wire_landing_resets_native_prediction_and_shows_cooldown() -> Result<(), Error> {
    replay(&TELEPORT, StepDir::South, (0, 1, 8), (5, 1, 8))
}
const STAIR: Tape = Tape {
    cast: "08071001221d080210032204080110018201103202030405067008800a0b0c0d0e0f32",
    cast_frames: &["0808100118032208080210012a020802"],
    character: "2902030405067008800a0b0c0d0e0f29",
    move_frames: &[
        "0808100118012208080110012a020801",
        "080910011802225408011001180220022a4a0a205122ebb79f7445cdfcf0abc3d43aa29bef08fbc00b4546916bd3a3938dcf32bf12040804180e222008011210343ade02835b9c631d3fffc2f3e125d6180122040804180e28023864",
    ],
    startup: &[
        "080222420a103202030405067008800a0b0c0d0e0f3212102a02030405067008800a0b0c0d0e0f2a1a102b02030405067008800a0b0c0d0e0f2b200130013801400148015006",
        "080b1001220708011001188001",
        "080c100122850108011a80010a6008011001180222580a205122ebb79f7445cdfcf0abc3d43aa29bef08fbc00b4546916bd3a3938dcf32bf120218101a10343ade02835b9c631d3fffc2f3e125d6221e08011210343ade02835b9c631d3fffc2f3e125d6180122021810280338640a060802180122000a14080310011801220c08b90110b901185a205a2864",
        "080d100122020801",
    ],
    step: "08071001221b08011001220208028201103202030405067008800a0b0c0d0e0f32",
};

const TELEPORT: Tape = Tape {
    cast: "08071001221d080210032204080110018201103202030405067008800a0b0c0d0e0f32",
    cast_frames: &["0808100118032208080210012a020802"],
    character: "2902030405067008800a0b0c0d0e0f29",
    move_frames: &[
        "0808100118012208080110012a020801",
        "080910011802225808011001180220022a4e0a205122ebb79f7445cdfcf0abc3d43aa29bef08fbc00b4546916bd3a3938dcf32bf1206080a10021810222208011210343ade02835b9c631d3fffc2f3e125d618012206080a1002181028033864",
    ],
    startup: &[
        "080222420a103202030405067008800a0b0c0d0e0f3212102a02030405067008800a0b0c0d0e0f2a1a102b02030405067008800a0b0c0d0e0f2b200130013801400148015006",
        "080b1001220708011001188001",
        "080c100122850108011a80010a6008011001180222580a205122ebb79f7445cdfcf0abc3d43aa29bef08fbc00b4546916bd3a3938dcf32bf120218101a10343ade02835b9c631d3fffc2f3e125d6221e08011210343ade02835b9c631d3fffc2f3e125d6180122021810280338640a060802180122000a14080310011801220c08b90110b901185a205a2864",
        "080d100122020801",
    ],
    step: "08071001221b08011001220208038201103202030405067008800a0b0c0d0e0f32",
};
