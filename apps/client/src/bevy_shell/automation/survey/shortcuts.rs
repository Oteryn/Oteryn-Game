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
    bevy_shell::{
        automation::Controls,
        game_ui::hud_panes::{TitleButton, Widget},
        input::route_keyboard,
        owner::HostOwner,
    },
    play::{
        UtilityAction,
        feature_local_reference_preferences::settings::{ReferencePreferences, parse_action_chord},
        preference_bindings,
    },
};
use bevy::{prelude::*, ui_widgets::Activate};
use oteryn_client_ui::chat::{ComposerMode, ConsoleTab};
use oteryn_input_actions::{ButtonState, Modifier, Modifiers, NormalizedInputEvent};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// How long a key may take to show something.
const ANSWER: Duration = Duration::from_secs(2);
/// How often Escape may close what the second press of the key left open.
const ESCAPES: usize = 3;
/// The one window of all the generic forms. A key whose form is open behind another one shows
/// nothing new, so the forms close before the next key.
const FORM: &str = "feature_form";
/// How often in all Escape may close such a form.
const FORMS: usize = 12;

/// The client as it was before a key.
struct Before {
    evidence: Evidence,
    shown: Shown,
    chat: (bool, ConsoleTab, ComposerMode),
    /// The server messages are in the chat, and the containers are in the order of the player.
    modes: [bool; 2],
    preferences: ReferencePreferences,
    /// The sound keys change these first.
    playing: ReferencePreferences,
}

enum Stage {
    Next,
    /// Escape closes a form that was open before the key.
    Clearing {
        since: Instant,
    },
    Pressed {
        since: Instant,
        before: Box<Before>,
    },
    /// The key showed `change`; what it opened has to go away again.
    Back {
        since: Instant,
        before: Box<Before>,
        pressed: Box<Before>,
        change: String,
        escapes: usize,
    },
}

pub(super) struct Shortcuts {
    left: VecDeque<(String, String)>,
    current: (String, String),
    stage: Stage,
    planned: bool,
    /// How often Escape closed a form before a key.
    forms: usize,
    /// How the chat was before a key that it would take as a letter.
    chat: Option<ComposerMode>,
    findings: Vec<Finding>,
}

impl Default for Shortcuts {
    fn default() -> Self {
        Self {
            left: VecDeque::new(),
            current: Default::default(),
            stage: Stage::Next,
            planned: false,
            forms: 0,
            chat: None,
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

/// With the chat off the letters W, A, S and D walk, and with Ctrl they turn the character
/// before any window sees the key, as in the reference client.
fn turns(chord: &str, preferences: &ReferencePreferences) -> bool {
    parse_action_chord(chord).is_some_and(|(code, modifiers)| {
        preferences.rotation_modifier == "CTRL"
            && modifiers == Modifiers::one(Modifier::Control)
            && matches!(code.get(), 4 | 7 | 22 | 26)
            && !preferences.chosen_chord(code, modifiers, false)
    })
}

/// Whether the chat writes this key as a letter while it is on, and the key acts without it.
fn written(chord: &str, preferences: &ReferencePreferences) -> bool {
    parse_action_chord(chord).is_some_and(|(code, modifiers)| {
        !preferences.chosen_chord(code, modifiers, true)
            && preferences.chosen_chord(code, modifiers, false)
    })
}

/// Why this key does nothing while its panel is open: it only opens it.
fn open_already(id: &str, shown: &Shown) -> Option<&'static str> {
    let (panel, why) = match id {
        "0258-vip-presence-open" => (
            Widget::Vip,
            "the VIP list is open, and its key leaves an open one alone",
        ),
        "0279-skill-progress-open" => (
            Widget::Skills,
            "the skills are open, and this key leaves them open",
        ),
        _ => return None,
    };
    shown.windows.contains(&panel.window_id()).then_some(why)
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
        modes: [
            chat.console.show_server_messages,
            play.link.container_manual_sort_active(),
        ],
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
            (before.modes[0] != after.modes[0])
                .then(|| format!("server messages in the chat: {}", after.modes[0]))
        })
        .or_else(|| {
            (before.modes[1] != after.modes[1])
                .then(|| format!("manual order of the containers: {}", after.modes[1]))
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
        if chat.show_server_messages != before.modes[0] {
            play.link
                .utility_action(UtilityAction::ToggleServerMessages);
        }
        if play.link.container_manual_sort_active() != before.modes[1] {
            play.link.toggle_container_manual_sort();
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
        commands: &mut Commands<'_, '_>,
        probes: &Probes,
    ) -> bool {
        if !self.planned {
            self.planned = true;
            self.left = keys(&owner.settings.preferences);
        }
        match std::mem::replace(&mut self.stage, Stage::Next) {
            Stage::Clearing { since } => {
                if now.duration_since(since) < SETTLE {
                    self.stage = Stage::Clearing { since };
                }
            }
            Stage::Next => {
                if let Some(mode) = self.chat.take()
                    && let Some(play) = owner.play.as_ref()
                {
                    play.link.chat_set_mode(mode);
                }
                if !self.left.is_empty()
                    && self.forms < FORMS
                    && controls.screen.shown().windows.contains(&FORM)
                {
                    press_escape(owner, controls);
                    self.forms += 1;
                    self.stage = Stage::Clearing { since: now };
                    return false;
                }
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
                        pressed: Box::new(after),
                        change,
                        escapes: 0,
                    };
                } else if now.duration_since(since) < ANSWER {
                    self.stage = Stage::Pressed { since, before };
                } else if let Some(why) = may_be_silent(&self.current.0)
                    .or_else(|| open_already(&self.current.0, &before.shown))
                {
                    self.found(Verdict::NotTested, why);
                } else {
                    self.found(Verdict::Broken, "nothing happened");
                }
            }
            Stage::Back {
                since,
                before,
                pressed,
                mut change,
                escapes,
            } => {
                if now.duration_since(since) < SETTLE {
                    self.stage = Stage::Back {
                        since,
                        before,
                        pressed,
                        change,
                        escapes,
                    };
                    return false;
                }
                let left = (controls.screen.shown()).left(&before.shown, &pressed.shown);
                if left.is_none() {
                    restore(&before, owner);
                    self.found(Verdict::Works, change);
                } else if escapes < ESCAPES {
                    // Escape closes no panel at the side. Its own button does when the key only
                    // opens it.
                    let opened = controls.titles.iter().filter(|(_, button)| {
                        matches!(button, TitleButton::Close(widget)
                            if pressed.shown.opened(&before.shown, widget.window_id()))
                    });
                    let close = controls.available(opened.map(|(entity, _)| entity));
                    if let Some(entity) = close {
                        commands.trigger(Activate { entity });
                        change.push_str(", and its close button closed it");
                    } else {
                        press_escape(owner, controls);
                    }
                    self.stage = Stage::Back {
                        since: now,
                        before,
                        pressed,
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
        let chat = play.link.chat_panel();
        if chat.selected
            && !chat.console.can_send()
            && turns(&self.current.1, &owner.settings.preferences)
        {
            self.found(
                Verdict::NotTested,
                "with the chat off this key turns the character",
            );
            return;
        }
        if chat.console.can_send() && written(&self.current.1, &owner.settings.preferences) {
            self.chat = Some(chat.console.mode);
            play.link.chat_set_mode(ComposerMode::Off);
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
        if matches!(self.stage, Stage::Pressed { .. } | Stage::Back { .. }) {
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
