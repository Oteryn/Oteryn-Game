//! Retained House and Guild command requests.
use super::CommandRef;
use super::UseReceipt;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::{
    guild::{GuildDisbandRequest, GuildResignRequest},
    guild_bank::GuildBankRequest,
    house_management::HouseManagementRequest,
    house_ownership::HouseBidRequest,
    house_scope_handoff::HouseId,
};
use crate::gameplay_transport::AdmissionOwners;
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

impl AdmissionOwners<'_, '_, '_> {
    pub fn retain_house_guild_command(
        &self,
        command: CommandRef,
        fence: CurrentCharacterItemFence,
        request: HouseGuildCommandReceipt,
    ) {
        self.states.command_ingress.set_use_receipt(
            command,
            Some(UseReceipt::HouseGuildCommand(
                fence,
                std::sync::Arc::new(request),
            )),
        );
    }
}
