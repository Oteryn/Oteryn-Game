use super::{Decimal, EnforcementId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub(super) fn validate_target(target: &crate::Target) -> Result<(), crate::WireError> {
    let (Some(world), Some(seller), None) =
        (&target.world_id, &target.account_ref, &target.node_id)
    else {
        return Err("Bazaar status requires a World and a seller account target".into());
    };
    for id in [world, seller]
        .into_iter()
        .chain(target.character_id.iter())
    {
        EnforcementId::try_from(id.clone())?;
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
#[schemars(transparent)]
pub struct BazaarId(EnforcementId);

impl BazaarId {
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

closed!(BazaarCustodyParams {
    listing_id: BazaarId,
    item_instance_id: Option<BazaarId>,
    sale_id: Option<BazaarId>,
    funding: Option<BazaarFundingSelector>,
});

closed!(BazaarFundingSelector {
    currency: BazaarGameCurrency,
    hold_id: BazaarId,
    buyer_account_id: BazaarId,
    payout_operation_id: Option<BazaarId>,
});

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum BazaarGameCurrency {
    Gold,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum BazaarAssetKind {
    Character,
    Item,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum BazaarCustodyState {
    Locked,
    Unlocked,
    Escrowed,
    Delivered,
    Returned,
    Invalid,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum BazaarHoldState {
    Active,
    Released,
    DispositionPending,
    AwaitingPayout,
    Paid,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub enum BazaarCommittedCommand {
    BindBazaarCharacterTransfer,
    DeliverBazaarItem,
    EscrowBazaarItem,
    LockBazaarCharacter,
    PayoutBazaarGold,
    ReturnBazaarItem,
    TransferCharacterOwnership,
    UnlockBazaarCharacter,
}

closed!(BazaarCommittedStep {
    operation_id: BazaarId,
    command: BazaarCommittedCommand,
    #[schemars(regex(pattern = "^[0-9a-f]{64}$"))]
    receipt_digest: String,
});

closed!(BazaarFundingStatus {
    hold_id: BazaarId,
    currency: BazaarGameCurrency,
    hold_revision: Decimal,
    hold_state: BazaarHoldState,
    delivery_step: Option<BazaarCommittedStep>,
    payout_step: Option<BazaarCommittedStep>,
});

closed!(BazaarCustodyStatus {
    listing_id: BazaarId,
    sale_id: Option<BazaarId>,
    asset_kind: BazaarAssetKind,
    custody_id: BazaarId,
    custody_revision: Decimal,
    custody_state: BazaarCustodyState,
    admitted_generation: Option<Decimal>,
    custody_step: Option<BazaarCommittedStep>,
    funding: Option<BazaarFundingStatus>,
});
