use super::driver::{Output, Player};
use crate::play::{
    AudioSettings, Outbox, PlayLink, PlayView, SoundCue, SoundPlace, UiSound, play_channel,
};
use oteryn_session::{
    AppliedDelta, PresentationEvent, PresentationEventKind, PresentationSource, SessionEvent,
};
use std::{cell::RefCell, rc::Rc};

mod batch11_volumes;
mod batch33_sound_boxes;
mod batch9_sound_wire;
mod click;

type TestResult = Result<(), Box<dyn std::error::Error>>;
#[derive(Debug, Clone, PartialEq)]
enum Event {
    Open(String),
    Render(AudioSettings, Vec<SoundCue>, Vec<UiSound>),
    Stop,
}
struct Recording(Rc<RefCell<Vec<Event>>>);
impl Output for Recording {
    fn update(&mut self, settings: AudioSettings, cues: Vec<SoundCue>, ui: Vec<UiSound>) {
        self.0.borrow_mut().push(Event::Render(settings, cues, ui));
    }
    fn stop(&mut self) {
        self.0.borrow_mut().push(Event::Stop);
    }
}
struct Play {
    view: PlayView,
    link: PlayLink,
    outbox: Outbox,
    _commands: tokio::sync::mpsc::UnboundedReceiver<crate::combat_input::PlayCommand>,
}
impl Play {
    fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let (link, commands, outbox) = play_channel();
        link.use_shared_frontend();
        let mut view = PlayView::new(oteryn_renderer::TileCoord::new(0, 0), 0, &[])?;
        view.use_shared_frontend();
        Ok(Self {
            view,
            link,
            outbox,
            _commands: commands,
        })
    }
    fn events(&mut self, kinds: Vec<PresentationEventKind>) -> TestResult {
        self.outbox
            .push(vec![SessionEvent::Presentation(AppliedDelta {
                server_sequence: 1,
                base_revision: 0,
                new_revision: 1,
                value: kinds
                    .into_iter()
                    .map(|kind| PresentationEvent {
                        decision_ordinal: 1,
                        emission_ordinal: 1,
                        kind,
                    })
                    .collect(),
            })]);
        self.view.tick(&self.link).map_err(|_| "tick")?;
        Ok(())
    }
    fn chat(&mut self) -> TestResult {
        self.outbox.push(vec![SessionEvent::ChatLine(AppliedDelta {
            server_sequence: 2,
            base_revision: 0,
            new_revision: 1,
            value: oteryn_session::ChatLine::Private {
                speaker_name: "Fixture".into(),
                text: "Confirmed message".into(),
            },
        })]);
        self.view.tick(&self.link).map_err(|_| "tick")?;
        Ok(())
    }
}

#[test]
fn single_sound_preserves_source_and_identity_and_is_consumed_once() -> TestResult {
    // audit row L13-309
    let mut play = Play::new()?;
    let spatial = PresentationEventKind::Sound {
        position: oteryn_session::ActorPosition {
            x: 8,
            y: 9,
            floor: 7,
        },
        cue_id: 202,
        source: PresentationSource::Others,
        secondary_cue_id: 0,
    };
    play.events(vec![sound(101)])?;
    assert_eq!(
        play.view.take_sound_cues(),
        [SoundCue {
            id: 101,
            source: PresentationSource::Own,
            ambient: false,
            // The player's own sounds stay in the middle while he walks.
            place: SoundPlace::Here,
        }]
    );
    play.events(vec![spatial])?;
    assert_eq!(
        play.view.take_sound_cues(),
        [SoundCue {
            id: 202,
            source: PresentationSource::Others,
            ambient: false,
            place: SoundPlace::Away { east: 8, south: 9 },
        }]
    );
    assert!(play.view.take_sound_cues().is_empty());
    Ok(())
}

