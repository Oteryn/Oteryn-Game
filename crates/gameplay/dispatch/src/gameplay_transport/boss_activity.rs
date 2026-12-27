//! Boss lever commands compose authored content, native participants and the
//! shared scope handoff. A client key never supplies an actor, position or grant.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::boss_activity::{
    BOSS_ROOM_READ_DEADLINE, PRE_BOSS_PAD_QUALIFICATION, PRIMAL_ROOM_LOOKUP,
};
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::boss_activity::{
    BossActivityResult, HERALD_BOSS,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn boss_activity_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        kind: u32,
        payload: &[u8],
    ) -> BossActivityResult {
        self.quests()
            .boss_activity_wire(admitted, id, kind, payload)
            .await
    }

    pub(super) async fn boss_activity_source_lever(
        &self,
        admitted: AdmittedSession,
        id: u64,
        lever: crate::content::LogicalCell,
    ) -> Result<oteryn_protocol_oteryn::world_object::UseDisposition, ()> {
        self.quests()
            .boss_activity_source_lever(admitted, id, lever)
            .await
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use crate::durability::DurabilityError;
    use crate::durability::activity_handoff::ActivityRefusal;
    use crate::foundation::CommandStatus;
    use crate::gameplay_transport::native_activity::NativeActivityError;
    use oteryn_gameplay_dispatch_quests::gameplay_transport::boss_activity::{
        activity_refusal, boss_room_read_error,
    };
    use oteryn_protocol_oteryn::boss_encounter as wire;

    #[test]
    fn native_handoff_diagnostic_distinguishes_holder_and_stored_state() {
        for (error, cause) in [
            (DurabilityError::RootNotReady, "holder_unavailable"),
            (DurabilityError::RootPassDeadlineExceeded, "pass_deadline"),
            (DurabilityError::InvalidStoredState, "invalid_stored_state"),
            (
                DurabilityError::CommitOutcomeUnknown,
                "commit_outcome_unknown",
            ),
        ] {
            let failure = NativeActivityError::Durable("durable_enter", error);
            assert_eq!(failure.diagnostic(), ("durable_enter", cause));
        }
    }

    #[test]
    fn boss_lever_selected_preflight_uses_busy_payload() -> Result<(), Box<dyn std::error::Error>> {
        let (status, payload) = boss_room_read_error(
            wire::COMMAND_TYPE_BOSS_LEVER,
            1,
            DurabilityError::RootPassDeadlineExceeded,
            true,
        )
        .ok_or("boss lever must return a result")?;
        assert_eq!(status, CommandStatus::Rejected);
        assert_eq!(payload, wire::COMMAND_BUSY_REFUSAL);
        Ok(())
    }

    #[test]
    fn boss_lever_transient_room_read_returns_typed_refusal()
    -> Result<(), Box<dyn std::error::Error>> {
        for error in [
            DurabilityError::RootNotReady,
            DurabilityError::RootPassDeadlineExceeded,
        ] {
            let (status, payload) =
                boss_room_read_error(wire::COMMAND_TYPE_BOSS_LEVER, 1, error, false)
                    .ok_or("boss lever must return a result")?;
            assert_eq!(status, CommandStatus::Rejected);
            assert_eq!(
                wire::decode_boss_activity_reply(&payload),
                Ok(wire::BossActivityReply::Refused(
                    wire::BossActivityRefusal::ContentUnavailable,
                )),
            );
        }
        assert!(
            boss_room_read_error(
                wire::COMMAND_TYPE_BOSS_LEVER,
                1,
                DurabilityError::InvalidStoredState,
                true,
            )
            .is_none()
        );
        assert!(
            boss_room_read_error(
                wire::COMMAND_TYPE_BOSS_DEFEATED,
                1,
                DurabilityError::RootNotReady,
                true,
            )
            .is_none()
        );
        Ok(())
    }

    #[tokio::test]
    async fn boss_lever_dispatch_root_not_ready_returns_exact_refusal()
    -> Result<(), Box<dyn std::error::Error>> {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(1);
        let read = super::super::within_operation(deadline, async {
            Err::<(), _>(DurabilityError::RootNotReady)
        })
        .await?
        .err()
        .ok_or("boss lever dispatch must preserve the durability error")?;
        let (status, payload) = boss_room_read_error(wire::COMMAND_TYPE_BOSS_LEVER, 1, read, false)
            .ok_or("boss lever dispatch must return a reply")?;

        assert_eq!(status, CommandStatus::Rejected);
        assert_eq!(
            wire::decode_boss_activity_reply(&payload),
            Ok(wire::BossActivityReply::Refused(
                wire::BossActivityRefusal::ContentUnavailable,
            )),
        );
        Ok(())
    }
}
