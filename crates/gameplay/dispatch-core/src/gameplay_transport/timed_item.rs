//! Core part of `gameplay_transport::timed_item`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::furniture_catalog::WRAP_TRANSFORMS;
pub use super::timed_item_content::facts;
use crate::content::ReferenceItemField as F;
use crate::content::item_ref::ItemDefinitionIndex;
use crate::content::native_gameplay::NativeGameplayState;
use crate::domain::hireling::catalogue::DECORATION_KIT_ITEM_ID;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_timed_runtime::TimedRequest;
use crate::foundation::GameSessionId;
use std::collections::HashMap;
use std::collections::HashSet;
use std::num::NonZeroU32;

#[derive(Default)]
pub struct TimedRuntime {
    imbuements: super::imbuement_clock::ImbuementClocks,
    imbuement_revision: std::sync::atomic::AtomicU64,
    pub magic_converters: tokio::sync::Mutex<HashMap<GameSessionId, MagicConverterClock>>,
    pub sessions: tokio::sync::Mutex<HashMap<GameSessionId, SessionClock>>,
    pub next_tick_ms: std::sync::atomic::AtomicU64,
    refusal_rows: std::sync::Mutex<Option<TimedRowEligibility>>,
    pub weapon_charges: super::weapon_charge::WeaponCharges,
}

// Cache on the Channel owner and replace the set if its active generation changes.
pub struct TimedRowEligibility {
    pub digest: [u8; 32],
    without_timed_rows: HashSet<NonZeroU32>,
}

impl TimedRuntime {
    pub fn can_have_timed_row(
        &self,
        native: &NativeGameplayState,
        definition: &TypedDefinitionRef,
    ) -> bool {
        let Some(index) = native.item_index() else {
            return true;
        };
        let Some(reference) = index.definition_ref(
            &definition.family,
            &definition.production_key,
            &definition.revision_ref,
        ) else {
            return true;
        };
        let Ok(mut eligibility) = self.refusal_rows.lock() else {
            return true;
        };
        if eligibility
            .as_ref()
            .is_none_or(|cached| cached.digest != native.source_digest())
        {
            *eligibility = Some(TimedRowEligibility::from_native(native, index));
        }
        eligibility
            .as_ref()
            .is_none_or(|cached| !cached.without_timed_rows.contains(&reference))
    }
}

impl TimedRowEligibility {
    fn from_native(native: &NativeGameplayState, index: &ItemDefinitionIndex) -> Self {
        let mut without_timed_rows = HashSet::new();
        let mut transform_targets = HashSet::new();
        for profile in native.item_profiles() {
            let source = &profile.production_definition;
            let semantics = &profile.semantics;
            if semantics.temporal == F::NotApplicable
                && semantics.charges == F::NotApplicable
                && let Some(reference) = index.definition_ref(
                    &source.family,
                    &source.production_key,
                    &source.revision_ref,
                )
            {
                without_timed_rows.insert(reference);
            }
            // A same-instance transform can retain a timed row under an untimed definition.
            if let F::Known(temporal) = &semantics.temporal
                && let F::Known(target) = &temporal.decay_target
            {
                transform_targets.extend(index.definition_ref(
                    "Item",
                    &target.key,
                    &target.revision,
                ));
            }
            if let F::Known(transforms) = &semantics.use_transform {
                transform_targets.extend(transforms.targets.iter().filter_map(|entry| {
                    let F::Known(target) = &entry.target else {
                        return None;
                    };
                    index.definition_ref("Item", &target.key, &target.revision)
                }));
            }
        }
        // House wraps also change the definition in place. Their outputs come from the
        // furniture catalogue and the shared decoration kit used by the native wrap route.
        let wrap_targets: HashSet<_> = std::iter::once(DECORATION_KIT_ITEM_ID)
            .chain(WRAP_TRANSFORMS.iter().map(|&(_, _, target)| target))
            .collect();
        for target in wrap_targets {
            let key = format!("oteryn:item.tibia.i{target}");
            if let Some(revision) = index.revision(&key) {
                transform_targets.extend(index.definition_ref("Item", &key, revision));
            }
        }
        without_timed_rows.retain(|reference| !transform_targets.contains(reference));
        Self {
            digest: native.source_digest(),
            without_timed_rows,
        }
    }
}