#[test]
fn double_sound_remains_paired_and_plays_neither_half_twice() -> TestResult {
    // audit row L13-310
    let mut play = Play::new()?;
    play.events(vec![PresentationEventKind::Sound {
        position: oteryn_session::ActorPosition {
            x: 3,
            y: 4,
            floor: 5,
        },
        cue_id: 301,
        source: PresentationSource::Others,
        secondary_cue_id: 302,
    }])?;
    assert_eq!(
        play.view.take_sound_cues(),
        [
            SoundCue {
                id: 301,
                source: PresentationSource::Others,
                ambient: false,
                place: SoundPlace::Away { east: 3, south: 4 },
            },
            SoundCue {
                id: 302,
                source: PresentationSource::Others,
                ambient: false,
                place: SoundPlace::Away { east: 3, south: 4 },
            },
        ]
    );
    assert!(play.view.take_sound_cues().is_empty());
    Ok(())
}

#[test]
fn ambient_updates_recover_latest_area_then_silence_without_retaining_old_area() -> TestResult {
    // audit row L13-311
    let mut play = Play::new()?;
    for cue_id in [41, 42, 0] {
        play.events(vec![PresentationEventKind::AmbientSound { cue_id }])?;
    }
    assert_eq!(
        play.view.take_sound_cues(),
        [SoundCue {
            id: 0,
            source: PresentationSource::Global,
            ambient: true,
            place: SoundPlace::Here,
        }]
    );
    assert!(play.view.take_sound_cues().is_empty());
    Ok(())
}

#[test]
// DEFECT L13-312: expected Replacement remains authoritative and explicit stop remains silent; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn music_replacement_and_stop_do_not_accept_a_delayed_stale_frame_observed_defect_l13_312()
-> TestResult {
    // audit row L13-312
    // The wire has no music event; exercise the actual loop reducer and pin the observed defect:
    // an old loop accepted after a stop restarts playback.
    let mut play = Play::new()?;
    for cue_id in [52, 0, 51] {
        play.events(vec![PresentationEventKind::AmbientSound { cue_id }])?;
    }
    assert_eq!(
        play.view.take_sound_cues(),
        [SoundCue {
            id: 51,
            source: PresentationSource::Global,
            ambient: true,
            place: SoundPlace::Here,
        }]
    );
    Ok(())
}

fn sound(id: u32) -> PresentationEventKind {
    PresentationEventKind::Sound {
        position: oteryn_session::ActorPosition {
            x: 0,
            y: 0,
            floor: 0,
        },
        cue_id: id,
        source: PresentationSource::Own,
        secondary_cue_id: 0,
    }
}
fn open(log: &Rc<RefCell<Vec<Event>>>, device: &str) -> Result<Recording, String> {
    log.borrow_mut().push(Event::Open(device.to_owned()));
    Ok(Recording(Rc::clone(log)))
}
#[test]
fn confirmed_queues_reach_output_once_with_accepted_settings_and_ui_filters() -> TestResult {
    let mut play = Play::new()?;
    let mut preferences = play.view.preferences().clone();
    preferences.audio.master_volume = 40;
    preferences.audio.ui_sounds[3] = false;
    play.view.set_preferences(preferences.clone())?;
    play.events(vec![sound(41)])?;
    play.chat()?;
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut player = Player::default();
    player.poll(Some((1, &mut play.view)), true, |device| open(&log, device));
    let expected = SoundCue {
        id: 41,
        source: PresentationSource::Own,
        ambient: false,
        place: SoundPlace::Here,
    };
    assert!(
        log.borrow()
            .iter()
            .any(|event| matches!(event,Event::Render(settings,cues,ui)
        if *settings == preferences.audio && cues == &[expected] && ui.is_empty()))
    );
    assert!(play.view.take_sound_cues().is_empty());
    assert!(play.view.take_ui_sounds().is_empty());
    assert_eq!(play.view.preferences().audio, preferences.audio);
    Ok(())
}

type Rendered = (AudioSettings, Vec<SoundCue>, Vec<UiSound>);

fn rendered(log: &Rc<RefCell<Vec<Event>>>) -> Result<Rendered, Box<dyn std::error::Error>> {
    log.borrow()
        .iter()
        .rev()
        .find_map(|event| match event {
            Event::Render(settings, cues, ui) => Some((*settings, cues.clone(), ui.clone())),
            _ => None,
        })
        .ok_or_else(|| "rendered frame".into())
}

