//! The `survey` step: opens and closes every toolbar window, attacks the nearest monster, speaks,
//! casts, moves an item, trades with an NPC, uses what is around and carried, presses the action
//! bar, the buttons of the windows and every shortcut, and watches the actors and the screen. Then it says for
//! each check whether it works. Buttons are activated like in the other steps, so a check does not
//! prove that the mouse reaches the button.
use super::{Controls, HostOwner};
use crate::{
    automation::survey::{Finding, Motion, Verdict, distance, health, nearest_monster},
    bevy_shell::{
        input::{belongs_to_window, route_keyboard},
        ui::toolbar::grid::ControlButton,
    },
};
use bevy::{
    input::{
        ButtonState,
        keyboard::{Key, KeyCode, KeyboardInput},
    },
    prelude::*,
    ui_widgets::Activate,
};
use oteryn_input_actions::{KeyCode as PhysicalKey, Modifiers, NormalizedInputEvent};
use oteryn_session::EntityRef;
use std::time::{Duration, Instant};

mod contents;
mod deeds;
#[cfg(test)]
mod escape_tests;
mod probes;
mod screen;
mod shortcuts;
mod sights;
pub(super) use screen::Screen;
use screen::{Shown, id};
pub(super) use sights::Sights;

/// How long a window gets to appear or to go away.
pub(super) const SETTLE: Duration = Duration::from_millis(1_500);
/// How long the server gets to confirm an attack.
const TARGET: Duration = Duration::from_secs(5);
/// How long an attacked monster next to the character may stay unhurt.
const HURT: Duration = Duration::from_secs(15);
/// How long the character may take to get next to the attacked monster.
const REACH: Duration = Duration::from_secs(30);
/// How long the actors around are deeds_over after the last check, and how long the survey waits
/// for a monster when there was none.
const WATCH: Duration = Duration::from_secs(20);

enum Stage {
    Press,
    /// Something covers the next button: Escape gets one chance to close it.
    Covered {
        since: Instant,
    },
    Opening {
        since: Instant,
    },
    Closing {
        since: Instant,
        escaped: bool,
    },
    Attack {
        since: Instant,
        target: EntityRef,
    },
    Fight {
        since: Instant,
        target: EntityRef,
        adjacent: Option<Instant>,
        health: Option<u8>,
    },
    Deeds,
    Probes,
    Contents,
    Shortcuts,
    Watch {
        since: Instant,
    },
    Done,
}

impl Stage {
    /// What the survey did when the screen showed a fault.
    const fn name(&self) -> &'static str {
        match self {
            Self::Press | Self::Covered { .. } | Self::Opening { .. } | Self::Closing { .. } => {
                "the windows"
            }
            Self::Attack { .. } | Self::Fight { .. } => "the fight",
            Self::Deeds => "the deeds",
            Self::Probes => "the uses, buttons and menus",
            Self::Contents => "the buttons of the windows",
            Self::Shortcuts => "the shortcuts",
            Self::Watch { .. } | Self::Done => "the watching",
        }
    }
}

pub(super) struct Survey {
    windows: Vec<&'static str>,
    next: usize,
    /// What was open before the current button was pressed and after it, and what the press changed.
    base: Shown,
    pressed: Shown,
    opened: Option<String>,
    /// The texts of the opened window.
    said: String,
    stage: Stage,
    /// The attack was tried, so the survey looks for no other monster.
    fought: bool,
    /// The deeds, the probes and the window buttons are over; only the watching is left.
    deeds_over: bool,
    motion: Motion,
    deeds: deeds::Deeds,
    probes: probes::Probes,
    contents: contents::Contents,
    shortcuts: shortcuts::Shortcuts,
    watch: sights::Watch,
    findings: Vec<Finding>,
}

