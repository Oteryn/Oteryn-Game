//! Furniture of an ordinary shop is bought as decoration kits (Crystal `201189f8`
//! `src/game/game.cpp:2761-2767`): one kit for each unit, and each names its furniture.
use super::*;
use crate::durability::store::FURNITURE_KIT;

/// The offer that a kit purchase answers: the shop sells the furniture, the trade mints kits.
pub(super) fn offered(
    request: &NpcTradeRequest,
    target: Option<&TypedDefinitionRef>,
) -> Option<NpcTradeRequest> {
    let mut offered = request.clone();
    offered.item.definition = target?.clone();
    Some(offered)
}

pub(super) fn validate(request: &NpcTradeRequest, target: &TypedDefinitionRef) -> Result<()> {
    let kit = &request.item;
    if request.cause.side != NpcTradeSide::Buy
        || request.offer_count != 1
        || request.fluid_subtype.is_some()
        || request.full_charges.is_some()
        || kit.definition.family != "Item"
        || kit.definition.production_key != FURNITURE_KIT
        || kit.definition.revision_ref != "definition-r1"
        || kit.stack != super::super::item_transfer::ItemStackClass::NonStackable
        || kit.container_capacity.is_some()
        || target.family != "Item"
        || target.production_key == FURNITURE_KIT
        || check_content_key(&target.production_key).is_err()
        || target.revision_ref != kit.definition.revision_ref
    {
        return Err(NpcTradeError::InvalidInput);
    }
    Ok(())
}

/// The furniture is part of what the request asked for.
pub(super) fn bind(previous: Vec<u8>, target: &TypedDefinitionRef) -> Vec<u8> {
    let mut hash = Sha256::new();
    hash.update(previous);
    digest_target(&mut hash, target);
    hash.finalize().to_vec()
}

pub(super) fn digest_target(hash: &mut Sha256, target: &TypedDefinitionRef) {
    hash.update(b"house-furniture-kit:v1");
    for value in [&target.family, &target.production_key, &target.revision_ref] {
        hash.update((value.len() as u64).to_be_bytes());
        hash.update(value.as_bytes());
    }
}
