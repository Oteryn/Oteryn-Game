//! Physical personal boss reward chest commands. The client names only its retained death
//! and item ordinal; Character, scope, Content and the reachable chest come from the owner.

pub mod physical;

use crate::durability::reward_claim_mint::boss_reward::{
    BossRewardCollection, BossRewardCollectionStatus, BossRewardSelection,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::guild_intent::GuildReply;
use oteryn_protocol_oteryn::boss_rewards as wire;

pub enum Request {
    Browse(wire::BrowseRequest),
    Collect(BossRewardSelection),
}

pub fn decode(kind: u32, payload: &[u8]) -> Option<Request> {
    match kind {
        wire::COMMAND_TYPE_BOSS_REWARD_BROWSE => wire::decode_browse_request(payload)
            .ok()
            .map(Request::Browse),
        wire::COMMAND_TYPE_BOSS_REWARD_TAKE => {
            wire::decode_take_request(payload).ok().map(|request| {
                Request::Collect(BossRewardSelection::Item {
                    death: request.death,
                    ordinal: request.ordinal,
                })
            })
        }
        wire::COMMAND_TYPE_BOSS_REWARD_COLLECT_ALL => wire::decode_collect_all_request(payload)
            .ok()
            .map(|request| {
                Request::Collect(request.death.map_or(BossRewardSelection::All, |death| {
                    BossRewardSelection::Group { death }
                }))
            }),
        _ => None,
    }
}

pub fn status(value: BossRewardCollectionStatus) -> wire::BossRewardStatus {
    match value {
        BossRewardCollectionStatus::Collected => wire::BossRewardStatus::Ok,
        BossRewardCollectionStatus::Empty => wire::BossRewardStatus::Empty,
        BossRewardCollectionStatus::Expired => wire::BossRewardStatus::Expired,
        BossRewardCollectionStatus::NoRoom => wire::BossRewardStatus::NoRoom,
        BossRewardCollectionStatus::Rejected => wire::BossRewardStatus::Rejected,
        BossRewardCollectionStatus::ContentUnavailable => {
            wire::BossRewardStatus::ContentUnavailable
        }
    }
}

pub fn collected(result: BossRewardCollection) -> GuildReply {
    wire::encode_collect_reply(&wire::CollectReply {
        status: status(result.status),
        moved: result.moved,
        remaining: result.remaining,
    })
    .map_or(GuildReply::Unavailable, GuildReply::Payload)
}

pub fn refused(request: &Request, status: wire::BossRewardStatus) -> GuildReply {
    let bytes = match request {
        Request::Browse(request) => wire::encode_browse_reply(&wire::BrowseReply {
            status,
            death: request.death,
            expires_at_unix_ms: 0,
            rows: vec![],
            more: false,
        }),
        Request::Collect(_) => wire::encode_collect_reply(&wire::CollectReply {
            status,
            moved: 0,
            remaining: 0,
        }),
    };
    bytes.map_or(GuildReply::Unavailable, GuildReply::Payload)
}
