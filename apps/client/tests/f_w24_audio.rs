//! Replay private ambient frames through the session and the native playback adapter.
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use oteryn_client::play::{self, AudioSettings, PlayView, SoundCue, UiSound, play_channel};
use oteryn_protocol_oteryn::presentation::{
    CAPABILITY_AMBIENT_SOUND_V1, PresentationEvent, PresentationEventKind, PresentationSource,
    STATE_DOMAIN_AMBIENT_SOUND, encode_presentation_batch,
};
use oteryn_protocol_oteryn::world_object::encode_world_object_overlay_snapshot;
use oteryn_protocol_oteryn::world_spatial::{ActorPosition, StepDirection};
use oteryn_protocol_oteryn::world_spatial_entities::{
    EntityDetail, EntityKind, EntityRef, WorldSpatialEntitiesSnapshot, WorldSpatialEntity,
    encode_world_spatial_entities_snapshot,
};
use oteryn_protocol_oteryn::{
    ChannelId, CharacterId, DomainSnapshot, GameSessionId, ServerAcceptedValue,
    ServerResumeAcceptedValue, WorldId, decode_wire_envelope, encode_server_accepted,
    encode_server_resume_accepted, encode_single_chunk_snapshot, encode_state_delta,
};
use oteryn_renderer::TileCoord;
use oteryn_session::{Admission, Recovery, Session, SessionError, read_frame, write_frame};
use tokio::io::DuplexStream;

#[path = "../../../crates/client-kit/src/bevy_shell/audio/driver.rs"]
mod driver;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;
const CAPS: &[u32] = &[6, CAPABILITY_AMBIENT_SOUND_V1];
const DEADLINE: Duration = Duration::from_secs(2);

#[derive(Debug, PartialEq, Eq)]
enum Playback {
    Cue(SoundCue),
    Release,
}

// Record calls at the physical-output boundary, where the native driver delegates to Rodio.
struct Output(Rc<RefCell<Vec<Playback>>>);

impl driver::Output for Output {
    fn update(&mut self, _: AudioSettings, cues: Vec<SoundCue>, _: Vec<UiSound>) {
        self.0
            .borrow_mut()
            .extend(cues.into_iter().map(Playback::Cue));
    }
    fn stop(&mut self) {
        self.0.borrow_mut().push(Playback::Release);
    }
}

#[test]
fn f_w24_reconnect_releases_lost_loop_and_rejects_old_generation_ambient() -> TestResult {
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
        .map_err(|_| "W24 wire playback panicked")??;
    Ok(())
}

