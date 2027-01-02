//! Core part of `gameplay_transport::timed_item_clock`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::timed_item::*;
use crate::durability::CheckoutOutcome;
use crate::durability::DurabilityError;
use crate::durability::character_equipment::EquipmentError;
use crate::durability::character_equipment::EquipmentSnapshot;
use crate::durability::character_equipment::EquippedItem;
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::item_timed_runtime::TimedRequest;
use crate::durability::item_timed_state::{TimedDefinitionFacts, TimedWriteError};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::GameSessionId;
use crate::spell::cast::EquippedWear;
use oteryn_gameplay_domain::domain::timed_item::TIMEDITEM0B_RL_02_AMBIGUOUS_BOUND_MS;
use std::collections::HashMap;

#[derive(Debug)]
pub enum ClockCheckpointError {
    Equipment(EquipmentError),
    WornImbuementRead(DurabilityError),
    Timed(TimedWriteError),
    Proficiency(CharacterProgressionError),
}

impl From<EquipmentError> for ClockCheckpointError {
    fn from(error: EquipmentError) -> Self {
        Self::Equipment(error)
    }
}

impl From<DurabilityError> for ClockCheckpointError {
    fn from(error: DurabilityError) -> Self {
        Self::Equipment(EquipmentError::Durability(error))
    }
}

impl From<TimedWriteError> for ClockCheckpointError {
    fn from(error: TimedWriteError) -> Self {
        Self::Timed(error)
    }
}

impl ClockCheckpointError {
    pub fn rejected(stage: &'static str) -> Self {
        EquipmentError::Rejected(stage).into()
    }

    pub fn durability(&self) -> Option<&DurabilityError> {
        match self {
            Self::Equipment(EquipmentError::Durability(error))
            | Self::WornImbuementRead(error)
            | Self::Timed(TimedWriteError::Unavailable(error))
            | Self::Proficiency(CharacterProgressionError::Unavailable(error)) => Some(error),
            Self::Equipment(_) | Self::Timed(_) | Self::Proficiency(_) => None,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn terminal_holder_busy(&self) -> bool {
        self.durability()
            .is_some_and(DurabilityError::is_holder_unavailable)
    }

    pub fn commit_unknown(&self) -> bool {
        matches!(
            self.durability(),
            Some(DurabilityError::CommitOutcomeUnknown)
        )
    }

    pub fn report(self) {
        match self {
            Self::Equipment(EquipmentError::Database(error)) => {
                super::report_checkout_failure(&error.into());
            }
            Self::Equipment(EquipmentError::Durability(error)) | Self::WornImbuementRead(error) => {
                super::report_checkout_failure(&error);
            }
            Self::Equipment(EquipmentError::Rejected(stage)) => {
                // The operator line ends a value at the first space.
                super::operator_event(&format!(
                    "event=equipment_clock_refused stage={}",
                    stage.replace(' ', "_")
                ))
            }
            Self::Timed(error) => {
                super::operator_event(&format!("event=equipment_clock_refused error={error}"))
            }
            Self::Proficiency(error) => {
                super::operator_event(&format!("event=equipment_clock_refused error={error}"))
            }
        }
    }

    pub fn classify<T>(result: Result<T, Self>) -> CheckoutOutcome<T, Self> {
        match result {
            Ok(value) => CheckoutOutcome::Acquired(value),
            Err(error) => {
                if let Some(busy) = error
                    .durability()
                    .and_then(crate::durability::classify_checkout_error)
                {
                    CheckoutOutcome::Busy(busy)
                } else {
                    CheckoutOutcome::Failed(error)
                }
            }
        }
    }
}

/// The list saves the wear of what only runs out by time. What has charges too is for the clock.
pub fn runs_out_by_time(definition: TimedDefinitionFacts) -> Option<TimedDefinitionFacts> {
    definition.full.charges().is_none().then_some(definition)
}

impl ItemClock {
    pub fn begin_pending(&mut self, request: TimedRequest, debit_at: u64, now_ms: u64) {
        self.pending = Some((request, debit_at));
        self.pending_until_ms.store(
            now_ms.saturating_add(TIMEDITEM0B_RL_02_AMBIGUOUS_BOUND_MS),
            std::sync::atomic::Ordering::Release,
        );
    }

    pub fn clear_pending(&mut self) {
        self.pending = None;
        self.pending_until_ms
            .store(0, std::sync::atomic::Ordering::Release);
    }

    pub fn qualified_wear(&self, item: [u8; 16]) -> Option<EquippedWear> {
        Some(EquippedWear::new(
            item,
            self.started_at_ms,
            self.deadline_ms?,
            self.pending_until_ms.clone(),
        ))
    }

    /// How long this worn item still lasts.
    fn time_left(&self, now_ms: u64) -> Option<u64> {
        let deadline = self.deadline_ms.filter(|_| !self.retired)?;
        Some(deadline.saturating_sub(now_ms))
    }
}

impl super::AdmissionOwners<'_, '_, '_> {
    /// The time left of an item that `session` wears. The store has it only since the last save.
    /// `None` also while a checkpoint has the clocks: a look does not wait for one.
    pub fn worn_time_left(&self, session: GameSessionId, item: [u8; 16]) -> Option<u64> {
        let clocks = self.states.timed_items.sessions.try_lock().ok()?;
        clocks
            .get(&session)?
            .items
            .get(&item)?
            .time_left(clock_ms(self))
    }

    pub async fn transfer_activity_equipment_clocks(
        &self,
        destination: &Self,
        old: GameSessionId,
        new: GameSessionId,
    ) {
        let mut source_items = self.states.timed_items.sessions.lock().await;
        let mut destination_items = destination.states.timed_items.sessions.lock().await;
        if let Some(clock) = source_items.remove(&old) {
            destination_items.insert(new, clock);
        }
        drop(destination_items);
        drop(source_items);
        let weapons = &self.states.timed_items.weapon_charges;
        weapons.follow(old, &destination.states.timed_items.weapon_charges, new);
        let clock = self.states.timed_items.imbuement_clocks().remove(&old);
        if let Some(mut clock) = clock {
            let destination = &destination.states.timed_items;
            let mut clocks = destination.imbuement_clocks();
            clock.revision = destination.next_imbuement_revision();
            clocks.insert(new, clock);
        }
    }

    pub async fn read_clock_channel_equipment(
        &self,
        fence: CurrentCharacterItemFence,
        digest: [u8; 32],
    ) -> Result<EquipmentSnapshot, ClockCheckpointError> {
        let read = self
            .root
            .read_movement_equipment(self.character, self.holder, &fence, digest)
            .await?;
        (read.fence() == &fence && read.equipment().content_digest == digest)
            .then(|| {
                let worn = &self.states.owner_copies;
                worn.wears(fence.game_session_id, read.equipment().clone())
            })
            .ok_or_else(|| ClockCheckpointError::rejected("equipment fence changed"))
    }
}

pub fn clock_ms(owner: &super::AdmissionOwners<'_, '_, '_>) -> u64 {
    owner.owner_now().get() / 1_000
}

pub fn track_item<'a>(
    items: &'a mut HashMap<[u8; 16], ItemClock>,
    item: &EquippedItem,
    session: GameSessionId,
    now: u64,
    root: &crate::durability::DurabilityRoot,
    full_ms: u64,
) -> &'a mut ItemClock {
    let placement = item.wear.map(|wear| wear.placement);
    let lane = items.entry(item.item_instance_id).or_default();
    if lane.deadline_ms.is_none() && lane.pending.is_none() && !lane.retired
        || lane.placement != placement
    {
        let at_ms = item
            .wear
            .filter(|wear| wear.placement_session.as_ref() == Some(session.as_bytes()))
            .and_then(|wear| root.equipment_placement_age_ms(wear))
            .map_or(now, |age| now.saturating_sub(age));
        let remaining = item
            .wear
            .and_then(|wear| wear.stored_remaining_ms)
            .unwrap_or(Some(full_ms));
        *lane = ItemClock {
            placement,
            started_at_ms: at_ms,
            deadline_ms: remaining.map(|ms| at_ms.saturating_add(ms)),
            at_ms,
            ..ItemClock::default()
        };
    }
    lane
}

