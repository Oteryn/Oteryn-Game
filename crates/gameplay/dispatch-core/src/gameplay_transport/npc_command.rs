//! Core part of `gameplay_transport::npc_command`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod host;

use super::AdmissionOwners;
use super::item_ref_admission::pinned_index;
use crate::foundation::ChannelRuntimeV1;

pub use oteryn_gameplay_npc::npc_command::NpcContinuity;

pub fn bank_coin_definitions(
    admission: &AdmissionOwners<'_, '_, '_>,
    runtime: &ChannelRuntimeV1,
) -> Option<(
    crate::durability::item_mint::TypedDefinitionRef,
    crate::durability::item_mint::TypedDefinitionRef,
    crate::durability::item_mint::TypedDefinitionRef,
)> {
    use crate::domain::currency::{COIN_DEFINITION_FAMILY, Coin};
    let index = pinned_index(runtime, admission.active_generation)?;
    let coin = |coin: Coin| {
        Some(crate::durability::item_mint::TypedDefinitionRef {
            family: COIN_DEFINITION_FAMILY.into(),
            production_key: coin.production_key().into(),
            revision_ref: index.revision(coin.production_key())?.into(),
        })
    };
    Some((
        coin(Coin::Gold)?,
        coin(Coin::Platinum)?,
        coin(Coin::Crystal)?,
    ))
}
