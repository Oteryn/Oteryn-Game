//! Project the committed seal removal into the current native creature owner.
use super::*;
use crate::content::{CollisionClass, LogicalCell};
use crate::foundation::MovementLocalPosition;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;

// Crystal 201189f8, parchment_room/parchment.lua:1-6.
pub(super) fn position() -> (i32, i32, i16) {
    (SEAL.x, SEAL.y, -i16::from(SEAL.z))
}

/// The caller holds the Channel lane across custody, receipt and publication.
pub(super) async fn publish(
    admission: &MovementOwner<'_, '_, '_, '_, impl MovementHost>,
    fence: CurrentCharacterItemFence,
) -> bool {
    #[cfg(any(test, feature = "test-support"))]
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
    reconcile(admission, current, |_| None, false).await
}

pub(super) async fn reconcile(
    admission: &MovementOwner<'_, '_, '_, '_, impl MovementHost>,
    owner: (
        crate::foundation::RuntimeScopeRefV1,
        crate::foundation::ScopeOwnershipGeneration,
    ),
    busy: impl Fn(
        &crate::durability::map_item_mint::MapItemMintError,
    ) -> Option<super::super::HolderBusy>,
    observed: bool,
) -> bool {
    let Some(map) = admission.host.bundle_map() else {
        return true;
    };
    if map
        .facts
        .base_text(oteryn_gameplay_items::map_pickup::PARCHMENT_SEAL_PLACEMENT)
        .is_none()
    {
        return true;
    }
    let digest = {
        let runtime = admission.runtime.lock().await;
        if runtime.owner_fence().is_err() || runtime.encounter_owner_scope() != owner {
            return false;
        }
        runtime.content_pin().server_artifact_digest()
    };
    let Some(removal) = foreground_projection_read(
        admission.root,
        || {
            admission.root.read_parchment_wave(
                admission.holder,
                owner,
                map.overlay.base().digest(),
                digest,
                admission.reset_epoch,
                observed,
            )
        },
        busy,
    )
    .await
    else {
        return false;
    };
    let Some(removal) = removal else {
        return true;
    };
    let mut runtime = admission.runtime.lock().await;
    if runtime.owner_fence().is_err() || runtime.encounter_owner_scope() != owner {
        return false;
    }
    let Ok(mut cache) = admission.states.loop_ground.state.lock() else {
        return false;
    };
    if cache.published_parchment_removal == Some(removal) {
        return true;
    }
    let Some(native) = admission
        .active_generation
        .and_then(|active| active.native_gameplay())
    else {
        return false;
    };
    if native.source_digest() != runtime.content_pin().server_artifact_digest()
        || native.install_companion_policies(&mut runtime).is_err()
    {
        return false;
    }
    let Ok(policy) = runtime.companion_policy(SEAL.demon) else {
        return false;
    };
    let health = policy.maximum_health;
    let Ok(occupants) = runtime.positioned_melee_census() else {
        return false;
    };
    for (x, y) in SEAL.spawns {
        let cell = TilePos {
            x,
            y,
            floor: -SEAL.z,
        };
        let at = MovementLocalPosition {
            x: i32::from(x),
            y: i32::from(y),
            floor: i16::from(SEAL.z),
        };
        let cells = &admission.movement_cells;
        if cells.index().lookup(
            cells.scope(),
            LogicalCell {
                x: at.x,
                y: at.y,
                z: i32::from(SEAL.z),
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
            let _ = runtime.commit_quest_creature_spawn(&[(SEAL.demon, health, at)]);
        }
    }
    cache.published_parchment_removal = Some(removal);
    true
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SealContent {
    demon: &'static str,
    spawns: [(u16, u16); 4],
    x: i32,
    y: i32,
    z: i8,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static SEAL: std::sync::LazyLock<SealContent> = std::sync::LazyLock::new(|| {
    let content: SealContent = serde_json::from_str(include_str!(
        "../../../../../../content/quests/parchment-room.json"
    ))
    .expect("invalid quests/parchment-room content");
    assert!(content.z > 0);
    content
});

#[test]
fn load_seal_content() {
    assert!(!SEAL.demon.is_empty());
}
