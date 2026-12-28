//! A real logout command first returns a real Instance participant through the
//! retained handoff owner, then uses the existing origin terminal release.

use crate::durability::activity_handoff::ActivityReturnReason;
use crate::foundation::RuntimeScopeRefV1;
use crate::gameplay_transport::host::{ActivitiesHost, ActivitiesOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession;
use oteryn_gameplay_dispatch_core::gameplay_transport::logout::LogoutReply;
use oteryn_gameplay_dispatch_core::gameplay_transport::native_activity::NativeActivityOutcome;
use oteryn_gameplay_dispatch_core::gameplay_transport::{AdmissionOwners, operator_event};
use oteryn_protocol_oteryn::logout::LogoutResult;
use std::ops::Deref;

impl<'a, 'f, 's, H> ActivitiesOwner<'_, 'a, 'f, 's, H>
where
    H: ActivitiesHost<'a> + Deref<Target = AdmissionOwners<'a, 'f, 's>>,
{
    pub async fn logout_activity_command(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
    ) -> LogoutReply {
        if command_id == 0 {
            return LogoutReply::Result(LogoutResult::Busy);
        }
        // Scoped owners and the release make a large future: keep it off the serve stack.
        Box::pin(self.logout_activity_intent(admitted, Some(command_id))).await
    }

    pub async fn logout_activity_idle(&self, admitted: AdmittedSession) -> LogoutReply {
        let now = self.host.gameplay_idle_now();
        let policy = self.host.gameplay_idle_policy();
        if admitted.continuity.gameplay_idle.elapsed(now)
            < std::time::Duration::from_millis(policy.removal_after_ms)
        {
            return LogoutReply::Result(LogoutResult::Busy);
        }
        // The liveness probe owns this turn. Defer before starting actor-end
        // reconciliation when the holder already belongs to another operation.
        if self.root.holder_contended() {
            return LogoutReply::Result(LogoutResult::Busy);
        }
        Box::pin(self.logout_activity_intent(admitted, None)).await
    }

    /// Account closure has its own durable authority and no inactivity deadline.
    /// Activity departure and the exact actor/session release checks still apply.
    pub async fn logout_activity_closure(&self, admitted: AdmittedSession) -> LogoutReply {
        Box::pin(self.logout_activity_intent(admitted, None)).await
    }

    async fn logout_activity_intent(
        &self,
        admitted: AdmittedSession,
        command: Option<u64>,
    ) -> LogoutReply {
        // Instance logout also owns the durable return before ordinary release.
        // Keep its preference across that handoff and the destination logout.
        let Ok(_foreground) = self.root.foreground_demand() else {
            return LogoutReply::Result(LogoutResult::Busy);
        };
        let admitted = self.activity_runtimes.current_connection(admitted);
        let scoped = match self.host.resolve_runtime_view(admitted).await {
            Ok(scoped) => scoped,
            Err(()) => {
                operator_event("event=logout_unknown stage=activity_view kind=authority");
                return LogoutReply::Unknown;
            }
        };
        let owner = self.view_of(scoped.as_ref().unwrap_or(self.host));
        if admitted
            .item_fence
            .is_none_or(|fence| !matches!(fence.runtime_scope, RuntimeScopeRefV1::Instance { .. }))
        {
            return owner.host.logout_session(admitted).await;
        }
        // NOLOGOUT, paid work and PvP/PvE fight gates keep their existing policy.
        // The native return rechecks the combat hold under its reservation locks.
        if let Err(reply) = owner.host.logout_preflight(admitted).await {
            return reply;
        }
        let returned = match command {
            Some(command_id) => {
                owner
                    .return_native_activity(admitted, command_id, ActivityReturnReason::Logout)
                    .await
            }
            None => {
                owner
                    .return_due_activity(admitted, ActivityReturnReason::IdleLogout)
                    .await
            }
        };
        let commit = match returned {
            Ok(NativeActivityOutcome::Committed(commit)) => commit,
            Ok(NativeActivityOutcome::Refused(_)) => {
                return LogoutReply::Result(LogoutResult::Busy);
            }
            Err(()) => {
                operator_event("event=logout_unknown stage=activity_return kind=unknown");
                return LogoutReply::Unknown;
            }
        };
        if self.publish_activity_commit(&commit).is_err() {
            operator_event("event=logout_unknown stage=activity_publish kind=authority");
            return LogoutReply::Unknown;
        }
        let next = self.activity_runtimes.current_connection(admitted);
        if next.game_session_id == admitted.game_session_id {
            operator_event("event=logout_unknown stage=activity_successor kind=authority");
            return LogoutReply::Unknown;
        }
        let destination = match self.host.resolve_runtime_view(next).await {
            Ok(destination) => destination,
            Err(()) => {
                operator_event("event=logout_unknown stage=activity_destination kind=authority");
                return LogoutReply::Unknown;
            }
        };
        destination
            .as_ref()
            .unwrap_or(self.host)
            .logout_session(next)
            .await
    }
}
