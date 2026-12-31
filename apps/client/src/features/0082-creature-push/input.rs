//! A primary-button gesture that moves the pointer pushes a creature; any other one is a click.
use crate::play::{PlayLink, PlayView, mailbox::lock};
use oteryn_client_runtime::server_mechanic::ServerMechanicCommand;
use oteryn_input_actions::{ButtonState, Modifiers, MouseButton, NormalizedInputEvent};
use oteryn_renderer::{BatchError, TileCoord};
use oteryn_session::{ActorPosition, EntityKind, creature_push::CreaturePushIntent};

impl PlayView {
    pub fn world_pointer_input(
        &mut self,
        link: &PlayLink,
        events: &[NormalizedInputEvent],
    ) -> Result<bool, BatchError> {
        if !self.shared_frontend && self.death.awaiting_acknowledgement() {
            if events.iter().any(|event| matches!(event, NormalizedInputEvent::Key { code, state: ButtonState::Pressed, modifiers, repeat: false } if matches!(code.get(), 40 | 88) && *modifiers == Modifiers::NONE)) {
                self.acknowledge_death(link);
            }
            return Ok(true);
        }
        if link.lens_active() {
            self.observe_creature_pointer(events);
            self.creature_drag.source = None;
            return Ok(true);
        }
        let mut consumed = false;
        for event in events {
            if let NormalizedInputEvent::MouseButton {
                button,
                state: ButtonState::Pressed,
                modifiers,
            } = event
                && *modifiers == Modifiers::NONE
                && [MouseButton::PRIMARY, MouseButton::SECONDARY].contains(button)
            {
                if *button == MouseButton::PRIMARY {
                    self.creature_drag.start = self.creature_drag.pointer;
                    self.creature_drag.dragged = false;
                }
                self.creature_drag.pressed = self
                    .creature_drag
                    .pointer
                    .and_then(|(x, y)| self.click_tile(x, y))
                    .and_then(|tile| self.attack_target(tile, link))
                    .map(|(target, _)| target);
            }
            match event {
                NormalizedInputEvent::PointerMoved { position, .. } => {
                    self.creature_drag
                        .follow((f64::from(position.x().get()), f64::from(position.y().get())));
                }
                NormalizedInputEvent::FocusChanged { focused: false }
                | NormalizedInputEvent::CaptureChanged { captured: false }
                | NormalizedInputEvent::DeviceLost => self.creature_drag = Default::default(),
                NormalizedInputEvent::MouseButton {
                    button,
                    state,
                    modifiers,
                } if *button == MouseButton::PRIMARY => {
                    let tile = self
                        .creature_drag
                        .pointer
                        .and_then(|(x, y)| self.click_tile(x, y));
                    let mailbox = lock(&link.mailbox);
                    let blocked = mailbox.world_input_blocked()
                        || mailbox.world_context.armed()
                        || self.cursor_spell.is_some();
                    drop(mailbox);
                    if blocked {
                        self.creature_drag.source = None;
                        continue;
                    }
                    match state {
                        ButtonState::Pressed if *modifiers == Modifiers::NONE => {
                            self.creature_drag.source = tile.and_then(|tile| {
                                let target = self
                                    .entities
                                    .iter()
                                    .rev()
                                    .find(|entity| {
                                        entity.position.floor == self.floor
                                            && TileCoord::new(entity.position.x, entity.position.y)
                                                == tile
                                            && matches!(
                                                entity.kind,
                                                EntityKind::Player | EntityKind::Creature
                                            )
                                    })
                                    .map(|entity| entity.entity);
                                target.map(|target| (tile, self.floor, Some(target)))
                            });
                        }
                        ButtonState::Released => {
                            let Some((_, floor, target)) = self.creature_drag.source.take() else {
                                continue;
                            };
                            // The map scrolls under a still pointer: only a moved one drags.
                            if !self.creature_drag.dragged {
                                continue;
                            }
                            consumed = true;
                            let Some(tile) = tile else {
                                continue;
                            };
                            if floor != self.floor || *modifiers != Modifiers::NONE {
                                continue;
                            }
                            if let Some(target) = target {
                                // It is pushed from where it stands now, not from where it stood
                                // when the button went down.
                                let valid = self.entities.iter().any(|entity| {
                                    entity.entity == target
                                        && entity.position.floor == floor
                                        && TileCoord::new(entity.position.x, entity.position.y)
                                            != tile
                                });
                                let (selected, stop_walk) = {
                                    let mailbox = lock(&link.mailbox);
                                    (mailbox.creature_push_selected, mailbox.target_move_selected)
                                };
                                if valid && selected {
                                    if stop_walk {
                                        let _ = link.commands.send(
                                            crate::combat_input::PlayCommand::ServerMechanic(
                                                ServerMechanicCommand {
                                                    capability: 64,
                                                    command_type: 81,
                                                    payload: vec![16, 1],
                                                },
                                            ),
                                        );
                                    }
                                    oteryn_client_ui::target_move::cancel(
                                        &mut lock(&link.mailbox).target_walk,
                                    );
                                    self.steps.wanted = None;
                                    self.steps.long_walk = None;
                                    self.inputs.retain(|input| {
                                        !matches!(input, crate::play::Input::TargetWalk(_))
                                    });
                                    let intent = CreaturePushIntent {
                                        target,
                                        destination: lock(&link.mailbox).wire_position(
                                            ActorPosition {
                                                x: tile.x,
                                                y: tile.y,
                                                floor,
                                            },
                                        ),
                                    };
                                    if let Some(command) =
                                        oteryn_client_ui::creature_push::request(intent)
                                    {
                                        let _ = link.commands.send(
                                            crate::combat_input::PlayCommand::ServerMechanic(
                                                command,
                                            ),
                                        );
                                    }
                                }
                            }
                        }
                        _ => self.creature_drag.source = None,
                    }
                }
                _ => {}
            }
        }
        Ok(consumed)
    }
}

