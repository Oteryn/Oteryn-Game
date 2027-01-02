//! Core part of `gameplay_transport::spell_character_facts`, moved unchanged from
//! `oteryn-gameplay-dispatch`.

use crate::domain::CharacterRevision;
use crate::spell::cast::CharacterCastFacts;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CastFactsLoad {
    Ready {
        facts: CharacterCastFacts,
        character_revision: CharacterRevision,
    },
    /// No class was chosen. Never substitute a class or initialize a durable build row here.
    NoVocation {
        facts: CharacterCastFacts,
        character_revision: CharacterRevision,
    },
    /// Trained Character missing progression, corrupt content, failed reads, or a changing root.
    Unavailable,
}
