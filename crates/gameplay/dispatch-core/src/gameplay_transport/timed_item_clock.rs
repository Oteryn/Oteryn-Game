//! Core part of `gameplay_transport::timed_item_clock`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::timed_item::*;
use crate::durability::CheckoutOutcome;
use crate::durability::DurabilityError;
use crate::durability::character_equipment::EquipmentError;
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::item_timed_runtime::TimedRequest;
use crate::durability::item_timed_state::TimedWriteError;
use crate::spell::cast::EquippedWear;
use oteryn_gameplay_domain::domain::timed_item::TIMEDITEM0B_RL_02_AMBIGUOUS_BOUND_MS;
use sha2::Digest;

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
}
