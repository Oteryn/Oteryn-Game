//! Presses the key of every action as the player has it set and expects something to happen: a
//! window, a step, a message, another setting. Then it puts everything back. A key goes the way
//! of the real keyboard from the first decision of the client on; only the window system itself
//! is left out.
use super::{
    SETTLE, Shown, press_escape,
    probes::{Eyes, Probes},
};
use crate::{
    automation::{
        probe::Evidence,
        rules::{leave_shortcut, may_be_silent},
        survey::{Finding, Verdict},
    },
    bevy_shell::{automation::Controls, input::route_keyboard, owner::HostOwner},
    play::{
        feature_local_reference_preferences::settings::{ReferencePreferences, parse_action_chord},
        preference_bindings,
    },
};
use oteryn_client_ui::chat::{ComposerMode, ConsoleTab};
use oteryn_input_actions::{ButtonState, NormalizedInputEvent};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// How long a key may take to show something.
const ANSWER: Duration = Duration::from_secs(2);
/// How often Escape may close what the second press of the key left open.
const ESCAPES: usize = 3;

/// The client as it was before a key.
struct Before {
    evidence: Evidence,
    shown: Shown,
    chat: (bool, ConsoleTab, ComposerMode),
    preferences: ReferencePreferences,
    /// The sound keys change these first.
    playing: ReferencePreferences,
}

enum Stage {
    Next,
    Pressed {
        since: Instant,
        before: Box<Before>,
    },
    /// The key showed `change`; what it opened has to go away again.
    Back {
        since: Instant,
        before: Box<Before>,
        change: String,
        escapes: usize,
    },
}

pub(super) struct Shortcuts {
    left: VecDeque<(String, String)>,
    current: (String, String),
    stage: Stage,
    planned: bool,
    findings: Vec<Finding>,
}

impl Default for Shortcuts {
    fn default() -> Self {
        Self {
            left: VecDeque::new(),
            current: Default::default(),
            stage: Stage::Next,
            planned: false,
            findings: Vec::new(),
        }
    }
}

/// Every action that has a key now, with that key; one with two keys comes twice.
fn keys(preferences: &ReferencePreferences) -> VecDeque<(String, String)> {
    preference_bindings()
        .unwrap_or_default()
        .iter()
        .flat_map(|row| {
            let second = preferences.binding_secondary(row);
            std::iter::once(preferences.binding_chord(row))
                .chain(second)
                .map(|chord| (row.id.to_owned(), chord.to_owned()))
        })
        .filter(|(_, chord)| !chord.is_empty())
        .collect()
}

/// Presses and releases the key. `false`: the keyboard has no such key.
fn press(chord: &str, owner: &mut HostOwner, controls: &Controls<'_, '_>) -> bool {
    let Some((code, modifiers)) = parse_action_chord(chord) else {
        return false;
    };
    for state in [ButtonState::Pressed, ButtonState::Released] {
        let event = NormalizedInputEvent::Key {
            code,
            state,
            modifiers,
            repeat: false,
        };
        route_keyboard(owner, event, controls.guard.locks_input(), None);
    }
    true
}

fn read(
    since: Instant,
    owner: &HostOwner,
    controls: &Controls<'_, '_>,
    probes: &Probes,
) -> Option<Before> {
    let play = owner.play.as_ref()?;
    let eyes = Eyes {
        play,
        screen: &controls.screen,
        sights: &controls.sights,
    };
    let chat = play.link.chat_panel();
    Some(Before {
        evidence: probes.evidence(since, eyes, None),
        shown: controls.screen.shown(),
        chat: (chat.open, chat.console.tab, chat.console.mode),
        preferences: owner.settings.preferences.clone(),
        playing: play.view.preferences().clone(),
    })
}

/// What the key did, as the player can see or hear it.
fn change(before: &Before, after: &Before, told: &[String]) -> Option<String> {
    after
        .shown
        .change(&before.shown)
        .or_else(|| before.evidence.change(&after.evidence, true))
        .or_else(|| {
            (before.chat != after.chat).then(|| format!("the chat is now {:?}", after.chat))
        })
        .or_else(|| {
            (before.preferences != after.preferences || before.playing != after.playing)
                .then(|| "a setting changed".to_owned())
        })
        .or_else(|| {
            let said = before.evidence.answer(&after.evidence, told);
            (!said.is_empty()).then(|| format!("said {}", said.join(" / ")))
        })
}

/// Gives the chat and the settings back as they were.
fn restore(before: &Before, owner: &mut HostOwner) {
    let changed = owner.settings.preferences != before.preferences;
    if changed {
        owner.settings.apply(before.preferences.clone());
    }
    if let Some(play) = owner.play.as_mut() {
        if *play.view.preferences() != before.playing
            && play.view.set_preferences(before.playing.clone()).is_err()
        {
            bevy::log::warn!("the settings before the key are refused");
        }
        let chat = play.link.chat_panel().console;
        if chat.tab != before.chat.1 {
            play.link.chat_console_tab(before.chat.1);
        }
        if chat.mode != before.chat.2 {
            play.link.chat_set_mode(before.chat.2);
        }
    }
}