async fn replay() -> TestResult {
    let (old_cue, city, outside) = capture()?;
    let new_cue = if old_cue == 28 { 25 } else { 28 };
    let next_city = ambient_batch(new_cue)?;
    let session_id = GameSessionId::decode(&uuid(1))?;
    let (client, mut original) = tokio::io::duplex(4096);
    write_frame(
        &mut original,
        &encode_server_accepted(&ServerAcceptedValue {
            game_session_id: session_id,
            world_id: WorldId::decode(&uuid(2))?,
            channel_id: ChannelId::decode(&uuid(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: CAPS,
        })?,
    )
    .await?;
    snapshot(&mut original, 1, 40).await?;
    let mut session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: CharacterId::decode(&uuid(4))?,
            admission_material: b"fixture-grant",
            client_build_id: "w24-audio-replay",
            supported_capabilities: CAPS,
            deadline: DEADLINE,
        },
    )
    .await?;
    let bootstrap = read_frame(&mut original).await?;
    assert_eq!(
        decode_wire_envelope(&bootstrap)?
            .client_bootstrap()?
            .supported_capabilities,
        CAPS
    );

    let log = Rc::new(RefCell::new(Vec::new()));
    let mut player = driver::Player::default();
    let open = |_: &str| Ok(Output(Rc::clone(&log)));
    let (link, _commands, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(0, 0), 0, &[])?;
    ambient(&mut original, 1, 41, 0, &city).await?;
    outbox.push(session.wait_for_events(DEADLINE).await?);
    assert!(view.tick(&link).is_ok());
    player.poll(Some((1, &mut view)), true, open);
    player.poll(Some((1, &mut view)), true, open);
    assert_eq!(*log.borrow(), [cue(old_cue)]);

    ambient(&mut original, 1, 42, 1, &outside).await?;
    // Drop the transport before applying the clear queued on it.
    let retained = session.disconnect();
    drop(original);

    let (client, mut replacement) = tokio::io::duplex(4096);
    write_frame(
        &mut replacement,
        &encode_server_resume_accepted(&ServerResumeAcceptedValue {
            game_session_id: session_id,
            connection_generation: 2,
            current_server_sequence: 42,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: CAPS,
        })?,
    )
    .await?;
    snapshot(&mut replacement, 2, 42).await?;
    let mut resumed = Session::resume(
        client,
        retained,
        Recovery {
            reconnect_material: b"fixture-reconnect",
            schema_revision: 1,
            client_build_id: "w24-audio-replay",
            deadline: DEADLINE,
            appearance_items: None,
        },
    )
    .await?;
    let _resume_request = read_frame(&mut replacement).await?;

    let (link, _commands, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(0, 0), 0, &[])?;
    player.poll(Some((2, &mut view)), true, open);
    assert_eq!(*log.borrow(), [cue(old_cue), Playback::Release]);
    ambient(&mut replacement, 2, 43, 0, &next_city).await?;
    outbox.push(resumed.wait_for_events(DEADLINE).await?);
    assert!(view.tick(&link).is_ok());
    player.poll(Some((2, &mut view)), true, open);
    player.poll(Some((2, &mut view)), true, open);
    assert_eq!(
        *log.borrow(),
        [cue(old_cue), Playback::Release, cue(new_cue)]
    );

    ambient(&mut replacement, 2, 44, 1, &outside).await?;
    outbox.push(resumed.wait_for_events(DEADLINE).await?);
    assert!(view.tick(&link).is_ok());
    player.poll(Some((2, &mut view)), true, open);

    // A delayed old-city cue would otherwise have the next valid sequence and revision.
    ambient(&mut replacement, 1, 45, 2, &city).await?;
    assert!(matches!(
        resumed.wait_for_events(DEADLINE).await,
        Err(SessionError::ConnectionGenerationMismatch {
            expected: 2,
            actual: 1
        })
    ));
    assert!(resumed.take_events().is_empty());
    player.poll(Some((2, &mut view)), true, open);
    assert_eq!(
        *log.borrow(),
        [cue(old_cue), Playback::Release, cue(new_cue), cue(0)]
    );
    // Refocusing restores a retained loop, so silence must survive the restart.
    player.poll(Some((2, &mut view)), false, open);
    player.poll(Some((2, &mut view)), true, open);
    assert_eq!(
        *log.borrow(),
        [
            cue(old_cue),
            Playback::Release,
            cue(new_cue),
            cue(0),
            Playback::Release
        ]
    );
    assert_eq!(player.status(), None);
    Ok(())
}

fn uuid(marker: u8) -> [u8; 16] {
    [marker, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 0]
}

fn cue(id: u32) -> Playback {
    Playback::Cue(SoundCue {
        id,
        source: PresentationSource::Global,
        ambient: true,
        place: play::SoundPlace::Here,
    })
}

