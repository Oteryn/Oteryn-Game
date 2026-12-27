//! CRAFT-1: existing bounded USE/use-with → current map station → atomic item owner.

pub mod conversion;
pub mod dispenser;
pub mod enchanting;
pub mod harvest;
pub mod planting;
pub mod rope;
pub mod skinning;
pub mod terrain;
pub mod thornfire;

use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_use::{ItemUseError, ItemUseInventory};
use crate::durability::{CheckoutOutcome, CheckoutResult, DurabilityError, HolderBusy};
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{AdmissionRefusal, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_craft::FishingTry;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index;
use oteryn_gameplay_items::item_craft::carried_cooking_conversion;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};
use std::sync::Arc;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConversionFeedback {
    pub recipe: String,
    pub effect: u16,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
pub static CONVERSION_FEEDBACK: std::sync::LazyLock<ConversionFeedback> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../content/craft/conversion-feedback.json"
        ))
        .expect("invalid embedded craft/conversion-feedback.json")
    });

#[cfg(test)]
#[test]
fn loads_conversion_feedback() {
    assert!(!CONVERSION_FEEDBACK.recipe.is_empty() && CONVERSION_FEEDBACK.effect > 0);
}

#[derive(Default)]
pub struct CraftAttempt {
    pub busy: Option<HolderBusy>,
    pub fishing_try: Option<Arc<FishingTry>>,
}

pub enum CraftInventoryError {
    Busy,
    Failed,
}

impl CraftInventoryError {
    pub fn use_outcome(self) -> Option<UseOutcome> {
        match self {
            Self::Busy => None,
            Self::Failed => Some(UseOutcome::rejected()),
        }
    }
}

impl CraftAttempt {
    pub fn inventory(
        &mut self,
        result: CheckoutResult<ItemUseInventory, ItemUseError>,
    ) -> Result<ItemUseInventory, CraftInventoryError> {
        match result.checkout_outcome() {
            CheckoutOutcome::Acquired(inventory) => Ok(inventory),
            CheckoutOutcome::Busy(busy) => {
                self.busy = Some(busy);
                Err(CraftInventoryError::Busy)
            }
            CheckoutOutcome::Failed(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                    "event=holder_checkout_failed error={error:?}"
                ));
                Err(CraftInventoryError::Failed)
            }
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static HARVEST_INITIAL_READ_BARRIER: std::sync::Arc<tokio::sync::Barrier>;
    pub static CRAFT_RECEIPT_BARRIER: std::cell::RefCell<Option<std::sync::Arc<tokio::sync::Barrier>>>;
    pub static FISHING_CHECKOUT_BARRIER: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
    pub static FISHING_CREDIT_ATTEMPTS: std::cell::Cell<u32>;
}

pub async fn retry_item_use_holder<T>(
    retry: &AdmissionRetryBudget<'_>,
    mut step: impl AsyncFnMut() -> Result<T, ItemUseError>,
) -> Result<T, ItemUseError> {
    retry_busy(retry, async || match step().await {
        Err(ItemUseError::Unavailable(error)) => Err(error),
        result => Ok(result),
    })
    .await
    .unwrap_or_else(|error| Err(ItemUseError::Unavailable(error)))
}

// These calls acquire the holder before issuing the transaction. Only retry an
// unavailable checkout here: a deadline on a live pass may interrupt COMMIT.
pub async fn retry_busy<T>(
    retry: &AdmissionRetryBudget<'_>,
    mut operation: impl AsyncFnMut() -> Result<T, DurabilityError>,
) -> Result<T, DurabilityError> {
    loop {
        let result = operation().await;
        if !result.as_ref().is_err_and(|error| {
            oteryn_gameplay_dispatch_core::gameplay_transport::checkout_outcome(error).is_some()
        }) || !retry
            .retries_unavailable(AdmissionRefusal::Unavailable)
            .await
        {
            return result;
        }
    }
}

#[allow(clippy::result_unit_err)]
pub fn write_disposition(
    result: Result<Option<UseDisposition>, DurabilityError>,
) -> Result<UseDisposition, ()> {
    match result {
        Ok(Some(disposition)) => Ok(disposition),
        Err(
            DurabilityError::Database(_)
            | DurabilityError::CommitOutcomeUnknown
            | DurabilityError::RootPassDeadlineExceeded,
        ) => {
            // A database failure during the mutation is not a gameplay refusal.
            // Keep the USE reserved for receipt reconciliation.
            Err(())
        }
        Ok(None) | Err(_) => Ok(UseDisposition::Rejected),
    }
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static STALL_EVENT_CRAFT_COMMIT: std::cell::Cell<bool>;
    /// Taken by the next event craft writer, which then finds this root's holder in use.
    pub static HOLD_EVENT_CRAFT_HOLDER: std::cell::RefCell<Option<crate::durability::DurabilityRoot>>;
}

