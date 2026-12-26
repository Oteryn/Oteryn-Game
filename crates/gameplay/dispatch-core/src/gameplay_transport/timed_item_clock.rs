//! Core part of `gameplay_transport::timed_item_clock`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::CheckoutOutcome;
use crate::durability::DurabilityError;
use crate::durability::character_equipment::EquipmentError;
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::item_timed_state::TimedWriteError;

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
