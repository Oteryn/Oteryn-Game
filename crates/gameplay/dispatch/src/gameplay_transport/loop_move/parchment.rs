//! Project the committed seal removal into the current native creature owner.
use super::*;
use crate::content::{CollisionClass, LogicalCell};
use crate::foundation::MovementLocalPosition;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;

const DEMON: &str = "oteryn:creature.demon";
// Crystal 201189f8, parchment_room/parchment.lua:1-6.
const SPAWNS: [(u16, u16); 4] = [
    (33060, 31623),
    (33066, 31623),
    (33060, 31627),
    (33066, 31627),
];

/// The caller holds the Channel lane across custody, receipt and publication.
pub(super) async fn publish(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    fence: CurrentCharacterItemFence,
) -> bool {
    #[cfg(test)]
    if admission
        .states
        .loop_ground
        .interrupt_parchment_publication
        .swap(false, std::sync::atomic::Ordering::AcqRel)
    {
        return false;
    }
    let current = admission.runtime.lock().await.encounter_owner_scope();
    if current != (fence.runtime_scope, fence.scope_ownership_generation) {
        return false;
    }
    reconcile(admission, current, super::super::checkout_outcome)
        .await
        .unwrap_or(false)
}

/// `Err` when `refusal` says that the read was only refused for now: nothing was read or changed, and the caller may
/// try again. `Ok(false)` when the scope or the stored wave cannot be served.
pub(super) async fn reconcile(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    owner: (
        crate::foundation::RuntimeScopeRefV1,
        crate::foundation::ScopeOwnershipGeneration,
    ),
    refusal: impl Fn(&crate::durability::DurabilityError) -> Option<super::super::HolderBusy>,
) -> Result<bool, super::super::HolderBusy> {
    let Some(map) = admission.bundle_map() else {
        return Ok(true);
    };
    if map
        .facts
        .base_text(oteryn_gameplay_items::map_pickup::PARCHMENT_SEAL_PLACEMENT)
        .is_none()
    {
        return Ok(true);
    }
    let digest = {
        let runtime = admission.runtime.lock().await;
        if runtime.owner_fence().is_err() || runtime.encounter_owner_scope() != owner {
            return Ok(false);
        }
        runtime.content_pin().server_artifact_digest()
    };
    let removal = match admission
        .root
        .read_parchment_wave(
            admission.holder,
            owner.0,
            owner.1,
            map.overlay.base().digest(),
            digest,
            admission.reset_epoch,
        )
        .await
    {
        Ok(removal) => removal,
        Err(crate::durability::map_item_mint::MapItemMintError::Unavailable(error)) => {
            return refusal(&error).map_or(Ok(false), Err);
        }
        Err(_) => return Ok(false),
    };
    let Some(removal) = removal else {
        return Ok(true);
    };
    let mut runtime = admission.runtime.lock().await;
    if runtime.owner_fence().is_err() || runtime.encounter_owner_scope() != owner {
        return Ok(false);
    }
    let Ok(mut cache) = admission.states.loop_ground.state.lock() else {
        return Ok(false);
    };
    if cache.published_parchment_removal == Some(removal) {
        return Ok(true);
    }
    let Some(native) = admission
        .active_generation
        .and_then(|active| active.native_gameplay())
    else {
        return Ok(false);
    };
    if native.source_digest() != runtime.content_pin().server_artifact_digest()
        || native.install_companion_policies(&mut runtime).is_err()
    {
        return Ok(false);
    }
    let Ok(policy) = runtime.companion_policy(DEMON) else {
        return Ok(false);
    };
    let health = policy.maximum_health;
    let Ok(occupants) = runtime.positioned_melee_census() else {
        return Ok(false);
    };
    for (x, y) in SPAWNS {
        let cell = TilePos { x, y, floor: -15 };
        let at = MovementLocalPosition {
            x: i32::from(x),
            y: i32::from(y),
            floor: 15,
        };
        let cells = admission.movement_cells();
        if cells.index().lookup(
            cells.scope(),
            LogicalCell {
                x: at.x,
                y: at.y,
                z: 15,
            },
        ) == Ok(CollisionClass::Walkable)
            && !map
                .facts
                .quest_callback_blocked(map.overlay.base(), cell, false)
            && !occupants
                .iter()
                .any(|(_, position, _)| position.position() == at)
        {
            // The donor attempts each spawn independently. An occupied cell does not
            // cancel the other three attempts.
            let _ = runtime.commit_quest_creature_spawn(&[(DEMON, health, at)]);
        }
    }
    cache.published_parchment_removal = Some(removal);
    Ok(true)
}
