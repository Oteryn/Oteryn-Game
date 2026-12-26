//! What an observer sees of the requested players.
use super::*;
use crate::content::native_gameplay::NativeCosmeticsView;
use crate::domain::appearance::Sex;
use crate::durability::character_appearance::AppearanceChangeRequest;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use oteryn_protocol_oteryn::appearance as wire;
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub struct Observation {
    pub catalogue: wire::Catalogue,
    pub bindings: Vec<wire::Binding>,
    /// Requested entities deliberately omitted while their appearance is unobservable.
    pub skipped: Vec<wire::EntityRef>,
}

pub struct PreparedChange {
    pub command: u64,
    pub change: wire::Change,
    pub fence: CurrentCharacterGameplayFence,
    pub request: AppearanceChangeRequest,
    pub sex: Sex,
    pub content: NativeCosmeticsView,
}

#[derive(Default)]
pub struct AppearanceCommands(
    pub std::sync::Mutex<BTreeMap<GameSessionId, PreparedChange>>,
    pub std::sync::Mutex<BTreeMap<GameSessionId, u64>>,
);

impl AppearanceCommands {
    #[cfg(any(test, feature = "test-support"))]
    pub fn prepared_for_test(&self, session: GameSessionId) -> bool {
        self.0
            .lock()
            .is_ok_and(|commands| commands.contains_key(&session))
    }

    pub fn forget(&self, session: GameSessionId) {
        if let Ok(mut commands) = self.0.lock() {
            commands.remove(&session);
        }
        self.settle_projection(session, u64::MAX);
    }

    pub fn remember_projection(&self, session: GameSessionId, command: u64) {
        if let Ok(mut projections) = self.1.lock() {
            projections
                .entry(session)
                .and_modify(|pending| *pending = (*pending).max(command))
                .or_insert(command);
        }
    }

    pub fn settle_projection(&self, session: GameSessionId, command: u64) {
        if let Ok(mut projections) = self.1.lock()
            && projections
                .get(&session)
                .is_some_and(|pending| *pending <= command)
        {
            projections.remove(&session);
        }
    }

    pub fn settle(&self, session: GameSessionId, command: u64) {
        if let Ok(mut commands) = self.0.lock()
            && commands
                .get(&session)
                .is_some_and(|pending| pending.command == command)
        {
            commands.remove(&session);
        }
    }
}
