//! Read-only settlement of retained House and Guild command ordinals.
use super::{CommandRef, ComposedFreshAdmission, UseReceipt};
use crate::durability::{
    guild::{GuildDisbandRequest, GuildResignRequest},
    guild_bank::GuildBankRequest,
    house_management::HouseManagementRequest,
    house_ownership::HouseBidRequest,
    house_scope_handoff::HouseId,
    item_transfer::CurrentCharacterItemFence,
};
use crate::foundation::ControlLossEpochRefV1;
use oteryn_gameplay_housing::house_move_out::HouseMoveOutCommand;
use oteryn_protocol_oteryn::{guild_bank, guild_war, house, house_move_out};

pub(in crate::gameplay_transport) enum HouseGuildCommandReceipt {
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

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) fn retain_house_guild_command(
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

    pub(super) async fn read_house_guild_command_receipt(
        &self,
        command: CommandRef,
        fence: CurrentCharacterItemFence,
        request: &HouseGuildCommandReceipt,
        loss_epoch: Option<ControlLossEpochRefV1>,
    ) -> Option<Option<Vec<u8>>> {
        use HouseGuildCommandReceipt as Receipt;
        let authority = self.character;
        let node = self.holder;
        match request {
            Receipt::Bank(request) => {
                let receipt = self
                    .root
                    .read_guild_bank_receipt(authority, node, fence, request.clone())
                    .await
                    .ok()?;
                receipt
                    .map(|reply| guild_bank::encode_guild_bank_reply(&reply))
                    .transpose()
                    .ok()
            }
            Receipt::Disband(request) => {
                let receipt = self
                    .root
                    .read_guild_disband_receipt(authority, node, fence, request)
                    .await
                    .ok()?;
                receipt
                    .map(|receipt| {
                        guild_bank::encode_guild_bank_reply(
                            &super::super::guild_bank::disband_reply(receipt.result),
                        )
                    })
                    .transpose()
                    .ok()
            }
            Receipt::MoveOut(house, action) => {
                let receipt = self
                    .root
                    .read_house_move_out_receipt(
                        authority,
                        node,
                        fence,
                        command,
                        house.clone(),
                        *action,
                    )
                    .await
                    .ok()?;
                receipt
                    .map(|receipt| house_move_out::encode_house_move_out_reply(&receipt))
                    .transpose()
                    .ok()
            }
            Receipt::War { digest, two_stakes } => {
                let receipt = self
                    .root
                    .read_guild_war_receipt(authority, node, fence, command, *digest, *two_stakes)
                    .await
                    .ok()?;
                receipt
                    .map(|receipt| guild_war::encode_guild_war_result(&receipt))
                    .transpose()
                    .ok()
            }
            Receipt::Leadership { request, guild } => {
                let receipt = self
                    .root
                    .read_guild_resign_receipt(authority, node, fence, request.clone())
                    .await
                    .ok()?;
                match receipt {
                    Some(receipt) => {
                        super::super::guildhall_intent::leadership_result(receipt, *guild).map(Some)
                    }
                    None => Some(None),
                }
            }
            Receipt::Bid(request) => {
                let committed = self
                    .root
                    .read_house_bid_receipt(authority, node, fence, request.clone())
                    .await
                    .ok()?;
                Some(committed.then(|| house::encode_house_result(house::HouseDisposition::Ok, 0)))
            }
            Receipt::Management(request) => {
                let revision = self
                    .root
                    .read_house_management_receipt(
                        authority,
                        node,
                        fence,
                        request.clone(),
                        loss_epoch,
                    )
                    .await
                    .ok()?;
                Some(revision.map(|revision| {
                    house::encode_house_result(house::HouseDisposition::Ok, revision)
                }))
            }
        }
    }
}
