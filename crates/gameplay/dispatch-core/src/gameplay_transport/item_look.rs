//! Core part of `gameplay_transport::item_look`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::content::item_ref::{ITEM_FAMILY, ItemDefinitionIndex};
use crate::durability::item_mint::TypedDefinitionRef;
use std::num::NonZeroU32;
use tokio::time::Duration;
use tokio::time::Instant;

/// CP D1143 / ITEMLOOK1-RL-01, per GameSession, including resume and transfer.
pub const ITEM_LOOK_COMMANDS_PER_SECOND: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LookWindow(pub [Option<Instant>; ITEM_LOOK_COMMANDS_PER_SECOND]);

impl LookWindow {
    pub const EMPTY: Self = Self([None; ITEM_LOOK_COMMANDS_PER_SECOND]);

    pub fn admit(&mut self, now: Instant) -> bool {
        let free = self.0.iter_mut().find(|slot| {
            !matches!(slot, Some(at) if now.saturating_duration_since(*at) < Duration::from_secs(1))
        });
        let Some(slot) = free else {
            return false;
        };
        *slot = Some(now);
        true
    }
}

pub fn typed_definition(
    index: &ItemDefinitionIndex,
    reference: NonZeroU32,
) -> Option<TypedDefinitionRef> {
    let (key, revision) = index.definition_at(reference)?;
    Some(TypedDefinitionRef {
        family: ITEM_FAMILY.into(),
        production_key: key.into(),
        revision_ref: revision.into(),
    })
}
