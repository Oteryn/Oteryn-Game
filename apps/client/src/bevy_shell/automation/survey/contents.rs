//! Opens every toolbar window once more, reads it and presses its harmless buttons. Each press must
//! change something on the screen.
use super::{SETTLE, Screen, Shown, Sights, press_escape, sights::Shape, toolbar_button};
use crate::{
    automation::{
        rules::{BUTTONS, leave_caption, read_only_window},
        survey::{Finding, Verdict},
    },
    bevy_shell::{automation::Controls, owner::HostOwner},
    play::FeatureForm,
};
use bevy::{ecs::entity::EntityHashSet, prelude::*, ui_widgets::Activate};
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// How long a pressed button may take to show something.
const ANSWER: Duration = Duration::from_secs(2);
/// A message beside the change needs this long to appear.
const READ: Duration = Duration::from_millis(400);
/// The most time for the buttons of one window.
const BUDGET: Duration = Duration::from_secs(30);

/// What the window shows. The pages and the chosen tabs are in the texts and the faces.
#[derive(PartialEq, Eq)]
struct Look {
    texts: Vec<String>,
    faces: Vec<String>,
    windows: Vec<&'static str>,
    dialogs: usize,
}

enum Stage {
    Open,
    Opening {
        since: Instant,
    },
    Press,
    Pressed {
        since: Instant,
        label: String,
        again: bool,
        /// It sent a request. The answer may be what the window shows already.
        asked: Arc<AtomicBool>,
        before: Look,
    },
    /// Closes what the button opened over the window.
    Nested {
        since: Instant,
    },
    Closing {
        since: Instant,
        escaped: bool,
    },
    Done,
}

