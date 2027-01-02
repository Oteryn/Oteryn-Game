//! CRAFT-1: existing bounded USE/use-with → current map station → atomic item owner.

pub mod conversion;
pub mod dispenser;
pub mod enchanting;
pub mod harvest;
pub mod planting;
pub mod skinning;
pub mod terrain;
pub mod thornfire;

use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_use::{ItemUseError, ItemUseInventory};
use crate::durability::{CheckoutOutcome, CheckoutResult, DurabilityError, HolderBusy};
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseOutcome;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_craft::FishingTry;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index;
use oteryn_gameplay_items::item_craft::carried_cooking_conversion_with_quantity;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::item_craft::{
    retry_busy, retry_item_use_holder,
};

/// What the player sees after one recipe on two carried items.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConversionFeedback {
    pub recipe: String,
    /// The magic effect on the player.
    pub effect: u16,
    /// None takes the success text of the recipe.
    #[serde(default)]
    pub message: Option<String>,
}

/// The document holds one row, or a list of rows.
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum FeedbackRows {
    One(ConversionFeedback),
    Many(Vec<ConversionFeedback>),
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
pub static CONVERSION_FEEDBACK: std::sync::LazyLock<Vec<ConversionFeedback>> =
    std::sync::LazyLock::new(|| {
        feedback_rows(include_str!(
            "../../../../../content/craft/conversion-feedback.json"
        ))
        .expect("invalid embedded craft/conversion-feedback.json")
    });

fn feedback_rows(document: &str) -> Result<Vec<ConversionFeedback>, String> {
    let rows = match serde_json::from_str(document).map_err(|error| error.to_string())? {
        FeedbackRows::One(row) => vec![row],
        FeedbackRows::Many(rows) => rows,
    };
    let mut recipes = std::collections::BTreeSet::new();
    for row in &rows {
        if row.recipe.is_empty()
            || !(1..=255).contains(&row.effect)
            || row
                .message
                .as_ref()
                .is_some_and(|text| text.trim().is_empty())
            || !recipes.insert(&row.recipe)
        {
            return Err(format!("invalid craft feedback for {}", row.recipe));
        }
    }
    Ok(rows)
}

#[cfg(test)]
#[test]
fn loads_conversion_feedback() {
    assert!(!CONVERSION_FEEDBACK.is_empty());
}

#[cfg(test)]
#[test]
fn craft_feedback_is_one_row_or_a_list_with_one_row_for_each_recipe() -> Result<(), String> {
    let one = feedback_rows(r#"{"recipe": "a", "effect": 15}"#)?;
    assert!(matches!(one.as_slice(), [row] if row.message.is_none() && row.effect == 15));
    let two = feedback_rows(
        r#"[{"recipe": "a", "effect": 15}, {"recipe": "b", "effect": 3, "message": "Done."}]"#,
    )?;
    assert!(matches!(two.as_slice(), [_, row] if row.message.as_deref() == Some("Done.")));
    for bad in [
        r#"[{"recipe": "a", "effect": 15}, {"recipe": "a", "effect": 3}]"#,
        r#"[{"recipe": "", "effect": 15}]"#,
        r#"[{"recipe": "a", "effect": 0}]"#,
        r#"[{"recipe": "a", "effect": 256}]"#,
        r#"[{"recipe": "a", "effect": 15, "message": " "}]"#,
        r#"{"recipe": "a", "effect": 15, "sound": 1}"#,
    ] {
        assert!(feedback_rows(bad).is_err(), "{bad}");
    }
    Ok(())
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

/// Text and magic effect for the player after the craft of `used` on so many of `target`, as
/// Crystal actions_holy_water.lua:48–55 and actions_star_herb.lua:9–13 give them.
pub fn carried_craft_feedback(
    native: &crate::content::native_gameplay::NativeGameplayState,
    used: &TypedDefinitionRef,
    target: &TypedDefinitionRef,
    quantity: u32,
) -> Option<(&'static str, u16)> {
    let conversion =
        carried_cooking_conversion_with_quantity(native, used, target, None, quantity)?.conversion;
    let row = CONVERSION_FEEDBACK
        .iter()
        .find(|row| row.recipe == conversion.recipe)?;
    let message = match &row.message {
        Some(text) => text.as_str(),
        None => conversion
            .success_message()
            .filter(|text| !text.is_empty())?,
    };
    Some((message, row.effect))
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
