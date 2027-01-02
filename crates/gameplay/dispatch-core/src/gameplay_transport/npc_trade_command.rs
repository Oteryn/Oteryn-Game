//! How an NPC trade command entered, and the identities derived from a command.

use crate::foundation::GameSessionId;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use sha2::{Digest, Sha256};

#[derive(Clone, Copy)]
pub enum Mode {
    Direct,
    Packed,
    SellAll { include_equipped: bool },
}

/// A UUIDv7-shaped identity of the command `command_id` of `session`, distinct per `tag`.
pub fn derived(tag: &[u8], session: GameSessionId, command_id: u64) -> [u8; 16] {
    let hash = Sha256::new()
        .chain_update(tag)
        .chain_update(session.as_bytes())
        .chain_update(command_id.to_be_bytes())
        .finalize();
    uuid_v7_shaped(&hash)
}

pub fn uuid_v7_shaped(hash: &[u8]) -> [u8; 16] {
    let mut id = [0; 16];
    id.copy_from_slice(&hash[..16]);
    id[6] = (id[6] & 0x0f) | 0x70;
    id[8] = (id[8] & 0x3f) | 0x80;
    id
}

/// The occurrence of command 8 `command_id` of `session` (NPC-0 §4: one per command), bound to
/// the NPC actor the intent names: the stored occurrence is the immutable record of that actor, so
/// a resend naming another actor is another occurrence and never replays this one's trade.
pub fn occurrence(session: GameSessionId, command_id: u64, npc_actor: EntityRef) -> [u8; 16] {
    let hash = Sha256::new()
        .chain_update(b"oteryn:npc-trade-occurrence:v2")
        .chain_update(session.as_bytes())
        .chain_update(command_id.to_be_bytes())
        .chain_update(npc_actor.identity)
        .chain_update(npc_actor.generation.to_be_bytes())
        .finalize();
    uuid_v7_shaped(&hash)
}

pub fn unix_ms_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok())
        .unwrap_or(0)
}
