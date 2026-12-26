//! Core part of `gameplay_transport::item_look`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::content::item_ref::{ITEM_FAMILY, ItemDefinitionIndex};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::movement::interest::{VisibilityPosition, VisibilitySettings};
use oteryn_protocol_oteryn::item_look::ItemLookRefusal;
use oteryn_protocol_oteryn::item_look::ItemLookResult;
use oteryn_protocol_oteryn::item_look::MAX_ITEM_LOOK_TEXT_BYTES;
use oteryn_protocol_oteryn::world_spatial::ActorPosition;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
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

/// Both positions use legacy z for runtime actors/corpses, or both use native -z for map
/// entries. `bundle_map_position` converts the map observer; never pair it with a runtime z.
pub fn in_view(actor: ActorPosition, target: ActorPosition) -> bool {
    match (
        VisibilityPosition::new(actor.x, actor.y, actor.floor),
        VisibilityPosition::new(target.x, target.y, target.floor),
    ) {
        (Ok(actor), Ok(target)) => VisibilitySettings::REFERENCE.can_see(actor, target),
        _ => false,
    }
}

pub enum Looked<'a> {
    Creature {
        name: &'a str,
    },
    Player {
        name: &'a str,
        level: u32,
        vocation: Option<&'a str>,
    },
    Yourself {
        level: u32,
        vocation: Option<&'a str>,
    },
}

pub fn look_text(looked: Looked<'_>) -> ItemLookResult {
    let (name, details) = match looked {
        Looked::Creature { name } => (name, None),
        Looked::Player {
            name,
            level,
            vocation,
        } => (name, Some((level, vocation))),
        Looked::Yourself { level, vocation } => ("yourself", Some((level, vocation))),
    };
    if name.trim().is_empty() {
        return ItemLookResult::Refused(ItemLookRefusal::NotAvailable);
    }
    let text = match details {
        None => format!("You see {name}."),
        Some((level, None)) => format!("You see {name} (Level {level})."),
        Some((level, Some(vocation))) => format!("You see {name} (Level {level}, {vocation})."),
    };
    ItemLookResult::Text(bounded_text(text))
}

/// Read current position under the runtime lock, never from a cached session viewport.
pub fn actor_position(
    runtime: &mut ChannelRuntimeV1,
    actor: ExactActorRef,
) -> Option<ActorPosition> {
    let position = runtime
        .borrow_movement_position()
        .read(actor)
        .ok()?
        .position();
    Some(ActorPosition {
        x: position.x,
        y: position.y,
        floor: position.floor,
    })
}

/// Owned runtime facts; no borrowed runtime state survives the following durable read.
pub enum RuntimeLook {
    Text(ItemLookResult),
    Player {
        actor: ExactActorRef,
        session: GameSessionId,
        yourself: bool,
    },
}

/// Current exact actor and REFERENCE view admission, entirely under the runtime lock.
pub fn runtime_look_creature(
    runtime: &mut ChannelRuntimeV1,
    npcs: Option<&oteryn_gameplay_npc::npc_talk::NpcTalkBook>,
    actor: ExactActorRef,
    target: EntityRef,
) -> Result<RuntimeLook, ItemLookRefusal> {
    let position = actor_position(runtime, actor).ok_or(ItemLookRefusal::NotAvailable)?;
    let visible = runtime.visible_entities_naming(actor, target.identity);
    let found = visible
        .players
        .iter()
        .chain(&visible.creatures)
        .chain(&visible.npcs)
        .find(|entry| {
            entry.actor.placement_identity() == target.identity
                && entry.generation == target.generation
        })
        .ok_or(ItemLookRefusal::NotVisible)?;
    let target_position = ActorPosition {
        x: found.position.x,
        y: found.position.y,
        floor: found.position.floor,
    };
    if !in_view(position, target_position) {
        return Err(ItemLookRefusal::NotVisible);
    }
    if visible
        .creatures
        .iter()
        .any(|entry| entry.actor == found.actor)
    {
        let snapshot = runtime
            .companion_snapshot(found.actor)
            .map_err(|_| ItemLookRefusal::NotAvailable)?;
        return Ok(RuntimeLook::Text(look_text(Looked::Creature {
            name: &snapshot.state.policy.display_name,
        })));
    }
    if visible.npcs.iter().any(|entry| entry.actor == found.actor) {
        let npc = runtime
            .npc_key(found.actor)
            .and_then(|key| npcs?.get(key))
            .ok_or(ItemLookRefusal::NotAvailable)?;
        return Ok(RuntimeLook::Text(look_text(Looked::Creature {
            name: &npc.name,
        })));
    }
    // There is no actor -> session accessor. The bounded occupied-slot melee census includes
    // visible players whose control was lost; the normal census excludes those players.
    // `positioned_player_for_session` is the inverse lookup and requires an already known session.
    let session = runtime
        .positioned_player_session(found.actor)
        .ok_or(ItemLookRefusal::NotAvailable)?;
    Ok(RuntimeLook::Player {
        actor: found.actor,
        session,
        yourself: found.actor == actor,
    })
}
