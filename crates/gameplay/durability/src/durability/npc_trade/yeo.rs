//! One closed repeatable item barter on the existing NPC Trade owner and audit receipt.
//! Wiki Twenty Miles 69583@1149608 sha4e4593cc.. line158: Yeo exchanges ten Shrimp
//! for one Bottle of Gloo. NPC placement/dialogue are explicit native authoring.
use super::*;
use std::sync::OnceLock;
oteryn_gameplay_domain::content_profile!(include_str!("../../../../../../content/services/trade/yeo.json"),
    npc: Key,
    shrimp: Key,
    gloo: Key,
    position: (u16,u16,i8),
    shrimp_count: u32,
    gloo_count: u32,
    unit_price: u64,
);

pub const NPC: &str = PROFILE.npc;
pub const SHRIMP: &str = PROFILE.shrimp;
pub const GLOO: &str = PROFILE.gloo;
/// Explicit native placement, not a claimed donor coordinate.
pub const POSITION: (u16, u16, i8) = PROFILE.position;
pub const GLOO_COUNT: u32 = PROFILE.gloo_count;
pub const UNIT_PRICE: u64 = PROFILE.unit_price;
pub(in crate::durability) const SHRIMP_COUNT: u32 = PROFILE.shrimp_count;

// The closed barter burns items and mints one output without a coin leg.
const _: () = assert!(SHRIMP_COUNT > 0 && GLOO_COUNT == 1 && UNIT_PRICE == 0);

pub fn shrimp_definition() -> &'static TypedDefinitionRef {
    static DEFINITION: OnceLock<TypedDefinitionRef> = OnceLock::new();
    DEFINITION.get_or_init(|| TypedDefinitionRef {
        family: "Item".into(),
        production_key: SHRIMP.into(),
        revision_ref: "definition-r1".into(),
    })
}
pub(super) fn matches(request: &NpcTradeRequest) -> bool {
    request.cause.npc_key == NPC
        && request.cause.side == NpcTradeSide::Buy
        && request.item.definition.production_key == GLOO
        && request.item.definition.family == "Item"
        && request.item.definition.revision_ref == "definition-r1"
        && request.quantity == 1
        && request.offer_count == GLOO_COUNT
        && request.unit_price == UNIT_PRICE
}
pub(super) fn definition<'a>(
    request: &'a NpcTradeRequest,
    line: &NpcTradeLine,
) -> &'a TypedDefinitionRef {
    if request.cause.npc_key == NPC && line.kind == NpcTradeLineKind::ItemBurn {
        shrimp_definition()
    } else if let Some(coin) = line.coin {
        request.coins.of(coin)
    } else {
        &request.item.definition
    }
}
pub(super) fn bind(binding: Vec<u8>, position: Option<(u16, u16, i8)>) -> Vec<u8> {
    let Some((x, y, z)) = position else {
        return binding;
    };
    Sha256::new()
        .chain_update(b"oteryn:npc-yeo-barter-source:v1\0")
        .chain_update(binding)
        .chain_update(x.to_be_bytes())
        .chain_update(y.to_be_bytes())
        .chain_update(z.to_be_bytes())
        .finalize()
        .to_vec()
}
pub(super) fn plan(
    request: &NpcTradeRequest,
    capacity: usize,
    entries: &[Entry],
    tuple: Type2EventTuple,
) -> Result<Plan> {
    if !matches(request) {
        return Err(NpcTradeError::InvalidInput);
    }
    let mut after = entries.to_vec();
    let mut remaining = SHRIMP_COUNT;
    let mut burns = Vec::new();
    for entry in &mut after {
        if remaining == 0 {
            break;
        }
        if !entry.live || entry.definition.production_key != SHRIMP {
            continue;
        }
        if entry.definition != *shrimp_definition() || entry.not_default {
            return Err(NpcTradeError::InvalidInput);
        }
        let units = remaining.min(entry.quantity);
        burns.push(NpcTradeLine {
            kind: NpcTradeLineKind::ItemBurn,
            item_instance_id: entry.item_instance_id,
            placement_ordinal: entry.placement_ordinal,
            coin: None,
            quantity_before: entry.quantity,
            quantity_after: entry.quantity - units,
        });
        entry.quantity -= units;
        remaining -= units;
    }
    if remaining != 0 {
        return Err(NpcTradeError::ItemNotFound);
    }
    after.retain(|entry| entry.quantity > 0);
    let mut result = super::plan_buy(
        request, UNIT_PRICE, GLOO_COUNT, capacity, &after, tuple, false,
    )?;
    // Keep the existing monotonic placement lineage even when the highest input retires.
    let next = entries
        .iter()
        .map(|e| e.placement_ordinal)
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or(NpcTradeError::DoesNotFit)?;
    if let Some(output) = result.lines.last_mut() {
        output.placement_ordinal = next;
    }
    burns.extend(result.lines);
    result.lines = burns;
    Ok(result)
}
impl DurabilityRoot {
    /// The actual native NPC route freezes this source position and original command.
    pub async fn commit_yeo_barter(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: NpcTradeRequest,
        source_position: (u16, u16, i8),
        weights: &dyn super::super::item_transfer::ItemWeightLookup,
    ) -> Result<NpcTradeOutcome> {
        if !matches(&request) || source_position != POSITION {
            return Err(NpcTradeError::InvalidInput);
        }
        self.commit_trade(
            authority,
            node,
            fence,
            request,
            TradeCommitOptions {
                yeo_position: Some(source_position),
                weights: Some(weights),
                ..TradeCommitOptions::default()
            },
        )
        .await
    }
}
