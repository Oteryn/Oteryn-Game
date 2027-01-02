//! Portable native playback through upstream Rodio. No device is opened by headless tests.
use super::{
    AudioSettings, BattleClass, SoundCatalog, SoundChannel, SoundCue, UiSound, select_audio_device,
};
use oteryn_session::PresentationSource;
use rodio::cpal::traits::{DeviceTrait, HostTrait};
/// How the device reports that it stopped, for tests of what the player reads then.
#[cfg(any(test, feature = "test-support"))]
pub use rodio::cpal::StreamError as AudioDeviceError;
use rodio::{Decoder, OutputStream, OutputStreamBuilder, Sink, Source};
use std::io::Cursor;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[path = "../../launcher/score.rs"]
mod score;

struct Voice {
    source: PresentationSource,
    channel: SoundChannel,
    class: Option<BattleClass>,
    sink: Sink,
    scale: f32,
}

/// Which of several recordings of one sound plays this time.
fn variant() -> usize {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos() as usize)
}

fn update_voices(voices: &mut Vec<Voice>, settings: AudioSettings) {
    voices.retain(|voice| !voice.sink.empty());
    for voice in voices {
        voice.sink.set_volume(
            settings.classified_gain(voice.source, voice.channel, voice.class) * voice.scale,
        );
    }
}

pub struct AudioOutput {
    stream: OutputStream,
    catalog: SoundCatalog,
    voices: Vec<Voice>,
    ambient: Option<(u32, Sink)>,
    error: Option<String>,
}

impl AudioOutput {
    pub fn from_environment() -> Result<Self, String> {
        Self::open_reporting("", std::sync::mpsc::sync_channel(1).0)
    }

