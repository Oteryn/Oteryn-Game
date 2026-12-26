//! Core part of `gameplay_transport::house_transfer::admission::source_progression`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::super::super::house_query::host::AdmissionRefusal;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::AdmissionOwners;

impl AdmissionOwners<'_, '_, '_> {
    /// Called only after the parent proves the real committed destination ack.
    /// These maps contain projection data, never session, lease or write grants.
    /// Lock all owners before moving anything; an unknown lock leaves them intact.
    pub fn move_house_source_progression(
        &self,
        source: GameSessionId,
        destination: GameSessionId,
    ) -> Result<(), AdmissionRefusal> {
        if source == destination {
            return Err(AdmissionRefusal::Rejected);
        }
        let mut progression = self
            .states
            .progression_sessions
            .lock()
            .map_err(|_| AdmissionRefusal::Unavailable)?;
        let mut quests = self
            .states
            .quest_sessions
            .lock()
            .map_err(|_| AdmissionRefusal::Unavailable)?;
        let mut wheel = self
            .states
            .wheel_sessions
            .lock()
            .map_err(|_| AdmissionRefusal::Unavailable)?;
        let mut atelier = self
            .states
            .atelier_sessions
            .lock()
            .map_err(|_| AdmissionRefusal::Unavailable)?;
        let mut proficiencies = self
            .states
            .proficiencies
            .lock()
            .map_err(|_| AdmissionRefusal::Unavailable)?;
        // An already moved source is idempotent. Never overwrite another
        // destination's independently installed data with an old source copy.
        if (progression.contains_key(&source) && progression.contains_key(&destination))
            || (quests.contains_key(&source) && quests.contains_key(&destination))
            || (wheel.contains_key(&source) && wheel.contains_key(&destination))
            || (atelier.contains_key(&source) && atelier.contains_key(&destination))
            || (proficiencies.contains_key(&source) && proficiencies.contains_key(&destination))
            || proficiencies
                .get(&source)
                .is_some_and(|state| state.checkpoint.is_some())
        {
            return Err(AdmissionRefusal::Unavailable);
        }
        if let Some(data) = progression.remove(&source) {
            progression.insert(destination, data);
        }
        if let Some(data) = quests.remove(&source) {
            quests.insert(destination, data);
        }
        if let Some(data) = wheel.remove(&source) {
            wheel.insert(destination, data);
        }
        if let Some(data) = atelier.remove(&source) {
            atelier.insert(destination, data);
        }
        if let Some(data) = proficiencies.remove(&source) {
            proficiencies.insert(destination, data);
        }
        Ok(())
    }

    /// The recovery caller proves the immutable handoff source and has already
    /// installed the current destination observations. Retire only data left by
    /// a surviving process; the old command namespace has its own owner.
    pub fn cleanup_house_source_progression(
        &self,
        source: GameSessionId,
        destination: GameSessionId,
    ) -> Result<(), AdmissionRefusal> {
        if source == destination {
            return Err(AdmissionRefusal::Rejected);
        }
        let mut progression = self
            .states
            .progression_sessions
            .lock()
            .map_err(|_| AdmissionRefusal::Unavailable)?;
        let mut quests = self
            .states
            .quest_sessions
            .lock()
            .map_err(|_| AdmissionRefusal::Unavailable)?;
        let mut wheel = self
            .states
            .wheel_sessions
            .lock()
            .map_err(|_| AdmissionRefusal::Unavailable)?;
        let mut atelier = self
            .states
            .atelier_sessions
            .lock()
            .map_err(|_| AdmissionRefusal::Unavailable)?;
        let mut proficiencies = self
            .states
            .proficiencies
            .lock()
            .map_err(|_| AdmissionRefusal::Unavailable)?;
        if proficiencies
            .get(&source)
            .is_some_and(|state| state.checkpoint.is_some())
        {
            return Err(AdmissionRefusal::Unavailable);
        }
        progression.remove(&source);
        quests.remove(&source);
        wheel.remove(&source);
        atelier.remove(&source);
        proficiencies.remove(&source);
        Ok(())
    }
}
