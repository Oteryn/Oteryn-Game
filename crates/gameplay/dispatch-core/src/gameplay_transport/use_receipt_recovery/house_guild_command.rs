//! Retained House and Guild command requests.
use crate::durability::{
    guild::{GuildDisbandRequest, GuildResignRequest},
    guild_bank::GuildBankRequest,
    house_management::HouseManagementRequest,
    house_ownership::HouseBidRequest,
    house_scope_handoff::HouseId,
};
use oteryn_gameplay_housing::house_move_out::HouseMoveOutCommand;

pub enum HouseGuildCommandReceipt {
    Bank(GuildBankRequest),
    Disband(GuildDisbandRequest),
    MoveOut(HouseId, HouseMoveOutCommand),
    War {
        digest: [u8; 32],
        two_stakes: bool,
    },
    Leadership {
        request: GuildResignRequest,
        guild: [u8; 16],
    },
    Bid(HouseBidRequest),
    Management(HouseManagementRequest),
}