#[test]
fn focus_drops_transients_and_resumes_only_the_latest_confirmed_ambient() -> TestResult {
    let mut play = Play::new()?;
    play.events(vec![
        PresentationEventKind::AmbientSound { cue_id: 7 },
        sound(41),
    ])?;
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut player = Player::default();
    player.poll(Some((1, &mut play.view)), true, |device| open(&log, device));
    play.events(vec![
        sound(42),
        PresentationEventKind::AmbientSound { cue_id: 8 },
    ])?;
    play.chat()?;
    player.poll(Some((1, &mut play.view)), false, |device| {
        open(&log, device)
    });
    assert_eq!(
        log.borrow()
            .iter()
            .filter(|event| matches!(event, Event::Stop))
            .count(),
        1
    );
    assert!(play.view.take_sound_cues().is_empty());
    assert!(play.view.take_ui_sounds().is_empty());
    player.poll(Some((1, &mut play.view)), true, |device| open(&log, device));
    let (_, cues, ui) = rendered(&log)?;
    assert_eq!(
        cues,
        [SoundCue {
            id: 8,
            source: PresentationSource::Global,
            ambient: true,
            place: SoundPlace::Here,
        }]
    );
    assert!(ui.is_empty());
    // An authoritative stop received in the background must not resurrect the loop.
    play.events(vec![PresentationEventKind::AmbientSound { cue_id: 0 }])?;
    player.poll(Some((1, &mut play.view)), false, |device| {
        open(&log, device)
    });
    player.poll(Some((1, &mut play.view)), true, |device| open(&log, device));
    assert!(rendered(&log)?.1.is_empty());
    Ok(())
}

#[test]
fn device_and_generation_changes_stop_old_stream_and_never_replay_old_session_cues() -> TestResult {
    let mut play = Play::new()?;
    play.events(vec![PresentationEventKind::AmbientSound { cue_id: 7 }])?;
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut player = Player::default();
    player.poll(Some((1, &mut play.view)), true, |device| open(&log, device));
    let mut preferences = play.view.preferences().clone();
    preferences.audio_device = "Selected output".into();
    play.view.set_preferences(preferences)?;
    player.poll(Some((1, &mut play.view)), true, |device| open(&log, device));
    assert!(
        log.borrow()
            .contains(&Event::Open("Selected output".into()))
    );
    assert_eq!(
        rendered(&log)?.1,
        [SoundCue {
            id: 7,
            source: PresentationSource::Global,
            ambient: true,
            place: SoundPlace::Here,
        }]
    );
    let mut next = Play::new()?;
    next.events(vec![sound(51)])?;
    player.poll(Some((2, &mut next.view)), true, |device| open(&log, device));
    assert_eq!(
        rendered(&log)?.1,
        [SoundCue {
            id: 51,
            source: PresentationSource::Own,
            ambient: false,
            place: SoundPlace::Here,
        }]
    );
    player.poll(None, true, |device| open(&log, device));
    assert_eq!(
        log.borrow()
            .iter()
            .filter(|event| matches!(event, Event::Stop))
            .count(),
        3
    );
    drop(player);
    assert_eq!(
        log.borrow()
            .iter()
            .filter(|event| matches!(event, Event::Stop))
            .count(),
        3
    );
    Ok(())
}

#[test]
fn unavailable_output_drains_queues_without_immediate_retries() -> TestResult {
    let mut play = Play::new()?;
    play.events(vec![sound(41)])?;
    let mut player: Player<Recording> = Player::default();
    let mut attempts = 0;
    player.poll(Some((1, &mut play.view)), true, |_| {
        attempts += 1;
        Err("Device unavailable".into())
    });
    assert_eq!(player.status(), Some("Device unavailable"));
    assert!(play.view.take_sound_cues().is_empty());
    player.poll(Some((1, &mut play.view)), true, |_| {
        attempts += 1;
        Err("Device unavailable".into())
    });
    assert_eq!(attempts, 1);
    player.poll(Some((2, &mut play.view)), true, |_| {
        attempts += 1;
        Err("Device unavailable".into())
    });
    assert_eq!(attempts, 2);
    Ok(())
}

