//! Readbacks are scoped to the current play session and share the ordered screenshot writer.
use super::*;
use crate::play::screenshot::{CaptureAction, PvpHitFrames, ScreenshotBatch, SituationCapture};
use std::time::Instant;

#[derive(Default)]
pub(in crate::bevy_shell) struct State {
    generation: Option<u64>,
}

pub(super) struct Completed {
    generation: u64,
    game_only: bool,
    readback_epoch: u64,
    activity: Option<u64>,
    at: Instant,
    result: AutomaticResult,
    manual: bool,
}

enum AutomaticResult {
    Buffered(io::Result<Pixels>),
    Saved(io::Result<Vec<PathBuf>>, ScreenshotBatch, bool),
    HitFrame(io::Result<Pixels>, PvpHitFrames),
    Situation(u64, io::Result<PathBuf>),
}

enum Readback {
    Buffer,
    Save(ScreenshotBatch, bool),
    HitFrame(PvpHitFrames),
    Situation(SituationCapture),
}

impl Completed {
    pub(super) fn apply(self, owner: &mut HostOwner) {
        let same_activity = activity(owner) == self.activity;
        let current =
            current(owner, self.generation, self.game_only, self.readback_epoch) && same_activity;
        let committed_situation =
            same_activity && matches!(&self.result, AutomaticResult::Situation(..));
        if owner.generation() != self.generation
            || (!self.manual && !current && !committed_situation)
        {
            return;
        }
        match self.result {
            AutomaticResult::Buffered(Ok(frame)) => {
                owner.settings.buffer_screenshot(self.at, frame)
            }
            AutomaticResult::HitFrame(Ok(frame), hits) => {
                owner.settings.buffer_pvp_hit_frames(self.at, hits, frame)
            }
            AutomaticResult::Situation(id, Ok(_)) => {
                owner.settings.complete_pvp_situation(id);
                owner.status = "Saved 1 screenshot(s)".into();
            }
            AutomaticResult::Saved(Ok(paths), _, _) => {
                owner.status = format!("Saved {} screenshot(s)", paths.len())
            }
            AutomaticResult::Saved(Err(error), batch, consumed) => {
                if current && consumed {
                    owner.settings.restore_screenshot_batch(batch);
                }
                owner.status = format!("Screenshot failed: {error}");
            }
            AutomaticResult::Buffered(Err(error))
            | AutomaticResult::HitFrame(Err(error), _)
            | AutomaticResult::Situation(_, Err(error)) => {
                owner.status = format!("Screenshot failed: {error}");
            }
        }
    }
}

fn activity(owner: &HostOwner) -> Option<u64> {
    owner
        .play
        .as_ref()
        .map(|play| play.link.activity_generation())
}

fn current(owner: &HostOwner, generation: u64, game_only: bool, readback_epoch: u64) -> bool {
    owner.generation() == generation
        && owner.settings.screenshot_readback_epoch() == readback_epoch
        && owner.play.is_some()
        && owner.settings.preferences.screenshots.effective().game_only == game_only
}

fn prepare(owner: &mut HostOwner, at: Instant) -> CaptureAction {
    owner
        .settings
        .prepare_screenshots(at, owner.play.as_ref().map(|play| &play.link))
}

