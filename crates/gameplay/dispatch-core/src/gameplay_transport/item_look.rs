//! Core part of `gameplay_transport::item_look`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::content::item_ref::{ITEM_FAMILY, ItemDefinitionIndex};
use crate::durability::item_mint::TypedDefinitionRef;
use oteryn_protocol_oteryn::item_look::ItemLookResult;
use oteryn_protocol_oteryn::item_look::MAX_ITEM_LOOK_TEXT_BYTES;
use sha2::Digest;
use sha2::Sha256;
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

/// Internal authorization accompanying a LOOK result. Only `result` goes on the wire.
#[derive(Debug, PartialEq, Eq)]
pub struct LookReply {
    pub result: ItemLookResult,
    pub grants: LookGrants,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct LookGrants {
    pub(super) near_description: Option<[u8; 32]>,
    pub private_text: Option<[u8; 32]>,
}

impl LookGrants {
    pub fn allows(self, retained: Self) -> bool {
        retained
            .near_description
            .is_none_or(|old| self.near_description == Some(old))
            && retained
                .private_text
                .is_none_or(|old| self.private_text == Some(old))
    }
}

impl LookReply {
    pub fn plain(result: ItemLookResult) -> Self {
        Self {
            result,
            grants: LookGrants::default(),
        }
    }

    pub fn described(description: oteryn_gameplay_items::look::LookDescription<'_>) -> Self {
        Self {
            result: ItemLookResult::Text(bounded_text(description.text)),
            grants: LookGrants {
                near_description: description.near_description.map(look_text_digest),
                private_text: description.reading.map(look_text_digest),
            },
        }
    }

    pub fn append_private_text(&mut self, private_text: &str) {
        if let ItemLookResult::Text(text) = &mut self.result {
            self.grants.private_text = Some(look_text_digest(private_text));
            text.push('\n');
            text.push_str(private_text);
            *text = bounded_text(std::mem::take(text));
        }
    }
}

pub fn look_text_digest(text: &str) -> [u8; 32] {
    Sha256::digest(text.as_bytes()).into()
}

pub fn bounded_text(mut text: String) -> String {
    let mut end = text.len().min(MAX_ITEM_LOOK_TEXT_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    text
}