impl TimedRuntime {
    /// The caller holds the same lane and runtime guard as the custody commit
    /// and has already acquired the equipment clocks without waiting on SQL.
    pub fn transfer_house_clocks(
        &self,
        equipment: &mut HashMap<GameSessionId, SessionClock>,
        source: GameSessionId,
        destination: GameSessionId,
    ) {
        if let Some(clock) = equipment.remove(&source) {
            equipment.insert(destination, clock);
        }
        self.weapon_charges
            .follow(source, &self.weapon_charges, destination);
        let mut imbuements = self.imbuement_clocks();
        if let Some(clock) = imbuements.remove(&source) {
            imbuements.insert(destination, clock);
        }
    }

    pub fn imbuement_clocks(
        &self,
    ) -> std::sync::MutexGuard<'_, HashMap<GameSessionId, super::imbuement_clock::ImbuementClock>>
    {
        self.imbuements
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn imbuement_clock_handle(&self) -> super::imbuement_clock::ImbuementClocks {
        self.imbuements.clone()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn imbuement_clocks_available(&self) -> bool {
        self.imbuements.try_lock().is_ok()
    }

    pub fn next_imbuement_revision(&self) -> u64 {
        self.imbuement_revision
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    }
}

/// A session whose player switched a magic gold converter on (Canary keeps a per-player loop).
pub struct MagicConverterClock {
    /// The switching transaction; a later switch-on never reuses an earlier tick command.
    pub nonce: [u8; 16],
    pub serial: u64,
    pub refused: Option<([u8; 16], [u8; 16])>,
    /// The upgrade asked for under `serial` whose outcome is not known yet.
    pub pending: Option<ConverterUpgrade>,
}

/// One upgrade of the owner tick. Its receipt answers for exactly these items, so a tick that
/// resumes it asks for the same ones, whatever the player carries by then.
#[derive(Clone)]
pub struct ConverterUpgrade {
    pub source: [u8; 16],
    pub exchange: oteryn_gameplay_economy::coin_exchange::CoinExchange,
    pub converter: [u8; 16],
    pub facts: crate::durability::item_timed_state::TimedDefinitionFacts,
}

#[derive(Default)]
pub struct SessionClock {
    pub recent: [Option<u64>; 5],
    pub items: HashMap<[u8; 16], ItemClock>,
    pub refresh_equipment: bool,
    pub equipment_move_refresh_pending: bool,
    /// The commands whose equip lost the answer of its COMMIT. The one-shot effect of such an
    /// equip is still owed; the recovery that finds its receipt takes the entry and applies it.
    pub owed_equip_effects: Vec<u64>,
    pub serial: u64,
    /// Who the wear is saved for through the list. `None` in a House.
    pub listed: Option<crate::durability::item_transfer::CurrentCharacterItemFence>,
}

#[derive(Default)]
pub struct ItemClock {
    /// What the list has to know of an item that only runs out by time.
    pub runs_out: Option<crate::durability::item_timed_state::TimedDefinitionFacts>,
    pub placement: Option<[u8; 16]>,
    pub retired: bool,
    pub regeneration: Option<oteryn_gameplay_progression::regeneration::WornRegeneration>,
    pub started_at_ms: u64,
    pub deadline_ms: Option<u64>,
    pub at_ms: u64,
    pub pending: Option<(TimedRequest, u64)>,
    pub pending_until_ms: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

impl ItemClock {
    /// The last `by_ms` passed in a hold and wear nothing.
    pub fn shift_held_time(&mut self, by_ms: u64, now_ms: u64) {
        let by_ms = by_ms.min(now_ms.saturating_sub(self.at_ms));
        self.started_at_ms = self.started_at_ms.saturating_add(by_ms).min(now_ms);
        self.at_ms = self.at_ms.saturating_add(by_ms);
        if let Some(deadline) = &mut self.deadline_ms {
            *deadline = deadline.saturating_add(by_ms);
        }
        if let Some((_, debited_at)) = &mut self.pending {
            *debited_at = debited_at.saturating_add(by_ms).min(now_ms);
        }
    }
}

impl SessionClock {
    /// Whether the effect of `command`'s equip is still owed. Only the first caller gets `true`.
    pub fn take_owed_equip_effect(&mut self, command: u64) -> bool {
        let before = self.owed_equip_effects.len();
        self.owed_equip_effects.retain(|owed| *owed != command);
        self.owed_equip_effects.len() < before
    }

    pub fn settle_pending_use(
        &mut self,
        transaction: [u8; 16],
        binding: [u8; 32],
        committed: bool,
    ) {
        for lane in self.items.values_mut() {
            if let Some((request, at)) = &lane.pending
                && request.transaction_id == transaction
                && request.binding == binding
            {
                if committed {
                    lane.at_ms = *at;
                }
                lane.clear_pending();
            }
        }
    }
}