impl super::AdmissionOwners<'_, '_, '_> {
    pub fn prepare_equipped_wear(
        &self,
        session: GameSessionId,
        equipment: &EquipmentSnapshot,
        native: &crate::content::native_gameplay::NativeGameplayState,
    ) -> Option<Vec<EquippedWear>> {
        let timed = equipment
            .items
            .iter()
            .filter_map(|item| {
                let definition = facts(native, &item.definition)?.0;
                let full = definition.full.remaining_ms()?;
                Some((item, definition, full))
            })
            .collect::<Vec<_>>();
        let now = clock_ms(self);
        let mut clocks = self.states.timed_items.sessions.try_lock().ok()?;
        let clock = if timed.is_empty() {
            let Some(clock) = clocks.get_mut(&session) else {
                return Some(Vec::new());
            };
            clock
        } else {
            clocks.entry(session).or_default()
        };
        let wear = timed
            .into_iter()
            .filter_map(|(item, definition, full)| {
                let lane = track_item(&mut clock.items, item, session, now, self.root, full);
                if lane.retired {
                    None
                } else {
                    // The list saves this wear from its first moment on.
                    lane.runs_out = runs_out_by_time(definition);
                    lane.qualified_wear(item.item_instance_id)
                }
            })
            .collect();
        Some(wear)
    }
}

#[test]
fn a_worn_item_lasts_until_its_deadline() {
    let mut worn = ItemClock {
        deadline_ms: Some(1_200_000),
        ..ItemClock::default()
    };
    assert_eq!(worn.time_left(1_000), Some(1_199_000));
    assert_eq!(worn.time_left(1_200_001), Some(0));
    worn.retired = true;
    assert_eq!(worn.time_left(1_000), None);
    assert_eq!(ItemClock::default().time_left(0), None);
}
