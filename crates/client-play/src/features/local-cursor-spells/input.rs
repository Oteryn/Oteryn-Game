//! C18b native flow: Shift+digits selects an ordinary spell; the next world click casts it.
use crate::combat_input::CombatCommand;
use crate::play::{Input, PlayLink, PlayView, mailbox::lock};
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
use oteryn_renderer::TileCoord;
use oteryn_session::SpellTargetPosition;
use std::num::NonZeroU32;

impl PlayView {
    pub fn cursor_spell_input(&mut self, events: &[NormalizedInputEvent]) {
        if self.death.dead {
            self.cursor_spell = None;
            return;
        }
        for event in events {
            match event {
                NormalizedInputEvent::FocusChanged { focused: false }
                | NormalizedInputEvent::Key {
                    code: KeyCode::ESCAPE,
                    ..
                } => {
                    self.cursor_spell = None;
                }
                NormalizedInputEvent::Key {
                    code,
                    state: ButtonState::Pressed,
                    modifiers,
                    repeat: false,
                } if *modifiers == Modifiers::one(Modifier::Shift) => {
                    let digit = match code.get() {
                        30..=38 => u32::from(code.get() - 29),
                        39 => 0,
                        _ => continue,
                    };
                    self.logout_line = None;
                    self.cursor_spell = self
                        .cursor_spell
                        .map_or(0, NonZeroU32::get)
                        .checked_mul(10)
                        .and_then(|value| value.checked_add(digit))
                        .and_then(NonZeroU32::new);
                    self.inputs
                        .retain(|input| !matches!(input, Input::TargetWalk(_)));
                }
                _ => {}
            }
        }
    }

    /// [`Self::cursor_spell_input`] of the game window. The spell armed last replaces a tool, a
    /// trade or a place that waited for the same click.
    pub fn aim_spell_input(&mut self, link: &PlayLink, events: &[NormalizedInputEvent]) {
        let before = self.cursor_spell;
        self.cursor_spell_input(events);
        if self.cursor_spell.is_some() && self.cursor_spell != before {
            lock(&link.mailbox).world_context.cancel_targeting();
            link.hireling_pick_cancel();
        }
    }

    /// Escape puts an armed spell down as it does an armed tool; `false` when none was armed.
    pub fn cursor_spell_cancel_input(&mut self, events: &[NormalizedInputEvent]) -> bool {
        events.iter().any(|event| {
            matches!(
                event,
                NormalizedInputEvent::Key {
                    code: KeyCode::ESCAPE,
                    state: ButtonState::Pressed,
                    repeat: false,
                    ..
                }
            )
        }) && self.cursor_spell.take().is_some()
    }

    /// A tool, a trade or a place armed after the spell has the click for itself.
    pub(in crate::play) fn drop_replaced_cursor_spell(&mut self, link: &PlayLink) {
        if self.cursor_spell.is_some() {
            let mailbox = lock(&link.mailbox);
            if mailbox.world_context.armed() || mailbox.hireling_picking {
                self.cursor_spell = None;
            }
        }
    }

    pub(in crate::play) fn cast_at_cursor(&mut self, tile: TileCoord) -> bool {
        let Some(spell) = self.cursor_spell.take() else {
            return false;
        };
        self.queue(Input::CastAt(
            spell,
            SpellTargetPosition {
                x: tile.x,
                y: tile.y,
                floor: self.floor,
            },
        ));
        true
    }
}

pub(in crate::play) fn send_cast_at(
    link: &PlayLink,
    spell: NonZeroU32,
    position: SpellTargetPosition,
) {
    link.request_combat(CombatCommand::CastAt { spell, position });
}