    pub fn device_error_callback(
        report: std::sync::mpsc::SyncSender<String>,
    ) -> impl FnMut(rodio::cpal::StreamError) + Send + Clone + 'static {
        move |error| {
            let _ = report.try_send(error.to_string());
        }
    }
    pub fn open_reporting(
        requested: &str,
        report: std::sync::mpsc::SyncSender<String>,
    ) -> Result<Self, String> {
        #[cfg(any(test, feature = "test-support"))]
        verify_audio_thread();
        let catalog = Self::configured_catalog()?;
        let stream = Self::open_stream(requested, report)?;
        Ok(Self {
            stream,
            catalog,
            voices: Vec::new(),
            ambient: None,
            error: None,
        })
    }

    fn configured_catalog() -> Result<SoundCatalog, String> {
        let manifest = std::env::var("OTERYN_SOUND_MANIFEST")
            .map_err(|_| tr!("sound manifest not configured"))?;
        let pin = std::env::var("OTERYN_SOUND_MANIFEST_SHA256")
            .map_err(|_| tr!("sound manifest SHA-256 not configured"))?;
        let dir =
            std::env::var("OTERYN_SOUND_DIR").map_err(|_| tr!("sound directory not configured"))?;
        SoundCatalog::open(Path::new(&dir), Path::new(&manifest), &pin)
    }

    fn open_stream(
        requested: &str,
        report: std::sync::mpsc::SyncSender<String>,
    ) -> Result<OutputStream, String> {
        pin_audio_host();
        let devices: Vec<_> = rodio::cpal::default_host()
            .output_devices()
            .map_err(|e| e.to_string())?
            .collect();
        let names = super::device::device_names(devices.iter().map(|device| device.name()));
        let callback = Self::device_error_callback(report);
        let open = |device| {
            OutputStreamBuilder::from_device(device).and_then(|builder| {
                builder
                    .with_error_callback(callback.clone())
                    .open_stream_or_fallback()
            })
        };
        match select_audio_device(requested, &names)? {
            None => OutputStreamBuilder::from_default_device()
                .and_then(|builder| builder.with_error_callback(callback.clone()).open_stream())
                .or_else(|error| devices.into_iter().find_map(|d| open(d).ok()).ok_or(error)),
            Some(index) => open(devices[index].clone()),
        }
        .map_err(|e| e.to_string())
    }

    /// Confirmed local sounds share the bounded voices and stop with the session. The original
    /// recording plays; a short tone stands in when the installed sounds lack it.
    pub fn play_ui(&mut self, settings: AudioSettings, cues: Vec<UiSound>) {
        self.voices.retain(|voice| !voice.sink.empty());
        for cue in cues {
            let channel = cue.channel();
            let gain = settings.channel_gain(PresentationSource::Global, channel);
            if gain == 0.0 {
                continue;
            }
            let recorded = match self.catalog.read(cue.recording(), variant()) {
                Ok(bytes) => bytes,
                Err(error) => {
                    self.error = Some(error);
                    None
                }
            }
            .and_then(|bytes| Decoder::try_from(Cursor::new(bytes)).ok());
            if self.voices.len() == 32 {
                self.voices.remove(0).sink.stop();
            }
            let sink = Sink::connect_new(self.stream.mixer());
            let scale = if let Some(source) = recorded {
                sink.append(source.take_duration(Duration::from_secs(30)));
                1.0
            } else {
                sink.append(
                    rodio::source::SineWave::new(cue.frequency())
                        .take_duration(Duration::from_millis(70)),
                );
                0.15
            };
            sink.set_volume(gain * scale);
            self.voices.push(Voice {
                source: PresentationSource::Global,
                channel,
                class: None,
                sink,
                scale,
            });
        }
    }

    /// Play the install's verified title override, or Oteryn's bundled entry score.
    pub fn title_player(
        requested: &str,
        report: std::sync::mpsc::SyncSender<String>,
    ) -> Result<impl FnMut(AudioSettings) + use<>, String> {
        let custom = if std::env::var_os("OTERYN_SOUND_MANIFEST").is_some() {
            Self::configured_catalog()?.read_title()?
        } else {
            None
        };
        let stream = Self::open_stream(requested, report)?;
        let sink = Sink::connect_new(stream.mixer());
        sink.set_volume(0.0);
        let scale = if let Some(bytes) = custom {
            let source = Decoder::try_from(Cursor::new(bytes)).map_err(|e| e.to_string())?;
            sink.append(source);
            1.0
        } else {
            let track = score::loop_buffer().map_err(|e| e.to_string())?;
            sink.append(rodio::source::from_iter(std::iter::repeat(track)));
            0.39
        };
        Ok(move |settings: AudioSettings| {
            let _keep_stream_alive = &stream;
            sink.set_volume(
                settings.channel_gain(PresentationSource::Global, SoundChannel::Music) * scale,
            );
        })
    }

    pub fn stop(&mut self) {
        if let Some((_, voice)) = self.ambient.take() {
            voice.stop();
        }
        for voice in self.voices.drain(..) {
            voice.sink.stop();
        }
    }

    pub fn status(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn update(&mut self, settings: AudioSettings, cues: Vec<SoundCue>) {
        update_voices(&mut self.voices, settings);
        if let Some((_, voice)) = &self.ambient {
            voice.set_volume(settings.ambient_gain());
        }
        // The last failure of the batch is reported; a batch that plays clears an earlier one.
        let mut batch = None;
        for cue in cues {
            if !cue.ambient
                && settings.classified_gain(
                    cue.source,
                    self.catalog.channel(cue.id),
                    self.catalog.battle_class(cue.id),
                ) == 0.0
            {
                continue;
            }
            let gain = if cue.ambient {
                settings.ambient_gain()
            } else {
                settings.classified_gain(
                    cue.source,
                    self.catalog.channel(cue.id),
                    self.catalog.battle_class(cue.id),
                )
            };
            let failure = self.play(cue, gain).err();
            let last: &mut Option<String> = batch.get_or_insert(None);
            if failure.is_some() {
                *last = failure;
            }
        }
        if let Some(error) = batch {
            self.error = error;
        }
    }

    fn play(&mut self, cue: SoundCue, gain: f32) -> Result<(), String> {
        if cue.ambient {
            if self.ambient.as_ref().is_some_and(|(id, _)| *id == cue.id) {
                return Ok(());
            }
            if let Some((_, voice)) = self.ambient.take() {
                voice.stop();
            }
            if cue.id == 0 {
                return Ok(());
            }
            let Some(bytes) = self.catalog.read_channel(cue.id, 0, true)? else {
                return Ok(());
            };
            let source = Decoder::try_from(Cursor::new(bytes)).map_err(|e| e.to_string())?;
            let voice = Sink::connect_new(self.stream.mixer());
            voice.set_volume(gain);
            voice.append(source.repeat_infinite());
            self.ambient = Some((cue.id, voice));
            return Ok(());
        }
        let Some(bytes) = self.catalog.read(cue.id, variant())? else {
            return Ok(());
        };
        let source = Decoder::try_from(Cursor::new(bytes)).map_err(|e| e.to_string())?;
        if self.voices.len() == 32 {
            self.voices.remove(0).sink.stop();
        }
        let voice = Sink::connect_new(self.stream.mixer());
        voice.set_volume(gain);
        // Numeric cues are one-shots. Bound voice lifetime even for malformed/stream assets.
        voice.append(rodio::source::ChannelVolume::new(
            source.take_duration(Duration::from_secs(30)),
            cue.place.ears().to_vec(),
        ));
        self.voices.push(Voice {
            source: cue.source,
            channel: self.catalog.channel(cue.id),
            class: self.catalog.battle_class(cue.id),
            sink: voice,
            scale: 1.0,
        });
        Ok(())
    }
}

