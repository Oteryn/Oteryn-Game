//! Deferred effects belong to the original receipt key.
use super::{AdmittedSession, CommittedCommandKey, SessionCommands};
use crate::gameplay_transport::team_finder_leader::TeamFinderNotice;

impl SessionCommands {
    pub(in crate::gameplay_transport) fn remember_team_finder_notice(
        &self,
        admitted: &AdmittedSession,
        key: CommittedCommandKey,
        notice: Option<TeamFinderNotice>,
    ) {
        if let Ok(commands) = self.0.lock()
            && let Some(entry) = commands.get(&admitted.game_session_id)
            && let Ok(mut state) = entry.lock()
            && state.active
            && state
                .pending_delivery
                .is_some_and(|pending| pending.committed_receipt == Some(key))
        {
            state.team_finder_notice = notice.map(|notice| (key, notice));
        }
    }

    pub(in crate::gameplay_transport) fn take_team_finder_notice(
        &self,
        key: CommittedCommandKey,
    ) -> Option<TeamFinderNotice> {
        let commands = self.0.lock().ok()?;
        let mut state = commands.get(&key.command.game_session_id())?.lock().ok()?;
        if state.team_finder_notice.as_ref()?.0 != key {
            return None;
        }
        state.team_finder_notice.take().map(|(_, notice)| notice)
    }
}