#[allow(
    clippy::too_many_arguments,
    reason = "Shares the frame readback with the F12 consumer"
)]
pub(in crate::bevy_shell) fn observe(
    commands: &mut Commands,
    owner: &mut HostOwner,
    viewport: WorldViewport,
    state: &mut State,
    occupied: bool,
    clock: &Time<Real>,
    writes: &mut Writes,
    manual: Option<&PlayerCapture>,
) -> Option<Entity> {
    let generation = owner.play.as_ref().map(|_| owner.generation());
    if state.generation != generation {
        owner.settings.reset_screenshot_session();
        state.generation = generation;
    }
    let generation = generation?;
    let at = clock.last_update().unwrap_or(clock.startup());
    let automatic = prepare(owner, at);
    let action = if manual.is_some() {
        CaptureAction::Save
    } else {
        automatic
    };
    if matches!(action, CaptureAction::Idle) || writes.automatic || writes.is_full() || occupied {
        return None;
    }
    let game_only = owner.settings.preferences.screenshots.effective().game_only;
    let captured_activity = activity(owner);
    let readback_epoch = owner.settings.screenshot_readback_epoch();
    let completed = move |at, result, manual| {
        Completion::Automatic(Completed {
            generation,
            game_only,
            activity: captured_activity,
            readback_epoch,
            at,
            result,
            manual,
        })
    };
    if matches!(action, CaptureAction::PvpSituation)
        && let Some((id, pixels, directory)) = owner
            .settings
            .pvp_situation_capture()
            .and_then(SituationCapture::into_cached)
    {
        writes.automatic = true;
        writes.queued.push_back(Box::new(move || {
            completed(
                at,
                AutomaticResult::Situation(id, pixels.save(&directory)),
                false,
            )
        }));
        return None;
    }
    let triggers = owner.settings.pending_screenshot_triggers();
    let crop = game_only.then_some(viewport);
    let directory = manual.map(|request| request.directory.clone());
    let mut hit_frames = if matches!(action, CaptureAction::PvpHitFrame) {
        owner.settings.take_pvp_hit_frames()
    } else {
        Vec::new()
    };
    let situation_id = if matches!(action, CaptureAction::PvpSituation) {
        owner
            .settings
            .pvp_situation_capture()
            .map(|capture| capture.id)
    } else {
        None
    };
    if directory.is_some() {
        owner.status = "Capturing screenshot…".into();
    }
    let entity = commands
        .spawn(Screenshot::primary_window())
        .observe(
            move |event: On<ScreenshotCaptured>,
                  mut owner: NonSendMut<HostOwner>,
                  mut writes: NonSendMut<Writes>,
                  clock: Res<Time<Real>>| {
                if owner.generation() != generation || activity(&owner) != captured_activity {
                    return;
                }
                let manual = directory.is_some();
                let same_crop = current(&owner, generation, game_only, readback_epoch);
                if writes.is_full() {
                    if manual {
                        owner.status = "Screenshot failed: write queue is full".into();
                    }
                    return;
                }
                let current_triggers = owner.settings.pending_screenshot_triggers();
                if !manual
                    && (!same_crop
                        || (matches!(action, CaptureAction::Save)
                            && !triggers.into_iter().zip(current_triggers).any(
                                |(original, current)| original.is_some() && original == current,
                            )
                            && !owner.settings.manual_capture_requested()))
                {
                    return;
                }
                let at = clock.last_update().unwrap_or(clock.startup());
                let readback = match action {
                    CaptureAction::Idle => return,
                    CaptureAction::Buffer => Readback::Buffer,
                    CaptureAction::PvpHitFrame => {
                        Readback::HitFrame(std::mem::take(&mut hit_frames))
                    }
                    CaptureAction::PvpSituation => {
                        let Some(capture) = owner
                            .settings
                            .pvp_situation_capture()
                            .filter(|capture| Some(capture.id) == situation_id)
                        else {
                            return;
                        };
                        Readback::Situation(capture)
                    }
                    CaptureAction::Save => {
                        if let Some(directory) = &directory {
                            if !same_crop {
                                let image = event.image.clone();
                                let directory = directory.clone();
                                writes.push(Box::new(move || {
                                    Completion::Manual(generation, save(image, &directory, crop))
                                }));
                                return;
                            }
                            let (batch, consumed) = owner
                                .settings
                                .manual_screenshot_batch(at, directory.clone());
                            Readback::Save(batch, consumed)
                        } else {
                            let pvp = triggers[3].is_some() && triggers[3] == current_triggers[3];
                            Readback::Save(owner.settings.submit_screenshot(at, pvp), true)
                        }
                    }
                };
                let image = event.image.clone();
                writes.automatic = true;
                writes.queued.push_back(Box::new(move || {
                    let result = match readback {
                        Readback::Save(batch, consumed) => AutomaticResult::Saved(
                            pixels(image, crop).and_then(|pixels| batch.save(&pixels)),
                            batch,
                            consumed,
                        ),
                        Readback::Buffer => AutomaticResult::Buffered(pixels(image, crop)),
                        Readback::HitFrame(hits) => {
                            AutomaticResult::HitFrame(pixels(image, crop), hits)
                        }
                        Readback::Situation(capture) => AutomaticResult::Situation(
                            capture.id,
                            capture.save(|| pixels(image, crop)),
                        ),
                    };
                    completed(at, result, manual)
                }));
            },
        )
        .id();
    Some(entity)
}

#[cfg(test)]
#[path = "automatic/pvp_test.rs"]
pub(super) mod pvp_test;
