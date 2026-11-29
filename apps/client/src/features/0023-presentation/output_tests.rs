use super::*;

#[test]
fn live_rodio_sinks_keep_ui_attenuation_when_accepted_gains_change() {
    // Rodio's upstream in-memory mixer exercises live sinks without opening a hardware device.
    let (mixer, _source) = rodio::mixer::mixer(1, 48_000);
    let mut voices = Vec::new();
    for scale in [0.15, 1.0] {
        let sink = Sink::connect_new(&mixer);
        sink.append(rodio::source::SineWave::new(440.0).take_duration(Duration::from_millis(70)));
        voices.push(Voice {
            source: PresentationSource::Global,
            channel: SoundChannel::Ui,
            class: None,
            sink,
            scale,
        });
    }
    let mut settings = AudioSettings {
        master_volume: 40,
        ..Default::default()
    };
    update_voices(&mut voices, settings);
    assert_eq!(voices.len(), 2);
    assert!((voices[0].sink.volume() - 0.06).abs() < f32::EPSILON);
    assert!((voices[1].sink.volume() - 0.4).abs() < f32::EPSILON);
    settings.muted = true;
    update_voices(&mut voices, settings);
    assert!(voices.iter().all(|voice| voice.sink.volume() == 0.0));
    for voice in voices {
        voice.sink.stop();
    }
}

#[test]
fn device_names_stay_valid_after_the_first_asking_thread_exits() {
    // The Sound page lists devices from whichever thread builds it; a thread that has exited must
    // not take the shared host enumerator with it (an access violation on Windows before).
    let first = std::thread::spawn(audio_device_names).join();
    assert!(first.is_ok());
    let second = std::thread::spawn(audio_device_names).join();
    assert!(second.is_ok());
    let current = audio_device_names();
    assert_eq!(first.ok(), Some(current.clone()));
    assert_eq!(second.ok(), Some(current));
}

#[test]
fn a_failed_audio_host_pin_is_retried_and_a_successful_one_is_kept() {
    let pinned = std::sync::Mutex::new(false);
    let mut attempts = 0;
    pin_once(&pinned, || {
        attempts += 1;
        false
    });
    pin_once(&pinned, || {
        attempts += 1;
        true
    });
    pin_once(&pinned, || {
        attempts += 1;
        true
    });
    assert_eq!(
        attempts, 2,
        "a failed pin was not retried, or a kept pin ran again"
    );
}

#[path = "../../bevy_shell/audio/driver.rs"]
mod desktop_driver;

struct ObservedOutput {
    audio: AudioOutput,
    active: std::rc::Rc<std::cell::Cell<Option<u32>>>,
}

impl desktop_driver::Output for ObservedOutput {
    fn update(
        &mut self,
        settings: AudioSettings,
        cues: Vec<SoundCue>,
        _: Vec<crate::play::UiSound>,
    ) {
        self.audio.update(settings, cues);
        self.active
            .set(self.audio.ambient.as_ref().map(|(id, _)| *id));
    }

    fn stop(&mut self) {
        self.audio.stop();
        self.active
            .set(self.audio.ambient.as_ref().map(|(id, _)| *id));
    }

    fn status(&self) -> Option<&str> {
        self.audio.status()
    }
}

