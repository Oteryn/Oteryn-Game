//! Registers the guild commands of `oteryn-gameplay-dispatch-social`.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::guild_intent::GuildReply;
pub(super) use oteryn_gameplay_dispatch_social::gameplay_transport::guild_intent::{
    guild_fence_current, offer_guild_text,
};
use oteryn_protocol_oteryn::guild_emblem::GuildEmblem;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn guild_wire(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
        command_type: u32,
        payload: &[u8],
    ) -> GuildReply {
        self.social()
            .guild_wire(admitted, command_id, command_type, payload)
            .await
    }

    #[cfg(test)]
    pub(super) async fn guild_bank_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        kind: u32,
        payload: &[u8],
    ) -> GuildReply {
        self.social()
            .guild_bank_wire(admitted, id, kind, payload)
            .await
    }

    #[cfg(test)]
    pub(super) async fn guild_war_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        payload: &[u8],
    ) -> GuildReply {
        self.social().guild_war_wire(admitted, id, payload).await
    }

    pub(super) async fn observe_own_guild_emblems(
        &self,
        admitted: AdmittedSession,
    ) -> Option<Vec<GuildEmblem>> {
        self.social().observe_own_guild_emblems(admitted).await
    }
}

macro_rules! authority_methods {
    () => {
        fn guild_text_available(&self) -> bool {
            false
        }
        fn guild_wire_records_available(&self) -> bool {
            false
        }

        fn guild_command(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _id: u64,
            _kind: u32,
            _payload: &[u8],
        ) -> impl std::future::Future<Output = $crate::gameplay_transport::guild_intent::GuildReply>
        {
            async { $crate::gameplay_transport::guild_intent::GuildReply::Rejected }
        }
        fn guild_leadership_command(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            id: u64,
            payload: &[u8],
        ) -> impl std::future::Future<
            Output = Result<
                $crate::gameplay_transport::guild_intent::GuildReply,
                oteryn_protocol_oteryn::refusal_detail::RefusalDetail,
            >,
        > {
            async move {
                Ok(self
                    .guild_command(
                        admitted,
                        id,
                        oteryn_protocol_oteryn::house::COMMAND_TYPE_GUILDHALL_LEADERSHIP,
                        payload,
                    )
                    .await)
            }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        fn guild_text_available(&self) -> bool {
            true
        }
        fn guild_wire_records_available(&self) -> bool {
            true
        }

        async fn guild_command(
            &self,
            admitted: connection::AdmittedSession,
            id: u64,
            kind: u32,
            payload: &[u8],
        ) -> guild_intent::GuildReply {
            self.guild_wire(admitted, id, kind, payload).await
        }
        async fn guild_leadership_command(
            &self,
            admitted: connection::AdmittedSession,
            id: u64,
            payload: &[u8],
        ) -> Result<guild_intent::GuildReply, oteryn_protocol_oteryn::refusal_detail::RefusalDetail>
        {
            self.guildhall_leadership_wire(admitted, id, payload).await
        }
    };
}
pub(super) use composed_methods;