#[test]
fn transient_output_failure_retries_after_backoff_and_restores_ambient() -> TestResult {
    use std::time::{Duration, Instant};
    let mut play = Play::new()?;
    play.events(vec![PresentationEventKind::AmbientSound { cue_id: 7 }])?;
    let mut player: Player<Recording> = Player::default();
    let log = Rc::new(RefCell::new(Vec::new()));
    let now = Instant::now();
    let mut attempts = 0;
    player.poll_at(
        Some((1, &mut play.view)),
        true,
        |_| {
            attempts += 1;
            Err("Device unavailable".into())
        },
        now,
    );
    assert_eq!(player.status(), Some("Device unavailable"));
    player.poll_at(
        Some((1, &mut play.view)),
        true,
        |device| {
            attempts += 1;
            open(&log, device)
        },
        now + Duration::from_millis(500),
    );
    assert_eq!(attempts, 1);
    player.poll_at(
        Some((1, &mut play.view)),
        true,
        |device| {
            attempts += 1;
            open(&log, device)
        },
        now + Duration::from_secs(1),
    );
    assert_eq!(attempts, 2);
    assert_eq!(player.status(), None);
    assert_eq!(
        rendered(&log)?.1,
        [SoundCue {
            id: 7,
            source: PresentationSource::Global,
            ambient: true,
            place: SoundPlace::Here,
        }]
    );
    player.poll_at(
        Some((1, &mut play.view)),
        true,
        |device| {
            attempts += 1;
            open(&log, device)
        },
        now + Duration::from_secs(2),
    );
    assert_eq!(attempts, 2);
    assert!(rendered(&log)?.1.is_empty());
    Ok(())
}

#[test]
fn rv3404_game_audio_opens_off_the_frame() -> TestResult {
    use super::super::owner::{ActivePlay, HostOwner, Phase};
    use bevy::{prelude::*, window::PrimaryWindow};
    let play = Play::new()?;
    let mut owner = HostOwner::new(None)?;
    owner.play = Some(ActivePlay {
        view: play.view,
        link: play.link,
    });
    owner.phase = Phase::Playing;
    let mut app = App::new();
    app.insert_non_send(owner);
    super::install(&mut app);
    app.world_mut().spawn((
        Window {
            focused: true,
            ..default()
        },
        PrimaryWindow,
    ));
    crate::play::check_audio_frame(|| app.update());
    Ok(())
}

#[test]
fn running_game_stream_reports_device_loss_and_reopens_with_ambient() -> TestResult {
    use std::{
        sync::mpsc,
        time::{Duration, Instant},
    };
    struct Stream(mpsc::Sender<(std::thread::ThreadId, Vec<SoundCue>)>);
    impl Output for Stream {
        fn update(&mut self, _: AudioSettings, cues: Vec<SoundCue>, _: Vec<UiSound>) {
            assert!(self.0.send((std::thread::current().id(), cues)).is_ok());
        }
        fn stop(&mut self) {}
    }
    let mut play = Play::new()?;
    play.events(vec![
        PresentationEventKind::AmbientSound { cue_id: 7 },
        sound(41),
    ])?;
    let (renders, rendered) = mpsc::channel();
    let (callbacks, callback) = mpsc::channel();
    let mut player = Player::default();
    let open = |device: &str| {
        let renders = renders.clone();
        let callbacks = callbacks.clone();
        super::worker::WorkerOutput::start(device.to_owned(), move |_, errors| {
            assert!(
                callbacks
                    .send(crate::play::AudioOutput::device_error_callback(errors))
                    .is_ok()
            );
            Ok(Stream(renders))
        })
    };
    let now = Instant::now();
    player.poll_at(Some((1, &mut play.view)), true, open, now);
    let timeout = Duration::from_secs(5);
    let (thread, cues) = rendered.recv_timeout(timeout)?;
    assert_ne!(thread, std::thread::current().id());
    assert_eq!(cues.len(), 2);
    let failure = rodio::cpal::StreamError::DeviceNotAvailable;
    let message = failure.to_string();
    callback.recv_timeout(timeout)?(failure);
    player.poll_at(Some((1, &mut play.view)), true, open, now);
    assert_eq!(player.status(), Some(message.as_str()));
    player.poll_at(
        Some((1, &mut play.view)),
        true,
        open,
        now + Duration::from_secs(1),
    );
    let (_, cues) = rendered.recv_timeout(timeout)?;
    assert_eq!(cues.len(), 1);
    assert!(cues[0].ambient && cues[0].id == 7);
    Ok(())
}