pub(super) struct Contents {
    windows: VecDeque<&'static str>,
    current: &'static str,
    stage: Stage,
    /// The screen before the window opened.
    base: Shown,
    texts: EntityHashSet,
    buttons: EntityHashSet,
    /// The windows and dialogs with the open window.
    opened: (Vec<&'static str>, usize),
    began: Option<Instant>,
    /// The captions left to press. `true`: the button was silent once; a chosen tab is silent until
    /// another one is pressed.
    left: VecDeque<(String, bool)>,
    /// The captions that were seen, so that each is pressed once.
    seen: Vec<String>,
    worked: usize,
    skipped: Vec<String>,
    faults: Vec<String>,
    findings: Vec<Finding>,
}

fn look(screen: &Screen<'_, '_>, sights: &Sights<'_, '_>, contents: &Contents) -> Look {
    let shown = screen.shown();
    Look {
        texts: sights.texts(screen, &contents.texts),
        faces: sights.faces(screen, &contents.buttons),
        windows: shown.windows,
        dialogs: shown.dialogs,
    }
}

/// Whether an open form or the Team Finder waits for an answer.
fn waits_for_server(owner: &HostOwner) -> bool {
    let Some(play) = &owner.play else {
        return false;
    };
    let discovery = play.link.discovery_panel();
    discovery.teams.open && (discovery.teams.pending.is_some() || discovery.leader.pending)
        || FeatureForm::all().iter().any(|form| {
            let view = play.link.feature_form_view(*form);
            view.open && view.pending
        })
}

impl Contents {
    pub(super) fn new(windows: &[&'static str]) -> Self {
        Self {
            windows: windows.iter().copied().collect(),
            current: "",
            stage: Stage::Open,
            base: Shown::default(),
            texts: EntityHashSet::default(),
            buttons: EntityHashSet::default(),
            opened: Default::default(),
            began: None,
            left: VecDeque::new(),
            seen: Vec::new(),
            worked: 0,
            skipped: Vec::new(),
            faults: Vec::new(),
            findings: Vec::new(),
        }
    }

    fn found(&mut self, result: Verdict, detail: impl Into<String>) {
        let check = format!("windows_content:{}", self.current);
        self.findings.push(Finding::new(check, result, detail));
    }

    /// Goes on with the windows; `true` when all of them are over.
    pub(super) fn advance(
        &mut self,
        now: Instant,
        owner: &mut HostOwner,
        controls: &mut Controls<'_, '_>,
        commands: &mut Commands<'_, '_>,
    ) -> bool {
        match std::mem::replace(&mut self.stage, Stage::Done) {
            Stage::Open => self.open(now, controls, commands),
            Stage::Opening { since } if now.duration_since(since) < SETTLE => {
                self.stage = Stage::Opening { since };
            }
            Stage::Opening { .. } => self.read(now, controls, commands),
            Stage::Press => self.press(now, controls, commands),
            Stage::Pressed {
                since,
                label,
                again,
                asked,
                before,
            } => {
                let after = look(&controls.screen, &controls.sights, self);
                let waited = now.duration_since(since);
                let waiting = waits_for_server(owner);
                asked.fetch_or(waiting, Ordering::Relaxed);
                let silent = after == before && !asked.load(Ordering::Relaxed);
                if waited < READ || (silent || waiting) && waited < ANSWER {
                    self.stage = Stage::Pressed {
                        since,
                        label,
                        again,
                        asked,
                        before,
                    };
                    return false;
                }
                self.judge(label, again, silent);
                let over =
                    after.dialogs > self.opened.1 || after.windows.len() > self.opened.0.len();
                self.stage = if over {
                    press_escape(owner, controls);
                    Stage::Nested { since: now }
                } else {
                    Stage::Press
                };
            }
            Stage::Nested { since } if now.duration_since(since) < SETTLE => {
                self.stage = Stage::Nested { since };
            }
            Stage::Nested { .. } => self.stage = Stage::Press,
            Stage::Closing { since, escaped } => {
                if now.duration_since(since) < SETTLE {
                    self.stage = Stage::Closing { since, escaped };
                } else if !escaped && !controls.screen.shown().same_windows(&self.base) {
                    press_escape(owner, controls);
                    self.stage = Stage::Closing {
                        since: now,
                        escaped: true,
                    };
                } else {
                    self.stage = Stage::Open;
                }
            }
            Stage::Done => {}
        }
        matches!(self.stage, Stage::Done)
    }

    fn open(&mut self, now: Instant, controls: &Controls<'_, '_>, commands: &mut Commands<'_, '_>) {
        let Some(window) = self.windows.pop_front() else {
            return;
        };
        self.current = window;
        let Some(entity) = toolbar_button(window, controls) else {
            self.found(Verdict::NotTested, "its button is covered or missing");
            self.stage = Stage::Open;
            return;
        };
        self.base = controls.screen.shown();
        self.texts = controls.sights.drawn_texts(&controls.screen);
        self.buttons = controls.sights.drawn_buttons(&controls.screen);
        self.left.clear();
        self.seen.clear();
        self.skipped.clear();
        self.faults.clear();
        self.worked = 0;
        commands.trigger(Activate { entity });
        self.stage = Stage::Opening { since: now };
    }

    fn read(&mut self, now: Instant, controls: &Controls<'_, '_>, commands: &mut Commands<'_, '_>) {
        let shown = look(&controls.screen, &controls.sights, self);
        if shown.texts.is_empty() {
            let opened =
                shown.windows.len() > self.base.windows.len() || shown.dialogs > self.base.dialogs;
            if opened {
                self.found(Verdict::Broken, "it opened without any text");
            } else {
                self.found(Verdict::NotTested, "it was open already, or did not open");
            }
            // A panel that was open is closed now, so the second press opens it again.
            let changed = controls.screen.shown().change(&self.base).is_some();
            self.shut(now, changed, controls, commands);
            return;
        }
        if let Some(why) = read_only_window(self.current) {
            self.found(
                Verdict::Works,
                format!("{} texts; no button pressed: {why}", shown.texts.len()),
            );
            self.shut(now, true, controls, commands);
            return;
        }
        self.opened = (shown.windows, shown.dialogs);
        self.began = Some(now);
        self.collect(controls);
        self.stage = Stage::Press;
    }

    /// Adds the buttons that the window shows now. Another page may have others.
    fn collect(&mut self, controls: &Controls<'_, '_>) -> Vec<Shape> {
        let buttons = controls.sights.buttons(&controls.screen, &self.buttons);
        for Shape { label, .. } in &buttons {
            if self.seen.contains(label) {
                continue;
            }
            self.seen.push(label.clone());
            match leave_caption(label) {
                Some(_) => self.skipped.push(label.clone()),
                None if self.seen.len() - self.skipped.len() <= BUTTONS => {
                    self.left.push_back((label.clone(), false));
                }
                None => {}
            }
        }
        buttons
    }

    fn press(
        &mut self,
        now: Instant,
        controls: &Controls<'_, '_>,
        commands: &mut Commands<'_, '_>,
    ) {
        let before = look(&controls.screen, &controls.sights, self);
        let buttons = self.collect(controls);
        let late = self
            .began
            .is_some_and(|began| now.duration_since(began) >= BUDGET);
        if before.texts.is_empty() || late || self.left.is_empty() {
            self.report(late || before.texts.is_empty());
            self.shut(now, !before.texts.is_empty(), controls, commands);
            return;
        }
        self.stage = Stage::Press;
        let Some((label, again)) = self.left.pop_front() else {
            return;
        };
        let button = buttons
            .iter()
            .find(|button| button.label == label)
            .map(|button| button.entity)
            .filter(|entity| controls.guard.allows(*entity));
        let Some(entity) = button else {
            // The button went away with its page. A silent first press stays unexplained.
            if again {
                self.skipped.push(label);
            }
            return;
        };
        commands.trigger(Activate { entity });
        // A fast server answers before the next frame.
        let asked = Arc::new(AtomicBool::new(false));
        let sent = Arc::clone(&asked);
        commands.queue(move |world: &mut World| {
            let owner = world.get_non_send::<HostOwner>();
            let waiting = owner.is_some_and(waits_for_server);
            sent.fetch_or(waiting, Ordering::Relaxed);
        });
        self.stage = Stage::Pressed {
            since: now,
            label,
            again,
            asked,
            before,
        };
    }

    fn judge(&mut self, label: String, again: bool, silent: bool) {
        if !silent {
            self.worked += 1;
        } else if again {
            self.faults.push(label);
        } else {
            self.left.push_back((label, true));
        }
    }

    fn report(&mut self, early: bool) {
        for label in std::mem::take(&mut self.faults) {
            self.found(
                Verdict::Broken,
                format!("the button {label:?} changes nothing and says nothing"),
            );
        }
        if early && !self.left.is_empty() {
            let left = self
                .left
                .drain(..)
                .map(|(label, _)| label)
                .collect::<Vec<_>>();
            self.found(
                Verdict::NotTested,
                format!("no time left, or a button closed the window: {left:?}"),
            );
        }
        let detail = format!(
            "{} buttons answered; not pressed: {:?}",
            self.worked, self.skipped
        );
        self.found(Verdict::Works, detail);
    }

    /// Presses the toolbar button once more, if the window is still there.
    fn shut(
        &mut self,
        now: Instant,
        press: bool,
        controls: &Controls<'_, '_>,
        commands: &mut Commands<'_, '_>,
    ) {
        if press && let Some(entity) = toolbar_button(self.current, controls) {
            commands.trigger(Activate { entity });
        }
        self.stage = Stage::Closing {
            since: now,
            escaped: false,
        };
    }

    /// Every window with its result.
    pub(super) fn finish(mut self) -> Vec<Finding> {
        if !matches!(
            self.stage,
            Stage::Open | Stage::Closing { .. } | Stage::Done
        ) {
            self.found(Verdict::NotTested, "no time left for its buttons");
        }
        while let Some(window) = self.windows.pop_front() {
            self.current = window;
            self.found(Verdict::NotTested, "no time left");
        }
        self.findings
    }
}

#[cfg(test)]
mod tests;
