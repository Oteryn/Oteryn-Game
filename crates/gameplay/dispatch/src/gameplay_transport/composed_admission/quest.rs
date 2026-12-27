use super::*;
use oteryn_gameplay_dispatch_quests::gameplay_transport::composed_admission::quest::cadence_refresh;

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
                    // The generic quest owner admits Channel only. Preserve
                    // the exact pending deadline/data while held in House;
                    // a genuine return to Channel resumes this cadence.
                    let recover =
                        cadence_refresh(terrain.is_some(), entry.retry_at, now).filter(|_| {
                            matches!(runtime.house_player_for_session(*session), Ok(None))
                        })?;
                    entry.retry_at = None;
                    Some((*session, terrain, recover))
                })
                .collect(),
            Err(_) => return,
        };
        drop(runtime);
        due.sort_by_key(|(session, _, _)| *session.as_bytes());
        let start = self.background_start("quest-refresh", due.len());
        let count = due.len();
        for index in (start..count).chain(0..start) {
            let (session, terrain, recover) = due[index];
            self.background_unit("quest-refresh", index + 1, async {
                if recover {
                    self.recover_quest_session(session).await;
                } else {
                    self.refresh_quest_session(session, false).await;
                }
                let _ = super::super::quest_collections::settle_owed_collects(self, session).await;
                if let Some(controller) = terrain {
                    self.retry_recovered_terrain_use(controller).await;
                }
            })
            .await;
            // The player already plays without the Wheel, and its load takes several passes: the
            // short background turn above, or none while other players use the database, never
            // finished it. It waits in line like any request of a player.
            if self.wheel_load_is_owed(session) {
                crate::durability::DurabilityRoot::with_holder_owner(Box::pin(
                    self.admit_wheel_session(session),
                ))
                .await;
            }
        }
    }

    pub(in crate::gameplay_transport) fn schedule_quest_refresh(&self, session: GameSessionId) {
        self.quests().schedule_quest_refresh(session);
    }

    pub(super) fn schedule_unread_refresh(&self, session: GameSessionId) {
        self.quests().schedule_unread_refresh(session);
    }
}

#[cfg(test)]
mod cadence_tests {
    use super::cadence_refresh;

    #[test]
    fn a_terrain_refresh_before_the_backoff_still_recovers_a_pending_makeshift_retry()
    -> Result<(), &'static str> {
        let now = std::time::Instant::now();
        let later = now
            .checked_add(std::time::Duration::from_secs(60))
            .ok_or("instant")?;
        // A queued terrain controller takes the session before its retry is due.
        assert_eq!(cadence_refresh(true, Some(later), now), Some(true));
        assert_eq!(cadence_refresh(true, Some(now), now), Some(true));
        assert_eq!(cadence_refresh(false, Some(now), now), Some(true));
        // Without a pending retry no Makeshift consume can be owed.
        assert_eq!(cadence_refresh(true, None, now), Some(false));
        assert_eq!(cadence_refresh(false, Some(later), now), None);
        assert_eq!(cadence_refresh(false, None, now), None);
        Ok(())
    }
}
