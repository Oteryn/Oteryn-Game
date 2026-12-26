//! Core part of `gameplay_transport::loop_training`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod exercise;

use super::connection::AdmittedSession;
use super::item_view::ItemKey;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use oteryn_gameplay_progression::loop_training::TrainingRates;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Mutex;

pub struct TrainingRuntime {
    pub config: Option<Arc<TrainingRates>>,
    pub sessions: Mutex<HashMap<GameSessionId, Session>>,
}

#[derive(Default)]
pub struct Session {
    pub selected: Option<(CurrentCharacterItemFence, usize)>,
    pub exercise: Arc<Mutex<ExerciseSession>>,
}

#[derive(Default)]
pub struct ExerciseSession {
    pub start: Arc<Mutex<()>>,
    pub run: Option<exercise::Run>,
    pub ready_at_us: u64,
    pub last_weapon: Option<crate::durability::exercise_training::TrainingWeapon>,
}

impl TrainingRuntime {
    pub async fn exercise_session(
        &self,
        session: GameSessionId,
    ) -> Option<Arc<Mutex<ExerciseSession>>> {
        self.sessions
            .lock()
            .await
            .get(&session)
            .map(|state| Arc::clone(&state.exercise))
    }

    pub async fn exercise_session_for_start(
        &self,
        session: GameSessionId,
    ) -> Arc<Mutex<ExerciseSession>> {
        let mut sessions = self.sessions.lock().await;
        Arc::clone(&sessions.entry(session).or_default().exercise)
    }

    pub async fn forget(&self, session: GameSessionId) {
        self.sessions.lock().await.remove(&session);
    }
}

impl Default for TrainingRuntime {
    fn default() -> Self {
        let config = TrainingRates::from_json(include_bytes!(
            "../../../../../../rulesets/training/crystal-201189f-v1.json"
        ))
        .ok()
        .filter(|rates| rates.enabled)
        .map(Arc::new);
        Self {
            config,
            sessions: Mutex::new(HashMap::new()),
        }
    }
}