async fn snapshot(peer: &mut DuplexStream, generation: u64, sequence: u64) -> TestResult {
    let own_identity = [0xa0; 16];
    let position = ActorPosition {
        x: 0,
        y: 0,
        floor: 0,
    };
    let spatial = encode_world_spatial_entities_snapshot(&WorldSpatialEntitiesSnapshot {
        content_generation: [1; 32],
        actor_position: position,
        own_identity,
        entities: vec![WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind: EntityKind::Player,
            entity: EntityRef {
                identity: own_identity,
                generation: 1,
            },
            position,
            detail: EntityDetail::Actor {
                direction: StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
        }],
    })
    .map_err(|error| format!("{error:?}"))?;
    let overlay =
        encode_world_object_overlay_snapshot(&[]).map_err(|error| format!("{error:?}"))?;
    for frame in encode_single_chunk_snapshot(
        generation,
        generation,
        sequence,
        &[
            DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 2,
                payload: &spatial,
            },
            DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &overlay,
            },
            DomainSnapshot {
                domain_id: STATE_DOMAIN_AMBIENT_SOUND,
                revision: 0,
                snapshot_type: 1,
                payload: &[],
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

fn capture() -> TestResult<(u32, Vec<u8>, Vec<u8>)> {
    let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        // Presentation payloads recorded by f_w24_wire_reconnect_replaces_an_unapplied_clear_once.
        const THAIS_NIGHT: [u8; 10] = [0x0a, 8, 8, 1, 0x10, 1, 0x42, 2, 8, 28];
        const CLEAR: [u8; 10] = [0x0a, 8, 8, 1, 0x10, 1, 0x42, 2, 8, 0];
        return Ok((28, THAIS_NIGHT.to_vec(), CLEAR.to_vec()));
    };
    let root = std::path::PathBuf::from(root);
    let expected = std::fs::read_to_string(root.join("w24-expected.txt"))?;
    let city_cue: u32 = expected
        .lines()
        .find_map(|line| line.strip_prefix("city="))
        .ok_or("capture is missing expected city cue")?
        .parse()?;
    assert_ne!(city_cue, 0);
    Ok((
        city_cue,
        std::fs::read(root.join("w24-city.bin"))?,
        std::fs::read(root.join("w24-outside.bin"))?,
    ))
}

fn ambient_batch(cue_id: u32) -> TestResult<Vec<u8>> {
    encode_presentation_batch(&[PresentationEvent {
        decision_ordinal: 1,
        emission_ordinal: 1,
        kind: PresentationEventKind::AmbientSound { cue_id },
    }])
    .map_err(|error| format!("{error:?}").into())
}

async fn ambient(
    peer: &mut DuplexStream,
    generation: u64,
    sequence: u64,
    base: u64,
    payload: &[u8],
) -> TestResult {
    write_frame(
        peer,
        &encode_state_delta(
            generation,
            sequence,
            STATE_DOMAIN_AMBIENT_SOUND,
            base,
            base + 1,
            1,
            payload,
        )?,
    )
    .await?;
    Ok(())
}

#[cfg(all(target_os = "linux", feature = "bevy-shell"))]
mod rodio_playback {
    use super::{TestResult, ambient_batch, capture};
    use oteryn_client::play::{AudioOutput, AudioSettings, SoundCue};
    use oteryn_protocol_oteryn::presentation::{
        PresentationEvent, PresentationEventKind, PresentationSource, decode_presentation_batch,
    };
    use std::fs::{self, File};
    use std::io::{Read, Seek, SeekFrom};
    use std::path::Path;
    use std::process::Command;
    use std::time::{Duration, Instant};

    const PROBE_DIR: &str = "OTERYN_TEST_W24_PCM_DIR";
    const CAPTURE_FILE: &str = "ambient.s16";
    const CITY_LEVEL: i16 = 8_192;

    #[test]
    fn f_w24_rodio_replaces_the_loop_once_and_stops_at_exit() -> TestResult {
        if let Some(directory) = std::env::var_os(PROBE_DIR) {
            return play_through_alsa(Path::new(&directory));
        }
        // ALSA caches its process-global configuration. Put the real CPAL output on a
        // private PCM in a child so other tests keep their own audio configuration.
        let directory = tempfile::tempdir()?;
        let path = directory.path();
        let (city, _, _) = capture()?;
        let manifest = catalog(path, city)?;
        let pcm = path.join(CAPTURE_FILE);
        File::create(&pcm)?;
        let config = path.join("alsa.conf");
        fs::write(
            &config,
            format!(
                r#"pcm.!default {{
                     type plug
                     slave {{
                         pcm {{
                             type file
                             slave.pcm {{ type null }}
                             file "{}"
                             format raw
                         }}
                         format S16_LE
                         rate 48000
                         channels 2
                     }}
                 }}"#,
                pcm.display()
            ),
        )?;
        let (_, module) = module_path!().split_once("::").ok_or("test module")?;
        let case = format!("{module}::f_w24_rodio_replaces_the_loop_once_and_stops_at_exit");
        let status = Command::new(std::env::current_exe()?)
            .args(["--exact", &case, "--nocapture"])
            .env(PROBE_DIR, path)
            .env("ALSA_CONFIG_PATH", config)
            .env("OTERYN_SOUND_DIR", path)
            .env("OTERYN_SOUND_MANIFEST", path.join("manifest.json"))
            .env("OTERYN_SOUND_MANIFEST_SHA256", manifest)
            .status()?;
        assert!(
            status.success(),
            "Rodio PCM test child exited with {status}"
        );
        Ok(())
    }

    fn replacement_id(city: u32) -> u32 {
        if city == 28 { 25 } else { 28 }
    }

    fn catalog(directory: &Path, city: u32) -> TestResult<String> {
        let files = [
            ("sounds.dat", b"fixture metadata".to_vec()),
            ("city.wav", wave(CITY_LEVEL)),
            ("replacement.wav", wave(-CITY_LEVEL)),
        ];
        let mut entries = Vec::new();
        for (name, bytes) in files {
            fs::write(directory.join(name), &bytes)?;
            entries.push(serde_json::json!({
                "name": name,
                "sha256": oteryn_client_assets::text_sha256(&bytes),
            }));
        }
        let manifest = serde_json::to_vec(&serde_json::json!({
            "schema": "OTERYN_CLIENT_ASSET_MANIFEST/v1",
            "sound_data": "sounds.dat",
            "sound_cues": {"1": ["city.wav"]},
            "ambient_cues": {
                (city.to_string()): ["city.wav"],
                (replacement_id(city).to_string()): ["replacement.wav"],
            },
            "files": entries,
        }))?;
        fs::write(directory.join("manifest.json"), &manifest)?;
        Ok(oteryn_client_assets::text_sha256(&manifest))
    }

    fn wave(sample: i16) -> Vec<u8> {
        // One tenth of a second. The opposite amplitudes distinguish a replacement
        // from their mixture without relying on a physical speaker or input device.
        let length = 4_800_u32 * 2;
        let mut bytes = b"RIFF".to_vec();
        bytes.extend((36 + length).to_le_bytes());
        bytes.extend(b"WAVEfmt ");
        bytes.extend(16_u32.to_le_bytes());
        bytes.extend(1_u16.to_le_bytes());
        bytes.extend(1_u16.to_le_bytes());
        bytes.extend(48_000_u32.to_le_bytes());
        bytes.extend(96_000_u32.to_le_bytes());
        bytes.extend(2_u16.to_le_bytes());
        bytes.extend(16_u16.to_le_bytes());
        bytes.extend(b"data");
        bytes.extend(length.to_le_bytes());
        for _ in 0..4_800 {
            bytes.extend(sample.to_le_bytes());
        }
        bytes
    }

    fn play_through_alsa(directory: &Path) -> TestResult {
        let (city_id, city, clear) = capture()?;
        let mut output = AudioOutput::from_environment()?;
        let mut pcm = File::open(directory.join(CAPTURE_FILE))?;
        let cue = |payload: &[u8]| -> TestResult<SoundCue> {
            let events =
                decode_presentation_batch(payload).map_err(|error| format!("{error:?}"))?;
            let [
                PresentationEvent {
                    kind: PresentationEventKind::AmbientSound { cue_id },
                    ..
                },
            ] = events.as_slice()
            else {
                return Err(format!("unexpected ambient batch {events:?}").into());
            };
            Ok(SoundCue {
                id: *cue_id,
                source: PresentationSource::Global,
                ambient: true,
                place: oteryn_client::play::SoundPlace::Here,
            })
        };
        let settings = AudioSettings {
            master_volume: 100,
            ..AudioSettings::default()
        };
        output.update(settings, vec![cue(&city)?]);
        assert_eq!(output.status(), None);
        wait_for_pcm(&mut pcm, CITY_LEVEL)?;

        // Repeating the same cue must keep the existing sink. Any reopen now fails
        // the real catalog read because its manifest-pinned file has been removed.
        fs::remove_file(directory.join("city.wav"))?;
        output.update(settings, vec![cue(&city)?]);
        assert_eq!(output.status(), None);
        wait_for_pcm(&mut pcm, CITY_LEVEL)?;

        output.update(
            settings,
            vec![cue(&ambient_batch(replacement_id(city_id))?)?],
        );
        assert_eq!(output.status(), None);
        wait_for_pcm(&mut pcm, -CITY_LEVEL)?;
        output.update(settings, vec![cue(&clear)?]);
        assert_eq!(output.status(), None);
        wait_for_pcm(&mut pcm, 0)?;
        Ok(())
    }

    fn wait_for_pcm(pcm: &mut File, level: i16) -> TestResult {
        let start = pcm.metadata()?.len().next_multiple_of(2);
        pcm.seek(SeekFrom::Start(start))?;
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut run = 0;
        let mut buffer = [0_u8; 8_192];
        while Instant::now() < deadline && pcm.stream_position()? - start < 32 * 1024 * 1024 {
            let read = pcm.read(&mut buffer)?;
            for &sample in buffer[..read].as_chunks::<2>().0 {
                if i16::from_le_bytes(sample).abs_diff(level) <= 1 {
                    run += 1;
                    if run >= 16_384 {
                        return Ok(());
                    }
                } else {
                    run = 0;
                }
            }
            if read == 0 {
                std::thread::yield_now();
            }
        }
        Err(format!("PCM never settled at sample level {level}").into())
    }
}
