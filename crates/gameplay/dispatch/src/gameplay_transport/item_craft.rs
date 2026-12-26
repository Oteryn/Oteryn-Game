//! CRAFT-1: existing bounded USE/use-with → current map station → atomic item owner.

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ConversionFeedback {
    recipe: String,
    effect: u16,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static CONVERSION_FEEDBACK: std::sync::LazyLock<ConversionFeedback> =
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

use super::connection::{FreshAdmissionAuthority, UseCommand, UseOutcome};
use super::item_ref_admission::{NativeItemWeights, pinned_index};
use super::item_view::{ItemKey, SessionItemView};
use super::{AdmissionRefusal, AdmissionRetryBudget, ComposedFreshAdmission};
use crate::durability::item_craft::{
    CRUSHER_KEY, GroundSculpture, ItemCraftRequest, SculptureGroundTarget,
};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_use::{ItemUseError, ItemUseInventory};
use crate::durability::{CheckoutOutcome, CheckoutResult, DurabilityError, HolderBusy};
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use crate::map::view::{self, MapEntryKey, MapFacts};
use oteryn_gameplay_items::item_craft::carried_cooking_conversion;
use oteryn_gameplay_progression::hit_training::{FISHING_TRIES_PER_USE, SkillFamily};
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;
use oteryn_protocol_oteryn::world_map::MapDefinition;
use oteryn_protocol_oteryn::world_object::{MapUseTarget, UseDisposition, UseIntent, UseTarget};
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Default)]
struct CraftAttempt {
    busy: Option<HolderBusy>,
    fishing_try: Option<Arc<FishingTry>>,
}

pub(super) struct FishingTry {
    at: u64,
    credited: AtomicBool,
}

enum CraftInventoryError {
    Busy,
    Failed,
}

impl CraftInventoryError {
    fn use_outcome(self) -> Option<UseOutcome> {
        match self {
            Self::Busy => None,
            Self::Failed => Some(UseOutcome::rejected()),
        }
    }
}

impl CraftAttempt {
    fn inventory(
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
                crate::gameplay_transport::operator_event(&format!(
                    "event=holder_checkout_failed error={error:?}"
                ));
                Err(CraftInventoryError::Failed)
            }
        }
    }
}

mod dispenser;
#[cfg(test)]
pub(in crate::gameplay_transport) use dispenser::{
    DISPENSER_ACK_BARRIER, DISPENSER_COLLISION_BARRIER,
};
pub(super) mod enchanting;
mod harvest;
pub(super) use harvest::OwedOpenings;
mod planting;
pub(super) mod rope;
mod skinning;
#[cfg(test)]
pub(super) use skinning::FAIL_SKINNING_PROJECTION;
pub(super) mod terrain;
mod thornfire;

#[cfg(test)]
tokio::task_local! {
    pub(super) static HARVEST_INITIAL_READ_BARRIER: std::sync::Arc<tokio::sync::Barrier>;
    pub(super) static CRAFT_RECEIPT_BARRIER: std::cell::RefCell<Option<std::sync::Arc<tokio::sync::Barrier>>>;
    pub(super) static FISHING_CHECKOUT_BARRIER: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
    pub(super) static FISHING_CREDIT_ATTEMPTS: std::cell::Cell<u32>;
}

pub(super) async fn dispatch<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    command: UseCommand,
    intent: UseIntent,
    view: Option<&SessionItemView>,
) -> Option<UseOutcome> {
    let source = match intent.target {
        UseTarget::Item(handle) => view.and_then(|v| v.resolve(handle)),
        _ => None,
    };
    let target = match &intent.use_with_map_item {
        Some(MapUseTarget::Item(handle)) => view.and_then(|v| v.resolve(*handle)),
        _ => None,
    };
    authority
        .use_craft(actor, command, intent, source, target)
        .await
}

