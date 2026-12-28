//! Core part of `gameplay_transport::grizzly_boss`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::quest_state::QuestCause;
use crate::durability::quest_state::grizzly_boss::GrizzlyBossEntry;
use crate::durability::quest_state::grizzly_boss::GrizzlyBossEntryContext;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::MovementPositionSnapshot;
use std::collections::HashMap;
use std::collections::HashSet;
use std::sync::Mutex;

#[derive(Clone)]
pub struct Pending {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub origin: MovementPositionSnapshot,
    pub entered: MovementPositionSnapshot,
    pub cause: QuestCause,
    pub context: GrizzlyBossEntryContext,
}

#[derive(Default)]
pub struct GrizzlyBossSessions {
    pub pending: Mutex<HashMap<GameSessionId, Pending>>,
    pub checked: Mutex<HashSet<GameSessionId>>,
    pub returns: Mutex<HashMap<GameSessionId, (ExactActorRef, GrizzlyBossEntry)>>,
}

impl GrizzlyBossSessions {
    pub fn has_pending(&self, session: GameSessionId) -> bool {
        self.pending
            .lock()
            .map_or(true, |records| records.contains_key(&session))
            || self
                .returns
                .lock()
                .map_or(true, |records| records.contains_key(&session))
    }
    pub fn forget(&self, session: GameSessionId) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.remove(&session);
        }
        if let Ok(mut checked) = self.checked.lock() {
            checked.remove(&session);
        }
        if let Ok(mut returns) = self.returns.lock() {
            returns.remove(&session);
        }
    }
}