#[test]
fn a_recovered_cue_clears_the_reported_stream_error() -> TestResult {
    use std::{
        sync::mpsc,
        time::{Duration, Instant},
    };
    struct Flaky(mpsc::Sender<()>, usize);
    impl Output for Flaky {
        fn update(&mut self, _: AudioSettings, _: Vec<SoundCue>, _: Vec<UiSound>) {
            self.1 += 1;
            let _ = self.0.send(());
        }
        fn stop(&mut self) {}
        fn status(&self) -> Option<&str> {
            (self.1 == 1).then_some("cue failed")
        }
    }
    let (renders, rendered) = mpsc::channel();
    let mut output =
        super::worker::WorkerOutput::start(String::new(), move |_, _| Ok(Flaky(renders, 0)))?;
    let timeout = Duration::from_secs(5);
    let mut settings = AudioSettings::default();
    output.update(settings, vec![], vec![]);
    rendered.recv_timeout(timeout)?;
    let deadline = Instant::now() + timeout;
    while output.status().is_none() {
        output.update(settings, vec![], vec![]);
        assert!(Instant::now() < deadline, "the failure was not reported");
        std::thread::yield_now();
    }
    settings.master_volume = 40;
    output.update(settings, vec![], vec![]);
    rendered.recv_timeout(timeout)?;
    while output.status().is_some() {
        output.update(settings, vec![], vec![]);
        assert!(Instant::now() < deadline, "the old failure stayed");
        std::thread::yield_now();
    }
    Ok(())
}

/// The options page shows the failure above its sliders, so a retry must not hide it for a moment.
#[test]
fn a_failure_stays_reported_while_the_device_is_tried_again() -> TestResult {
    use std::{
        sync::{Arc, Mutex, mpsc},
        time::{Duration, Instant},
    };
    struct Silent;
    impl Output for Silent {
        fn update(&mut self, _: AudioSettings, _: Vec<SoundCue>, _: Vec<UiSound>) {}
        fn stop(&mut self) {}
    }
    let mut play = Play::new()?;
    let mut player = Player::default();
    let (answer, answers) = mpsc::channel::<Result<(), String>>();
    let answers = Arc::new(Mutex::new(answers));
    let open = |device: &str| {
        let answers = answers.clone();
        super::worker::WorkerOutput::start(device.to_owned(), move |_, _| {
            let answers = answers.lock().map_err(|error| error.to_string())?;
            answers.recv().map_err(|error| error.to_string())??;
            Ok(Silent)
        })
    };
    let now = Instant::now();
    let deadline = now + Duration::from_secs(5);
    answer.send(Err("no device".into()))?;
    while player.status().is_none() {
        player.poll_at(Some((1, &mut play.view)), true, open, now);
        assert!(Instant::now() < deadline, "the failure was not reported");
        std::thread::yield_now();
    }
    // The second attempt waits for its answer.
    let retry = now + Duration::from_secs(1);
    for _ in 0..3 {
        player.poll_at(Some((1, &mut play.view)), true, open, retry);
        assert_eq!(player.status(), Some("no device"));
    }
    answer.send(Ok(()))?;
    while player.status().is_some() {
        player.poll_at(Some((1, &mut play.view)), true, open, retry);
        assert!(Instant::now() < deadline, "the old failure stayed");
        std::thread::yield_now();
    }
    Ok(())
}