/// Presses and releases Escape as the keyboard does: once for the game, unless an open window
/// takes the key, and once for the interface.
pub(super) fn press_escape(owner: &mut HostOwner, controls: &mut Controls<'_, '_>) {
    let editor = controls.editor();
    for state in [
        oteryn_input_actions::ButtonState::Pressed,
        oteryn_input_actions::ButtonState::Released,
    ] {
        let event = NormalizedInputEvent::Key {
            code: PhysicalKey::ESCAPE,
            state,
            modifiers: Modifiers::NONE,
            repeat: false,
        };
        if !belongs_to_window(&controls.guard, &event, editor) {
            route_keyboard(owner, event, controls.guard.locks_input(), editor);
        }
    }
    let Some(window) = controls.windows.iter().next() else {
        return;
    };
    for state in [ButtonState::Pressed, ButtonState::Released] {
        controls.keys.write(KeyboardInput {
            key_code: KeyCode::Escape,
            logical_key: Key::Escape,
            state,
            text: None,
            repeat: false,
            window,
        });
    }
}

/// The toolbar button of the window with this id.
fn toolbar_button(wanted: &str, controls: &Controls<'_, '_>) -> Option<Entity> {
    let named = |name: &str| {
        controls
            .toolbar
            .iter()
            .filter(|(_, button)| id(**button) == Some(name))
            .map(|(entity, _)| entity)
            .collect::<Vec<_>>()
    };
    let buttons = named(wanted);
    controls.available(buttons.iter().copied()).or_else(|| {
        // The player may leave a button out of the toolbar; its window must work anyway.
        controls.available(named(id(ControlButton::Options)?).into_iter())?;
        buttons
            .into_iter()
            .find(|&entity| !controls.screen.drawn(entity))
    })
}

impl Survey {
    pub fn new(controls: &Controls<'_, '_>) -> Self {
        let mut windows = controls
            .toolbar
            .iter()
            .filter_map(|(_, button)| id(*button))
            .collect::<Vec<_>>();
        windows.sort_unstable();
        windows.dedup();
        Self {
            contents: contents::Contents::new(&windows),
            windows,
            next: 0,
            base: Shown::default(),
            pressed: Shown::default(),
            opened: None,
            said: String::new(),
            stage: Stage::Press,
            fought: false,
            deeds_over: false,
            motion: Motion::default(),
            deeds: deeds::Deeds::default(),
            probes: probes::Probes::default(),
            shortcuts: shortcuts::Shortcuts::default(),
            watch: sights::Watch::default(),
            findings: Vec::new(),
        }
    }

    fn button(&self, controls: &Controls<'_, '_>) -> Option<Entity> {
        toolbar_button(self.windows.get(self.next)?, controls)
    }

    fn window(&mut self, result: Verdict, detail: impl Into<String>) {
        if let Some(name) = self.windows.get(self.next) {
            self.findings
                .push(Finding::new(format!("window:{name}"), result, detail));
        }
        self.next += 1;
        self.stage = Stage::Press;
    }

