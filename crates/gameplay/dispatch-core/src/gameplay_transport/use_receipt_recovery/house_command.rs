//! What a legacy House route retains for its receipt.
use crate::durability::item_text::FrozenItemTextWriteBinding;
use oteryn_protocol_oteryn::{
    hireling::{self, management},
    house_sale::HouseSaleRequest,
    npc_service::NpcTradeIntent,
};

pub enum HouseCommandReceipt {
    Sale(HouseSaleRequest),
    Management(management::Request),
    Hireling(hireling::Request),
    Mail(FrozenItemTextWriteBinding),
    HirelingFood([u8; 32]),
    HirelingPackage([u8; 32]),
    HirelingReturnLamp([u8; 16]),
    Bank,
    NpcTrade(NpcTradeIntent, super::super::npc_trade_command::Mode),
    Stash(oteryn_protocol_oteryn::stash::StashIntent, Vec<u8>),
    StashRow(Vec<u8>),
}