#[test]
#[ignore = "requires fresh live capture and production sound catalogue"]
fn w24_ambient_capture_reaches_native_mixer() -> Result<(), Box<dyn std::error::Error>> {
    use crate::play::{PlayView, Pushed, feature_0023_presentation::protocol::presentation};
    use oteryn_protocol_oteryn::logout::{LogoutResult, decode_logout_result};
    use oteryn_protocol_oteryn::presentation::{
        STATE_DOMAIN_AMBIENT_SOUND, decode_presentation_batch,
    };
    use oteryn_protocol_oteryn::{
        CommandStatus, MessageType, decode_command_result, decode_framed_envelope,
        decode_state_delta,
    };
    use oteryn_session::{AppliedDelta, PresentationEventKind};

    let root = std::env::var_os("E2E_ALL_W24_PLAYBACK_DIR")
        .filter(|path| !path.is_empty())
        .ok_or("W24 desktop playback requires a fresh live capture directory")?;
    let catalog = AudioOutput::configured_catalog()?;
    let day = catalog
        .read_channel(25, 0, true)?
        .ok_or("production Thais day cue missing")?;
    let night = catalog
        .read_channel(28, 0, true)?
        .ok_or("production Thais night cue missing")?;
    assert_ne!(
        day, night,
        "Thais day and night resolve to identical production audio"
    );

    let mode = std::env::var("E2E_ALL_W24_MODE")?;
    if !matches!(mode.as_str(), "client" | "full") {
        return Err("unknown W24 playback mode".into());
    }
    let root = Path::new(&root).join(mode);
    let (mixer, mut samples) = rodio::mixer::mixer(1, 48_000);
    let mut player = desktop_driver::Player::<ObservedOutput>::default();
    let active = std::rc::Rc::new(std::cell::Cell::new(None));
    let mut final_city_cue = None;
    for (generation, name) in ["w24-exit.bin", "w24-entry.bin", "w24-relog.bin"]
        .into_iter()
        .enumerate()
    {
        let mut view = PlayView::new(oteryn_renderer::TileCoord::new(0, 0), 0, &[])?;
        let bytes = std::fs::read(root.join(name))?;
        let mut frames = bytes.as_slice();
        let mut cues = Vec::new();
        let mut logout_seen = false;
        while !frames.is_empty() {
            let length =
                u32::from_be_bytes(frames.get(..4).ok_or("missing frame length")?.try_into()?)
                    as usize;
            let (frame, remaining) = frames
                .split_at_checked(length + 4)
                .ok_or("truncated frame")?;
            frames = remaining;
            let envelope = decode_framed_envelope(frame)?;
            if frames.is_empty() {
                assert_eq!(envelope.message_type(), MessageType::CommandResult);
                let reply = decode_command_result(envelope.payload())?;
                assert_eq!(reply.status, CommandStatus::Accepted);
                assert_eq!(
                    decode_logout_result(reply.payload),
                    Ok(LogoutResult::Accepted)
                );
                assert_eq!(active.get(), cues.last().copied().filter(|cue| *cue != 0));
                player.poll(None, true, |_| Err("logout attempted to open audio".into()));
                assert_eq!(active.get(), None);
                assert_mixer_audio(&mut samples, false);
                logout_seen = true;
                continue;
            }
            if envelope.message_type() != MessageType::StateDelta {
                continue;
            }
            let delta = decode_state_delta(envelope.payload())?;
            if delta.domain_id != STATE_DOMAIN_AMBIENT_SOUND {
                continue;
            }
            let events =
                decode_presentation_batch(delta.payload).map_err(|error| format!("{error:?}"))?;
            let [event] = events.as_slice() else {
                return Err("expected one ambient playback event".into());
            };
            let PresentationEventKind::AmbientSound { cue_id } = event.kind else {
                return Err("expected an ambient playback event".into());
            };
            assert!(matches!(cue_id, 0 | 25 | 28));
            let mut pushed = Pushed::default();
            presentation(
                &mut pushed,
                AppliedDelta {
                    server_sequence: envelope.server_sequence(),
                    base_revision: delta.base_revision,
                    new_revision: delta.new_revision,
                    value: events,
                },
            );
            view.enqueue(pushed.sounds);
            player.poll(Some((generation as u64, &mut view)), true, |_| {
                Ok(ObservedOutput {
                    active: active.clone(),
                    audio: AudioOutput {
                        mixer: mixer.clone(),
                        _stream: None,
                        catalog: AudioOutput::configured_catalog()?,
                        voices: Vec::new(),
                        ambient: None,
                        error: None,
                    },
                })
            });
            assert_eq!(player.status(), None);
            assert_eq!(active.get(), (cue_id != 0).then_some(cue_id));
            assert_mixer_audio(&mut samples, cue_id != 0);
            cues.push(cue_id);
        }
        assert!(logout_seen, "{name} has no final logout reply");
        match (name, cues.as_slice()) {
            ("w24-exit.bin", [25 | 28, 0]) => {}
            ("w24-entry.bin", [0, 25 | 28, 0, first @ (25 | 28), second @ (25 | 28), last]) => {
                assert_ne!(
                    first, second,
                    "stationary period must replace the active loop"
                );
                assert_eq!(
                    first, last,
                    "second stationary transition must restore the loop"
                );
                final_city_cue = Some(*last);
            }
            ("w24-relog.bin", [cue @ (25 | 28)]) => assert_eq!(Some(*cue), final_city_cue),
            _ => return Err(format!("unexpected {name} mixer cues {cues:?}").into()),
        }
    }
    println!("W24_PRODUCTION_AUDIO_PLAYBACK_VERIFIED");
    Ok(())
}