    pub fn advance(
        &mut self,
        now: Instant,
        owner: &mut HostOwner,
        controls: &mut Controls<'_, '_>,
        commands: &mut Commands<'_, '_>,
    ) {
        let Some(play) = owner.play.as_ref() else {
            return;
        };
        let entities = play.view.visible_entities();
        self.motion.observe(entities, now);
        self.watch.look(
            now,
            self.stage.name(),
            play,
            &controls.screen,
            &controls.sights,
        );
        // Monsters come and go, so the first one in view is attacked between two windows.
        if !self.fought
            && matches!(self.stage, Stage::Press | Stage::Watch { .. })
            && self.attack(now, play)
        {
            return;
        }
        match self.stage {
            Stage::Press if self.next >= self.windows.len() => {
                self.stage = if self.deeds_over {
                    Stage::Watch { since: now }
                } else {
                    Stage::Deeds
                };
            }
            Stage::Deeds => {
                if self.deeds.advance(now, play) {
                    self.stage = Stage::Probes;
                }
            }
            Stage::Probes => {
                let watch = &mut self.watch;
                if self.probes.advance(now, owner, controls, commands, watch) {
                    self.stage = Stage::Contents;
                }
            }
            Stage::Contents => {
                if self.contents.advance(now, owner, controls, commands) {
                    self.stage = Stage::Shortcuts;
                }
            }
            Stage::Shortcuts => {
                let shortcuts = &mut self.shortcuts;
                if shortcuts.advance(now, owner, controls, commands, &self.probes) {
                    self.deeds_over = true;
                    self.stage = Stage::Watch { since: now };
                }
            }
            Stage::Press => {
                if let Some(entity) = self.button(controls) {
                    self.base = controls.screen.shown();
                    commands.trigger(Activate { entity });
                    self.stage = Stage::Opening { since: now };
                } else {
                    press_escape(owner, controls);
                    self.stage = Stage::Covered { since: now };
                }
            }
            Stage::Covered { since } => {
                if now.duration_since(since) < SETTLE {
                    return;
                }
                if self.button(controls).is_some() {
                    self.stage = Stage::Press;
                } else {
                    self.window(Verdict::NotTested, "its button is covered or missing");
                }
            }
            Stage::Opening { since } => {
                // A panel that was already open closes on the first press.
                if now.duration_since(since) >= SETTLE {
                    self.pressed = controls.screen.shown();
                    self.opened = self.pressed.change(&self.base);
                    self.said = controls.screen.read(&self.base);
                    if let Some(entity) = self.button(controls) {
                        commands.trigger(Activate { entity });
                    } else {
                        press_escape(owner, controls);
                    }
                    self.stage = Stage::Closing {
                        since: now,
                        escaped: false,
                    };
                }
            }
            Stage::Closing { since, escaped } => {
                if now.duration_since(since) < SETTLE {
                    return;
                }
                let shown = controls.screen.shown();
                let left = shown.stays(&self.base, &self.pressed);
                if left.is_some() && !escaped {
                    press_escape(owner, controls);
                    self.stage = Stage::Closing {
                        since: now,
                        escaped: true,
                    };
                } else {
                    match (self.opened.take(), left) {
                        (None, _) => self.window(Verdict::Broken, "nothing opened"),
                        (Some(opened), Some(left)) => self.window(
                            Verdict::Broken,
                            format!(
                                "{opened} after the first press, stays: {left}: {}",
                                self.said
                            ),
                        ),
                        (Some(opened), None) => {
                            let said = std::mem::take(&mut self.said);
                            self.window(Verdict::Works, format!("{opened}: {said}"));
                        }
                    }
                }
            }
            Stage::Attack { since, target } => {
                match play.view.row_attack_target(target, &play.link) {
                    Some(_) if play.link.attack_confirmed(target) => {
                        self.findings.push(Finding::new(
                            "attack_target",
                            Verdict::Works,
                            "the server confirmed the target",
                        ));
                        self.stage = Stage::Fight {
                            since: now,
                            target,
                            adjacent: None,
                            health: None,
                        };
                    }
                    // The monster left the view: this says nothing about the attack.
                    None => {
                        self.fought = false;
                        self.stage = Stage::Press;
                    }
                    Some(_) if now.duration_since(since) >= TARGET => {
                        self.findings.push(Finding::new(
                            "attack_target",
                            Verdict::Broken,
                            format!(
                                "no confirmed target after 5 s: {}",
                                play.view.combat_answer()
                            ),
                        ));
                        self.stage = Stage::Press;
                    }
                    Some(_) => {}
                }
            }
            Stage::Fight {
                since,
                target,
                mut adjacent,
                health: first,
            } => {
                let Some(row) = entities.iter().find(|row| row.entity == target) else {
                    self.stage = Stage::Press;
                    return;
                };
                let current = health(row);
                let first = first.or(current);
                let hurt = lost_health(first, current);
                let own = play.view.own_position();
                let beside = row.position.floor == own.floor && distance(row.position, own) <= 1;
                adjacent = next_to(adjacent, beside, now);
                let unhurt = adjacent.is_some_and(|since| now.duration_since(since) >= HURT);
                let unreached = adjacent.is_none() && now.duration_since(since) >= REACH;
                if hurt || unhurt || unreached {
                    self.findings.push(Finding::new(
                        "attack_hurts",
                        if hurt {
                            Verdict::Works
                        } else if current.is_none() || unreached {
                            Verdict::NotTested
                        } else {
                            Verdict::Broken
                        },
                        if unreached {
                            "the character did not get next to the monster".into()
                        } else {
                            format!("health {first:?} -> {current:?}")
                        },
                    ));
                    play.link.request_context_combat(target, true);
                    self.stage = Stage::Press;
                } else {
                    self.stage = Stage::Fight {
                        since,
                        target,
                        adjacent,
                        health: first,
                    };
                }
            }
            Stage::Watch { since } => {
                if now.duration_since(since) >= WATCH {
                    self.stage = Stage::Done;
                }
            }
            Stage::Done => {}
        }
    }

