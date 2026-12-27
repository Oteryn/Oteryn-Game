//! The `survey` step: opens and closes every toolbar window, attacks the nearest monster and
//! watches the actors around, then says for each check whether it works. Buttons are activated
//! like in the other steps, so a check does not prove that the mouse reaches the button.
use super::{Controls, HostOwner};
use crate::{
    automation::survey::{Finding, Motion, Verdict, distance, health, nearest_monster},
    bevy_shell::ui::toolbar::grid::{ControlButton, Extra},
};
use bevy::{
    input::{
        ButtonState,
        keyboard::{Key, KeyCode, KeyboardInput},
    },
    prelude::*,
    ui_widgets::Activate,
};
use oteryn_session::EntityRef;
use std::time::{Duration, Instant};

/// How long a window gets to appear or to go away.
const SETTLE: Duration = Duration::from_millis(1_500);
/// How long the server gets to confirm an attack.
const TARGET: Duration = Duration::from_secs(5);
/// How long an attacked monster next to the character may stay unhurt.
const HURT: Duration = Duration::from_secs(15);
/// Fewer added or removed interface nodes than this are ordinary changes of the open panels.
const WINDOW_NODES: usize = 8;

enum Stage {
    Press,
    Opening {
        since: Instant,
        base: usize,
    },
    Closing {
        since: Instant,
        base: usize,
        changed: bool,
        opened: usize,
        escaped: bool,
    },
    Choose,
    Attack {
        since: Instant,
        target: EntityRef,
    },
    Fight {
        target: EntityRef,
        adjacent: Option<Instant>,
        health: Option<u8>,
    },
    Watch,
}

pub(super) struct Survey {
    windows: Vec<&'static str>,
    next: usize,
    stage: Stage,
    motion: Motion,
    findings: Vec<Finding>,
}

fn id(button: ControlButton) -> Option<&'static str> {
    match button {
        ControlButton::Grid(control) => Some(control.id()),
        // The lens mode changes the pointer and opens no window.
        ControlButton::Extra(Extra::LensHelp) => None,
        ControlButton::Extra(extra) => Some(extra.id()),
        ControlButton::Options => Some("shell.options"),
        ControlButton::Manage => Some("shell.manage_buttons"),
        ControlButton::Store => Some("store"),
        ControlButton::Logout => None,
    }
}

fn press_escape(controls: &mut Controls<'_, '_>) {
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
            windows,
            next: 0,
            stage: Stage::Press,
            motion: Motion::default(),
            findings: Vec::new(),
        }
    }

    fn button(&self, controls: &Controls<'_, '_>) -> Option<Entity> {
        let wanted = self.windows.get(self.next)?;
        controls.available(
            controls
                .toolbar
                .iter()
                .filter_map(|(entity, button)| (id(*button) == Some(wanted)).then_some(entity)),
        )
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
        owner: &HostOwner,
        controls: &mut Controls<'_, '_>,
        commands: &mut Commands<'_, '_>,
    ) {
        let Some(play) = owner.play.as_ref() else {
            return;
        };
        let entities = play.view.visible_entities();
        self.motion.observe(entities);
        let nodes = controls.nodes.iter().filter(|shown| shown.get()).count();
        match self.stage {
            Stage::Press if self.next >= self.windows.len() => self.stage = Stage::Choose,
            Stage::Press => {
                if let Some(entity) = self.button(controls) {
                    commands.trigger(Activate { entity });
                    self.stage = Stage::Opening {
                        since: now,
                        base: nodes,
                    };
                } else {
                    self.window(Verdict::NotTested, "its button is covered or missing");
                }
            }
            Stage::Opening { since, base } => {
                let opened = nodes.abs_diff(base);
                // A panel that was already open closes on the first press.
                if now.duration_since(since) >= SETTLE {
                    if let Some(entity) = self.button(controls) {
                        commands.trigger(Activate { entity });
                    } else {
                        press_escape(controls);
                    }
                    self.stage = Stage::Closing {
                        since: now,
                        base,
                        changed: opened >= WINDOW_NODES,
                        opened,
                        escaped: false,
                    };
                }
            }
            Stage::Closing {
                since,
                base,
                changed,
                opened,
                escaped,
            } => {
                if now.duration_since(since) < SETTLE {
                    return;
                }
                let left = nodes.abs_diff(base);
                let closed = left < WINDOW_NODES && self.button(controls).is_some();
                if !closed && !escaped {
                    press_escape(controls);
                    self.stage = Stage::Closing {
                        since: now,
                        base,
                        changed,
                        opened,
                        escaped: true,
                    };
                } else if !changed {
                    self.window(Verdict::Broken, format!("nothing opened ({opened} nodes)"));
                } else if !closed {
                    self.window(Verdict::Broken, format!("stays open ({left} nodes left)"));
                } else {
                    self.window(Verdict::Works, format!("{opened} nodes"));
                }
            }
            Stage::Choose => {
                let own = play.view.own_position();
                if let Some(target) = nearest_monster(entities, own)
                    && let Some((_, false)) = play.view.row_attack_target(target, &play.link)
                    && play.link.request_context_combat(target, false)
                {
                    self.stage = Stage::Attack { since: now, target };
                }
            }
            Stage::Attack { since, target } => {
                match play.view.row_attack_target(target, &play.link) {
                    Some((_, true)) => {
                        self.findings.push(Finding::new(
                            "attack_target",
                            Verdict::Works,
                            "the server confirmed the target",
                        ));
                        self.stage = Stage::Fight {
                            target,
                            adjacent: None,
                            health: None,
                        };
                    }
                    // The monster left the view: this says nothing about the attack.
                    None => self.stage = Stage::Choose,
                    Some((_, false)) if now.duration_since(since) >= TARGET => {
                        self.findings.push(Finding::new(
                            "attack_target",
                            Verdict::Broken,
                            "no confirmed target after 5 s",
                        ));
                        self.stage = Stage::Watch;
                    }
                    Some(_) => {}
                }
            }
            Stage::Fight {
                target,
                mut adjacent,
                health: first,
            } => {
                let Some(row) = entities.iter().find(|row| row.entity == target) else {
                    self.stage = Stage::Watch;
                    return;
                };
                let current = health(row);
                let first = first.or(current);
                let hurt = current < first;
                if distance(row.position, play.view.own_position()) <= 1 {
                    adjacent.get_or_insert(now);
                }
                let unhurt = adjacent.is_some_and(|since| now.duration_since(since) >= HURT);
                if hurt || unhurt {
                    self.findings.push(Finding::new(
                        "attack_hurts",
                        if hurt {
                            Verdict::Works
                        } else if current.is_none() {
                            Verdict::NotTested
                        } else {
                            Verdict::Broken
                        },
                        format!("health {first:?} -> {current:?}"),
                    ));
                    play.link.request_context_combat(target, true);
                    self.stage = Stage::Watch;
                } else {
                    self.stage = Stage::Fight {
                        target,
                        adjacent,
                        health: first,
                    };
                }
            }
            Stage::Watch => {}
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
                    "no monster to attack",
                ));
            }
        }
        self.findings.extend(self.motion.findings());
        self.findings
    }
}