fn assert_mixer_audio(samples: &mut impl Iterator<Item = f32>, audible: bool) {
    // Sink::stop takes effect at Rodio's 5 ms periodic-access boundary.
    for _ in 0..240 {
        let _ = samples.next();
    }
    let heard = (0..48_000).any(|_| samples.next().unwrap_or_default().abs() > 0.000_01);
    assert_eq!(heard, audible, "unexpected ambient mixer output");
}

#[test]
fn w24_synthetic_mixer_regression() -> Result<(), Box<dyn std::error::Error>> {
    use crate::play::{PlayView, Pushed, feature_0023_presentation::protocol::presentation};
    use oteryn_session::{AppliedDelta, PresentationEvent, PresentationEventKind};
    use std::fs;

    // One constant sample per asset makes looping and replacement observable in the real mixer.
    let wave = |sample: i16| {
        let mut bytes = b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\xbb\0\0\0\x77\x01\0\x02\0\x10\0data\x02\0\0\0".to_vec();
        bytes.extend_from_slice(&sample.to_le_bytes());
        bytes
    };
    let fixture = tempfile::tempdir()?;
    let files = [
        ("sounds.dat", b"test metadata".to_vec()),
        ("day.wav", wave(8192)),
        ("night.wav", wave(-8192)),
    ];
    let entries: Vec<_> = files.iter().map(|(name, bytes)| {
        serde_json::json!({"name": name, "sha256": oteryn_client_assets::text_sha256(bytes)})
    }).collect();
    for (name, bytes) in &files {
        fs::write(fixture.path().join(name), bytes)?;
    }
    let manifest = serde_json::to_vec(&serde_json::json!({
        "schema": "OTERYN_CLIENT_ASSET_MANIFEST/v1", "sound_data": "sounds.dat",
        "sound_cues": {"25": ["day.wav"]},
        "ambient_cues": {"25": ["day.wav"], "28": ["night.wav"]}, "files": entries
    }))?;
    let manifest_path = fixture.path().join("manifest.json");
    fs::write(&manifest_path, &manifest)?;
    let pin = oteryn_client_assets::text_sha256(&manifest);
    let cues = [25, 28, 0, 25, 25].map(|id| AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: vec![PresentationEvent {
            decision_ordinal: 1,
            emission_ordinal: 1,
            kind: PresentationEventKind::AmbientSound { cue_id: id },
        }],
    });
    let (mixer, mut samples) = rodio::mixer::mixer(1, 48_000);
    let active = std::rc::Rc::new(std::cell::Cell::new(None));
    let mut player = desktop_driver::Player::<ObservedOutput>::default();
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(0, 0), 0, &[])?;
    let open = |_: &str| {
        Ok(ObservedOutput {
            active: active.clone(),
            audio: AudioOutput {
                mixer: mixer.clone(),
                _stream: None,
                catalog: SoundCatalog::open(fixture.path(), &manifest_path, &pin)?,
                voices: Vec::new(),
                ambient: None,
                error: None,
            },
        })
    };
    for (index, delta) in cues.into_iter().enumerate() {
        let generation = u64::from(index == 4);
        if generation == 1 {
            player.poll(None, true, open);
            assert_eq!(active.get(), None);
            assert_mixer_audio(&mut samples, false);
            view = PlayView::new(oteryn_renderer::TileCoord::new(0, 0), 0, &[])?;
        }
        let [event] = delta.value.as_slice() else {
            return Err("expected one ambient playback event".into());
        };
        let PresentationEventKind::AmbientSound { cue_id: id } = event.kind else {
            return Err("expected ambient playback event".into());
        };
        let mut pushed = Pushed::default();
        presentation(&mut pushed, delta);
        view.enqueue(pushed.sounds);
        player.poll(Some((generation, &mut view)), true, open);
        assert_eq!(player.status(), None);
        assert_eq!(active.get(), (id != 0).then_some(id));
        // Rodio applies Sink::stop on its 5 ms periodic-access boundary.
        for _ in 0..240 {
            let _ = samples.next();
        }
        for _ in 0..16 {
            let sample = samples.next().unwrap_or(0.0);
            match id {
                25 => assert!(sample > 0.0, "day loop did not play"),
                28 => assert!(sample < 0.0, "night loop did not play"),
                0 => assert_eq!(sample, 0.0, "stop left audible samples"),
                other => return Err(format!("unexpected Thais cue {other}").into()),
            }
        }
    }
    Ok(())
}
