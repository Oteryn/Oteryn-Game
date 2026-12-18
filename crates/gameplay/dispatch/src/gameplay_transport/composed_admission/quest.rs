use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// QUEST-STATE-0 §7 and §5.4: load the admitted session's quest copy and request its
    /// pending obligations again, in the Character's revision slot. A failed load fails the
    /// session's quest actions closed, never the login.
    pub(in crate::gameplay_transport) async fn admit_quest_session(
        &self,
        admitted: &AdmittedSession,
    ) {
        self.refresh_quest_session(admitted.game_session_id, true)
            .await;
        let _ = Box::pin(super::super::quest_collections::settle_owed_collects(
            self,
            admitted.game_session_id,
        ))
        .await;
        self.admit_wheel_session(admitted.game_session_id).await;
    }

    /// The owner cadence: refresh every session whose backoff has passed. The map lock is
    /// never held across an await.
    pub(in crate::gameplay_transport) async fn refresh_due_quest_sessions(&self) {
        let now = std::time::Instant::now();
        let runtime = self.runtime.lock().await;
        let mut due: Vec<_> = match self.states.quest_sessions.lock() {
            Ok(mut sessions) => sessions
                .iter_mut()
                .filter_map(|(session, entry)| {
                    let terrain = self
                        .states
                        .command_ingress
                        .terrain_quest_controller(*session);
                    let retry_due = entry.retry_at.is_some_and(|at| at <= now);
                    if !(terrain.is_some() || retry_due)
                        || !matches!(runtime.house_player_for_session(*session), Ok(None))
                    {
                        // The generic quest owner admits Channel only. Preserve
                        // the exact pending deadline/data while held in House;
                        // a genuine return to Channel resumes this cadence.
                        return None;
                    }
                    entry.retry_at = None;
                    Some((*session, terrain, retry_due))
                })
                .collect(),
            Err(_) => return,
        };
        drop(runtime);
        due.sort_by_key(|(session, _, _)| *session.as_bytes());
        let start = self.background_start("quest-refresh", due.len());
        let count = due.len();
        for index in (start..count).chain(0..start) {
            let (session, terrain, retry_due) = due[index];
            self.background_unit("quest-refresh", index + 1, async {
                // A due retry may follow a Makeshift consume whose transition did not
                // commit; a terrain-only refresh cannot, and skips the receipt read.
                if retry_due {
                    self.recover_quest_session(session).await;
                } else {
                    self.refresh_quest_session(session, false).await;
                }
                let _ = super::super::quest_collections::settle_owed_collects(self, session).await;
                if let Some(controller) = terrain {
                    self.retry_recovered_terrain_use(controller).await;
                }
                let wheel_deferred = self
                    .states
                    .wheel_sessions
                    .lock()
                    .ok()
                    .is_some_and(|sessions| sessions.get(&session).is_some_and(Option::is_none));
                if wheel_deferred {
                    self.admit_wheel_session(session).await;
                }
            })
            .await;
        }
    }

    /// Refresh `session` on the owner cadence after the backoff.
    pub(in crate::gameplay_transport) fn schedule_quest_refresh(&self, session: GameSessionId) {
        if let Ok(mut sessions) = self.states.quest_sessions.lock()
            && let Some(entry) = sessions.get_mut(&session)
        {
            entry.retry_at = Some(std::time::Instant::now() + QUEST_OBLIGATION_RETRY);
        }
    }
}
