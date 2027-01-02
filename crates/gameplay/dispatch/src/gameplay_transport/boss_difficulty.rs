//! W21 window actions under the admitted runtime and durable character/session owner.
use super::{ComposedFreshAdmission, connection::AdmittedSession, guild_intent::GuildReply};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn boss_difficulty_wire(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
        payload: &[u8],
    ) -> GuildReply {
        self.quests()
            .boss_difficulty_wire(admitted, command_id, payload)
            .await
    }

    /// Complete a retained Start while the original controller is still active.
    /// Native admission uses the original ordinal to resume an existing attempt.
    pub(super) async fn settle_boss_difficulty_start(
        &self,
        lost: AdmittedSession,
    ) -> Result<(), ()> {
        use crate::durability::command_receipt::{LostCommandReply, ReplyReceipt};
        let ingress = &self.states.command_ingress;
        let Some((command, receipt @ ReplyReceipt::BossDifficultyStart)) =
            ingress.lost_reply_receipt(&lost)
        else {
            return Ok(());
        };
        let reply = self
            .root
            .read_current_command_reply(lost.item_fence.ok_or(())?, command, receipt)
            .await
            .map_err(|_| ())?;
        let result = match reply {
            LostCommandReply::Stored { payload, .. } => {
                self.quests()
                    .finish_boss_difficulty_start(lost, command.get(), payload)
                    .await
            }
            LostCommandReply::Absent => GuildReply::Rejected,
            // A committed handoff has already displaced the source controller.
            LostCommandReply::Stale => return Ok(()),
        };
        let (rejected, payload) = match result {
            GuildReply::Payload(payload) => (false, payload),
            GuildReply::Rejected => (true, Vec::new()),
            GuildReply::Unavailable => return Err(()),
        };
        ingress
            .finish_lost_reply(&lost, command, receipt, rejected, &payload)
            .map(|_| ())
            .ok_or(())
    }
}

macro_rules! authority_methods {
    () => {
        fn boss_difficulty_command(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _command_id: u64,
            _payload: &[u8],
        ) -> impl std::future::Future<Output = $crate::gameplay_transport::guild_intent::GuildReply>
        {
            async { $crate::gameplay_transport::guild_intent::GuildReply::Rejected }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        async fn boss_difficulty_command(
            &self,
            admitted: connection::AdmittedSession,
            command_id: u64,
            payload: &[u8],
        ) -> crate::gameplay_transport::guild_intent::GuildReply {
            self.boss_difficulty_wire(admitted, command_id, payload)
                .await
        }
    };
}
pub(super) use composed_methods;