pub(super) async fn retry_item_use_holder<T>(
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
async fn retry_busy<T>(
    retry: &AdmissionRetryBudget<'_>,
    mut operation: impl AsyncFnMut() -> Result<T, DurabilityError>,
) -> Result<T, DurabilityError> {
    loop {
        let result = operation().await;
        if !result
            .as_ref()
            .is_err_and(|error| super::checkout_outcome(error).is_some())
            || !retry
                .retries_unavailable(AdmissionRefusal::Unavailable)
                .await
        {
            return result;
        }
    }
}

fn write_disposition(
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

#[cfg(test)]
tokio::task_local! {
    pub(super) static STALL_EVENT_CRAFT_COMMIT: std::cell::Cell<bool>;
    /// Taken by the next event craft writer, which then finds this root's holder in use.
    pub(super) static HOLD_EVENT_CRAFT_HOLDER: std::cell::RefCell<Option<crate::durability::DurabilityRoot>>;
}

#[cfg(test)]
pub(super) async fn test_event_craft_writer<F: std::future::Future>(writer: F) -> F::Output {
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

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn use_cooking_conversion(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Option<UseOutcome> {
        if matches!(
            intent.use_with_map_item.as_ref(),
            Some(MapUseTarget::Item(_))
        ) {
            match self
                .use_carried_quest_item_targeted(actor, command, &intent, source, target)
                .await
            {
                Ok(Some(outcome)) => return Some(outcome),
                Ok(None) => {}
                Err(()) => return None,
            }
        }
        match self
            .use_carried_quest_recipe(actor, command, &intent, source, target)
            .await
        {
            Ok(Some(outcome)) => return Some(outcome),
            Ok(None) => {}
            Err(()) => return None,
        }
        if matches!(target, Some(ItemKey::MapAdded(_))) {
            match self
                .use_quest_tool_object(actor, command, &intent, source, target)
                .await
            {
                Ok(Some(outcome)) => return Some(outcome),
                Ok(None) => {}
                Err(()) => return None,
            }
        }
        if let Some(outcome) = self
            .use_shared_callback_handle(actor, command, source, target, Some(&intent))
            .await
        {
            return Some(outcome);
        }
        match self
            .use_dispenser(actor, command, &intent, source, target)
            .await
        {
            Ok(Some(outcome)) => return Some(outcome),
            Ok(None) => {}
            Err(()) => return None,
        }
        match self
            .use_skinning(actor, command, &intent, source, target)
            .await
        {
            Ok(Some(outcome)) => return Some(outcome),
            Ok(None) => {}
            Err(()) => return None,
        }
        match self
            .use_planting(actor, command, &intent, source, target)
            .await
        {
            Ok(Some(outcome)) => return Some(outcome),
            Ok(None) => {}
            Err(()) => return None,
        }
        self.mark_use_receipt(command, Some(super::session_ingress::UseReceipt::Craft));
        if let Some(result) = self
            .use_enchanting(actor, command, &intent, source, target)
            .await
        {
            return result;
        }
        self.mark_use_receipt(command, None);
        match self
            .use_soulpit_obelisk(actor, command, &intent, source, target)
            .await
        {
            Ok(Some(outcome)) => return Some(outcome),
            Ok(None) => {}
            Err(()) => return None,
        }
        match self
            .use_soul_core(actor, command, &intent, source, target)
            .await
        {
            Ok(Some(outcome)) => return Some(outcome),
            Ok(None) => {}
            Err(()) => return None,
        }
        self.mark_use_receipt(command, None);
        match self
            .use_rope_tool(actor, command, &intent, source, target)
            .await
        {
            Ok(Some(outcome)) => return Some(outcome),
            Ok(None) => {}
            Err(rope::RopeUseError::Preflight) => return Some(UseOutcome::rejected()),
            // Still busy after the bounded holder FIFO wait; nothing was committed.
            Err(rope::RopeUseError::HolderBusy(busy)) => {
                super::park_command(busy);
                return None;
            }
            Err(rope::RopeUseError::OutcomeUnknown) => return None,
        }
        match self
            .use_terrain_tool(actor, command, &intent, source, target)
            .await
        {
            Ok(Some(outcome)) => return Some(outcome),
            Ok(None) => {}
            Err(()) => return None,
        }
        let budget = AdmissionRetryBudget::for_command(self.root);
        loop {
            let mut attempt = CraftAttempt::default();
            let outcome = self
                .use_cooking_conversion_once(actor, command, &intent, source, target, &mut attempt)
                .await;
            if attempt.busy.is_none()
                || outcome
                    .as_ref()
                    .is_some_and(|result| result.disposition == UseDisposition::Committed)
            {
                if outcome.is_some()
                    && let Some(attempt) = attempt.fishing_try
                {
                    self.credit_fishing_try(actor, command.game_session_id, &attempt)
                        .await;
                }
                return outcome;
            }
            if !budget
                .retries_unavailable(AdmissionRefusal::Unavailable)
                .await
            {
                if let Some(busy) = attempt.busy {
                    super::park_command(busy);
                }
                return None;
            }
        }
    }

    pub(super) async fn credit_fishing_try(
        &self,
        actor: ExactActorRef,
        session: crate::foundation::GameSessionId,
        attempt: &FishingTry,
    ) {
        let Some(native) = self
            .active_generation
            .and_then(|generation| generation.native_gameplay())
        else {
            return;
        };
        let mut due = Vec::new();
        {
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            if attempt.credited.swap(true, Ordering::Relaxed) {
                return;
            }
            #[cfg(test)]
            let _ = FISHING_CREDIT_ATTEMPTS.try_with(|count| count.set(count.get() + 1));
            super::attack::skill_training::train_hit(
                &mut states,
                &runtime,
                native.training_formula(),
                actor,
                session,
                SkillFamily::Fishing,
                attempt.at.max(self.owner_now().get()),
                |_| FISHING_TRIES_PER_USE,
                &mut due,
            );
        }
        self.save_trained_levels(due).await;
    }
}

include!("item_craft/conversion.rs");

/// Crystal actions_holy_water.lua:48–55 emits this feedback after the conversion succeeds.
fn sacred_antler_feedback(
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

async fn sculpture_tile(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
) -> Option<crate::durability::item_mint::GroundPlacement> {
    let mut runtime = admission.runtime.lock().await;
    let at = super::bundle_map_position(&mut runtime, admission.movement_cells(), actor)?;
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
pub(super) fn carried_ingredient_action_allowed(is_dead: bool, spell_idle: bool) -> bool {
    !is_dead && spell_idle
}

fn item_id(key: &str) -> Option<u16> {
    key.strip_prefix("oteryn:item.tibia.i")?.parse().ok()
}

pub(in crate::gameplay_transport) use crate::durability::item_craft::gathering_roll;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "item_craft_crystal_parity_tests.rs"]
mod crystal_parity_tests;
/// Draw for the baitless dirty-water table, out of `DIRTY_LOOT_DRAW`.
pub(super) fn dirty_loot_roll(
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

pub(super) struct FishingRolls {
    pub(super) catch: u32,
}

pub(super) fn fishing_rolls(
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