    /// Attacks the nearest monster that the client offers as a target.
    fn attack(&mut self, now: Instant, play: &crate::bevy_shell::owner::ActivePlay) -> bool {
        let own = play.view.own_position();
        if let Some(target) = nearest_monster(play.view.visible_entities(), own)
            && let Some((_, false)) = play.view.row_attack_target(target, &play.link)
            && play.link.request_context_combat(target, false)
        {
            self.fought = true;
            self.stage = Stage::Attack { since: now, target };
        }
        matches!(self.stage, Stage::Attack { .. })
    }

    pub fn done(&self) -> bool {
        matches!(self.stage, Stage::Done)
    }

    /// An item is off its slot until the server confirms it back on, or a probe has something open.
    pub fn restoring(&self) -> bool {
        match self.stage {
            Stage::Deeds => self.deeds.restoring(),
            Stage::Probes => self.probes.restoring(),
            Stage::Shortcuts => self.shortcuts.restoring(),
            _ => false,
        }
    }

    /// Every check with its result; a check that the step had no time for is `not_tested`.
    pub fn finish(mut self) -> Vec<Finding> {
        while self.next < self.windows.len() {
            self.window(Verdict::NotTested, "no time left");
        }
        for name in ["attack_target", "attack_hurts"] {
            if !self.findings.iter().any(|row| row.check == name) {
                self.findings.push(Finding::new(
                    name,
                    Verdict::NotTested,
                    "no monster to attack, or it left the view",
                ));
            }
        }
        self.findings.extend(self.deeds.finish());
        self.findings.extend(self.probes.finish());
        self.findings.extend(self.contents.finish());
        self.findings.extend(self.shortcuts.finish());
        self.findings.extend(self.watch.finish());
        self.findings.extend(self.motion.findings());
        self.findings
    }
}

/// Since when the character has stood next to the monster without a break.
fn next_to(since: Option<Instant>, beside: bool, now: Instant) -> Option<Instant> {
    beside.then(|| since.unwrap_or(now))
}

/// Two known readings, the later one lower. Health that is no longer shown is no hit.
fn lost_health<T: PartialOrd>(first: Option<T>, now: Option<T>) -> bool {
    first.zip(now).is_some_and(|(first, now)| now < first)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_monster_that_stepped_away_has_to_be_reached_again() {
        let start = std::time::Instant::now();
        let later = start + super::HURT;
        assert_eq!(super::next_to(None, true, start), Some(start));
        assert_eq!(super::next_to(Some(start), true, later), Some(start));
        assert_eq!(super::next_to(Some(start), false, later), None);
        assert_eq!(super::next_to(None, true, later), Some(later));
    }

    #[test]
    fn hidden_health_is_not_damage() {
        assert!(super::lost_health(Some(100), Some(90)));
        assert!(!super::lost_health(Some(100), Some(100)));
        assert!(!super::lost_health(Some(100), None));
        assert!(!super::lost_health(None, Some(90)));
    }
}