impl Shortcuts {
    fn found(&mut self, result: Verdict, detail: impl Into<String>) {
        let (id, chord) = &self.current;
        let check = format!("shortcut:{id}");
        let detail = format!("{chord}: {}", detail.into());
        self.findings.push(Finding::new(check, result, detail));
        self.stage = Stage::Next;
    }

    /// Goes on with the keys; `true` when all of them are over.
    pub(super) fn advance(
        &mut self,
        now: Instant,
        owner: &mut HostOwner,
        controls: &mut Controls<'_, '_>,
        probes: &Probes,
    ) -> bool {
        if !self.planned {
            self.planned = true;
            self.left = keys(&owner.settings.preferences);
        }
        match std::mem::replace(&mut self.stage, Stage::Next) {
            Stage::Next => {
                let Some(next) = self.left.pop_front() else {
                    return true;
                };
                self.current = next;
                self.press(now, owner, controls, probes);
            }
            Stage::Pressed { since, before } => {
                let Some(after) = read(since, owner, controls, probes) else {
                    return false;
                };
                let told = (owner.play.as_ref())
                    .map(|play| probes.told(play, &before.evidence, &after.evidence));
                let change = change(&before, &after, &told.unwrap_or_default());
                if let Some(change) = change {
                    // The window gets its time before the key closes it again.
                    if now.duration_since(since) < SETTLE {
                        self.stage = Stage::Pressed { since, before };
                        return false;
                    }
                    if !after.shown.same_windows(&before.shown) {
                        press(&self.current.1, owner, controls);
                    }
                    self.stage = Stage::Back {
                        since: now,
                        before,
                        change,
                        escapes: 0,
                    };
                } else if now.duration_since(since) < ANSWER {
                    self.stage = Stage::Pressed { since, before };
                } else if let Some(why) = may_be_silent(&self.current.0) {
                    self.found(Verdict::NotTested, why);
                } else {
                    self.found(Verdict::Broken, "nothing happened");
                }
            }
            Stage::Back {
                since,
                before,
                change,
                escapes,
            } => {
                if now.duration_since(since) < SETTLE {
                    self.stage = Stage::Back {
                        since,
                        before,
                        change,
                        escapes,
                    };
                    return false;
                }
                if controls.screen.shown().same_windows(&before.shown) {
                    restore(&before, owner);
                    self.found(Verdict::Works, change);
                } else if escapes < ESCAPES {
                    press_escape(controls);
                    self.stage = Stage::Back {
                        since: now,
                        before,
                        change,
                        escapes: escapes + 1,
                    };
                } else {
                    restore(&before, owner);
                    self.found(Verdict::Broken, format!("{change}, and it stays"));
                }
            }
        }
        false
    }

    fn press(
        &mut self,
        now: Instant,
        owner: &mut HostOwner,
        controls: &Controls<'_, '_>,
        probes: &Probes,
    ) {
        let slot = self
            .current
            .0
            .strip_prefix("local-spell-action-bar-spell-")
            .and_then(|slot| slot.parse::<usize>().ok()?.checked_sub(1));
        let Some(play) = owner.play.as_ref() else {
            return;
        };
        let leave = leave_shortcut(&self.current.0)
            .or_else(|| slot.and_then(|slot| probes.leave_slot(slot, play)));
        if let Some(why) = leave {
            self.found(Verdict::NotTested, why);
            return;
        }
        let Some(before) = read(now, owner, controls, probes) else {
            return;
        };
        if press(&self.current.1, owner, controls) {
            self.stage = Stage::Pressed {
                since: now,
                before: Box::new(before),
            };
        } else {
            self.found(Verdict::NotTested, "it is no key of the keyboard");
        }
    }

    /// A key has something open or changed that is not back yet.
    pub(super) fn restoring(&self) -> bool {
        !matches!(self.stage, Stage::Next)
    }

    pub(super) fn finish(mut self) -> Vec<Finding> {
        if !matches!(self.stage, Stage::Next) {
            self.found(Verdict::NotTested, "no time left");
        }
        while let Some(next) = self.left.pop_front() {
            self.current = next;
            self.found(Verdict::NotTested, "no time left");
        }
        if !self.planned {
            let why = "no time left";
            self.findings
                .push(Finding::new("shortcut", Verdict::NotTested, why));
        }
        self.findings
    }
}

#[cfg(test)]
#[path = "shortcuts/tests.rs"]
mod tests;