#[cfg(any(test, feature = "test-support"))]
pub async fn test_event_craft_writer<F: std::future::Future>(writer: F) -> F::Output {
    if let Ok(Some(root)) = HOLD_EVENT_CRAFT_HOLDER.try_with(std::cell::RefCell::take) {
        let held = loop {
            match root.checkout_semantic_pass().checkout_outcome() {
                CheckoutOutcome::Acquired(pass) => break Some(pass),
                CheckoutOutcome::Busy(_) => {
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                }
                CheckoutOutcome::Failed(error) => {
                    eprintln!("event craft holder was not held: {error:?}");
                    break None;
                }
            }
        };
        let result = writer.await;
        if let Some(held) = held {
            let _ = held
                .run(|_holder, _deadline| Box::pin(async { Ok(()) }))
                .await;
        }
        return result;
    }
    if STALL_EVENT_CRAFT_COMMIT.try_with(|_| ()).is_err() {
        return writer.await;
    }
    let (result, reached) = crate::durability::with_stalled_commit_response(writer).await;
    let _ = STALL_EVENT_CRAFT_COMMIT.try_with(|withheld| withheld.set(reached));
    result
}

/// Crystal actions_holy_water.lua:48–55 emits this feedback after the conversion succeeds.
pub fn sacred_antler_feedback(
    native: &crate::content::native_gameplay::NativeGameplayState,
    used: &TypedDefinitionRef,
    target: &TypedDefinitionRef,
) -> Option<(&'static str, u16)> {
    let conversion = carried_cooking_conversion(native, used, target)?;
    if conversion.recipe != CONVERSION_FEEDBACK.recipe {
        return None;
    }
    Some((conversion.success_message()?, CONVERSION_FEEDBACK.effect))
}

pub async fn sculpture_tile(
    admission: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    actor: ExactActorRef,
) -> Option<crate::durability::item_mint::GroundPlacement> {
    let mut runtime = admission.runtime.lock().await;
    let at = oteryn_gameplay_dispatch_core::gameplay_transport::bundle_map_position::bundle_map_position(&mut runtime, admission.movement_cells(), actor)?;
    pinned_index(&runtime, admission.active_generation)?;
    let pin = runtime.content_pin();
    let position = crate::durability::map_item_mint_audit::map_item_spatial_position(
        u16::try_from(at.at.x).ok()?,
        u16::try_from(at.at.y).ok()?,
        i8::try_from(at.at.floor).ok()?,
    );
    Some(crate::durability::item_mint::GroundPlacement {
        spatial_position: position,
        corpse_ref: b"sculpture-craft-v1".to_vec(),
        map_revision: crate::map::overlay::map_revision(at.map.overlay.base()),
        content_revision: format!(
            "sha256:{}",
            pin.server_artifact_digest()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        ),
        native_room_placement_context: pin.frame_binding_digest().to_vec(),
    })
}

/// Decision used by the real I11 two-carried-item baking handler.
pub fn carried_ingredient_action_allowed(is_dead: bool, spell_idle: bool) -> bool {
    !is_dead && spell_idle
}

pub fn item_id(key: &str) -> Option<u16> {
    key.strip_prefix("oteryn:item.tibia.i")?.parse().ok()
}

/// Draw for the baitless dirty-water table, out of `DIRTY_LOOT_DRAW`.
pub fn dirty_loot_roll(
    source_digest: [u8; 32],
    session: crate::foundation::GameSessionId,
    command_id: u64,
    intent: &[u8],
) -> Option<u32> {
    let digest = Sha256::new()
        .chain_update(b"oteryn.fishing.dirty-loot.v1")
        .chain_update(session.as_bytes())
        .chain_update(command_id.to_be_bytes())
        .chain_update(intent)
        .finalize();
    let mut occurrence = [0; 16];
    occurrence.copy_from_slice(&digest[..16]);
    let draw = deterministic_decision_u64(
        &GameplayDecisionRoot::from_bytes(source_digest),
        DecisionOccurrenceId::from_bytes(occurrence),
        "fishing.dirty-loot",
        0,
    )
    .ok()?;
    u32::try_from(crate::spell::uniform_draw(
        draw,
        1,
        i64::from(oteryn_gameplay_items::fishing::DIRTY_LOOT_DRAW),
    ))
    .ok()
}

pub struct FishingRolls {
    pub catch: u32,
}

pub fn fishing_rolls(
    source_digest: [u8; 32],
    session: crate::foundation::GameSessionId,
    command_id: u64,
    intent: &[u8],
) -> Option<FishingRolls> {
    let digest = Sha256::new()
        .chain_update(b"oteryn.fishing.catch.v1")
        .chain_update(session.as_bytes())
        .chain_update(command_id.to_be_bytes())
        .chain_update(intent)
        .finalize();
    let mut occurrence = [0; 16];
    occurrence.copy_from_slice(&digest[..16]);
    let occurrence = DecisionOccurrenceId::from_bytes(occurrence);
    let root = GameplayDecisionRoot::from_bytes(source_digest);
    let catch = deterministic_decision_u64(&root, occurrence, "fishing.catch", 0).ok()?;
    Some(FishingRolls {
        catch: u32::try_from(crate::spell::uniform_draw(catch, 1, 100_000)).ok()?,
    })
}
