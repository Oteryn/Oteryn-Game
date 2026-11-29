//! C18b native flow: Shift+digits selects an ordinary spell; the next world click casts it.
use crate::combat_input::CombatCommand;
use crate::play::{Input, PlayLink, PlayView};
use oteryn_client_runtime::cursor_spell;
use oteryn_input_actions::NormalizedInputEvent;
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
            if cursor_spell::select(&mut self.cursor_spell, event) {
                self.inputs
                    .retain(|input| !matches!(input, Input::TargetWalk(_)));
            }
        }
    }

    pub(in crate::play) fn cast_at_cursor(&mut self, tile: TileCoord) -> bool {
        let position = SpellTargetPosition {
            x: tile.x,
            y: tile.y,
            floor: self.floor,
        };
        let Some(CombatCommand::CastAt { spell, position }) =
            cursor_spell::click(&mut self.cursor_spell, position)
        else {
            return false;
        };
        self.queue(Input::CastAt(spell, position));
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
