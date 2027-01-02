//! The words of the spells that casters say.
use super::*;
use crate::play::{PlayLink, SpokenSpell};
use oteryn_session::{ActorPosition, EntityKind};

/// More casts than this do not come between two frames.
const KEPT: usize = 64;

/// The words of one spell, with the name of the caster if it is in view.
pub struct SpellSpeech {
    pub name: String,
    pub position: ActorPosition,
    pub words: String,
}

impl PlayView {
    pub(super) fn hear_spell(&mut self, kind: PresentationEventKind) {
        let PresentationEventKind::SpellWords {
            caster,
            position,
            spell,
        } = kind
        else {
            return;
        };
        let player = self
            .entities
            .iter()
            .any(|actor| actor.entity == caster && actor.kind == EntityKind::Player);
        let spells = &mut self.spoken_spells;
        spells.count = spells.count.wrapping_add(1);
        spells.latest.push_back(SpokenSpell {
            caster,
            player,
            position,
            spell,
        });
        if spells.latest.len() > KEPT {
            spells.latest.pop_front();
        }
    }

    /// How many spells this view has heard.
    pub const fn spells_heard(&self) -> u64 {
        self.spoken_spells.count
    }

    /// The spells since `heard`. The server's catalog has the words; without it nothing is said.
    pub fn spells_since(&self, heard: u64, link: &PlayLink) -> Vec<SpellSpeech> {
        let spells = &self.spoken_spells;
        let new = usize::try_from(spells.count.wrapping_sub(heard)).unwrap_or(usize::MAX);
        if new == 0 {
            return Vec::new();
        }
        let panel = link.spell_catalog_panel();
        let game_window = self.preferences().game_window;
        let old = spells.latest.len().saturating_sub(new);
        spells
            .latest
            .iter()
            .skip(old)
            .filter_map(|spoken| {
                let own = Some(spoken.caster.identity) == self.scene.own_identity();
                let caster = self
                    .entities
                    .iter()
                    .find(|actor| actor.entity == spoken.caster);
                let muted = if own {
                    !game_window.own_spells
                } else {
                    !game_window.other_spells && spoken.player
                };
                if muted || !panel.selected {
                    return None;
                }
                let entry = panel
                    .catalog
                    .entries()
                    .iter()
                    .find(|entry| entry.cast_index == spoken.spell)?;
                Some(SpellSpeech {
                    name: caster
                        .and_then(|actor| actor.display_name.as_ref())
                        .and_then(|name| name.as_str().ok())
                        .unwrap_or_default()
                        .to_owned(),
                    position: spoken.position,
                    words: entry.words.clone(),
                })
            })
            .collect()
    }

    /// The NPCs the client sees now, with their names and places.
    pub fn npcs(&self) -> impl Iterator<Item = ([u8; 16], &str, (i32, i32, i8))> {
        self.entities.iter().filter_map(|actor| {
            let name = actor.display_name.as_ref()?.as_str().ok()?;
            let at = actor.position;
            (actor.kind == EntityKind::Npc).then_some((
                actor.entity.identity,
                name,
                (at.x, at.y, i8::try_from(at.floor).ok()?),
            ))
        })
    }

    pub fn is_npc(&self, identity: [u8; 16], generation: u64) -> bool {
        self.entities.iter().any(|actor| {
            actor.kind == EntityKind::Npc
                && actor.entity.identity == identity
                && actor.entity.generation == generation
        })
    }
}