/// cpal's WASAPI host keeps one process-wide device enumerator, created in the COM apartment of
/// the first thread that touches it and released when that thread exits. Creating it on a thread
/// that lives as long as the process keeps every later enumeration and stream open valid, whatever
/// thread (a Bevy task, a test) asks first.
#[cfg(windows)]
fn pin_audio_host() {
    static PINNED: std::sync::Mutex<bool> = std::sync::Mutex::new(false);
    pin_once(&PINNED, || {
        let (ready, wait) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("oteryn-audio-host".into())
            .spawn(move || {
                let _ = rodio::cpal::default_host().output_devices();
                let _ = ready.send(());
                loop {
                    std::thread::park();
                }
            })
            .is_ok()
            && wait.recv().is_ok()
    });
}

/// Runs `pin` until it succeeds once; a failed pin (the host thread could not be spawned)
/// leaves `pinned` unset, so a later call tries again.
#[cfg(any(windows, test, feature = "test-support"))]
fn pin_once(pinned: &std::sync::Mutex<bool>, pin: impl FnOnce() -> bool) {
    let mut pinned = pinned
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if !*pinned {
        *pinned = pin();
    }
}

#[cfg(not(windows))]
fn pin_audio_host() {}

/// Device names for the Sound page; saved missing devices remain explicit selections.
pub fn audio_device_names() -> Vec<String> {
    #[cfg(any(test, feature = "test-support"))]
    verify_audio_thread();
    pin_audio_host();
    rodio::cpal::default_host()
        .output_devices()
        .map(|devices| devices.filter_map(|device| device.name().ok()).collect())
        .unwrap_or_default()
}

#[cfg(any(test, feature = "test-support"))]
#[path = "output_tests.rs"]
mod tests;

#[cfg(any(test, feature = "test-support"))]
thread_local! { static TEST_FRAME: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
#[cfg(any(test, feature = "test-support"))]
fn verify_audio_thread() {
    assert!(
        !TEST_FRAME.get(),
        "blocking audio operation reached the frame thread"
    );
}
#[cfg(any(test, feature = "test-support"))]
pub fn check_audio_frame(frame: impl FnOnce()) {
    TEST_FRAME.set(true);
    frame();
    TEST_FRAME.set(false);
}