impl PlayView {
    /// The creature under the last pressed button.
    #[cfg(bevy_shell)]
    pub(crate) fn pressed_creature(&mut self) -> Option<oteryn_session::EntityRef> {
        self.creature_drag.pressed.take()
    }

    /// Where the creature stands now. The player and the creature can have walked on before the
    /// button goes up.
    #[cfg(bevy_shell)]
    pub(crate) fn creature_tile(&self, target: oteryn_session::EntityRef) -> Option<TileCoord> {
        self.context_creature_position(target)
            .map(|position| TileCoord::new(position.x, position.y))
    }

    /// The click that went down on `target` attacks it or stops the attack, never another
    /// creature: true when nothing else may come of the click. After `target` has gone, the
    /// click is only for the things on `tile`, such as its corpse.
    #[cfg(bevy_shell)]
    pub(crate) fn click_pressed_creature(
        &self,
        target: oteryn_session::EntityRef,
        tile: TileCoord,
        link: &PlayLink,
    ) -> bool {
        if self.creature_tile(target).is_none() {
            return self.attack_target(tile, link).is_some();
        }
        if !self.gameplay_input_blocked(link) {
            let attacking = lock(&link.mailbox)
                .battle
                .shown()
                .is_some_and(|state| state.target == Some(target));
            link.request_context_combat(target, attacking);
        }
        true
    }

    /// The held primary button starts no attack or push when it goes up.
    #[cfg(bevy_shell)]
    pub(crate) fn cancel_creature_drag(&mut self) {
        self.creature_drag.source = None;
    }

    /// Observe pointer/reset events even when a panel consumes the input batch.
    pub fn observe_creature_pointer(&mut self, events: &[NormalizedInputEvent]) {
        for event in events {
            match event {
                NormalizedInputEvent::PointerMoved { position, .. } => {
                    self.creature_drag
                        .follow((f64::from(position.x().get()), f64::from(position.y().get())));
                }
                NormalizedInputEvent::FocusChanged { focused: false }
                | NormalizedInputEvent::CaptureChanged { captured: false }
                | NormalizedInputEvent::DeviceLost => self.creature_drag = Default::default(),
                _ => {}
            }
        }
    }
}
