//! Registers the guild, party and public rooms of `oteryn-gameplay-dispatch-social`.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
use oteryn_protocol_oteryn::chat::guild_guest::GuildGuestIntent;
use oteryn_protocol_oteryn::chat::guild_room::{CAPABILITY_CHAT_GUILD_ROOM_V1, GuildRoomState};
use oteryn_protocol_oteryn::chat::{
    ChatDisposition, ChatIntent, ChatIntentResult, ChatLine, ChatRoomSet,
};

pub(super) mod wire;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn guild_chat_admit(&self, admitted: AdmittedSession) -> GuildRoomState {
        self.social().guild_chat_admit(admitted).await
    }

    pub(super) async fn guild_chat_next(
        &self,
        admitted: AdmittedSession,
        remaining: &mut usize,
    ) -> Option<ChatLine> {
        self.social().guild_chat_next(admitted, remaining).await
    }

    pub(super) async fn guild_war_chat_notice(
        &self,
        admitted: AdmittedSession,
    ) -> Option<(ChatLine, i64)> {
        self.social().guild_war_chat_notice(admitted).await
    }

    pub(super) async fn ack_guild_war_chat_notice(&self, admitted: AdmittedSession, notice: i64) {
        self.social()
            .ack_guild_war_chat_notice(admitted, notice)
            .await
    }

    pub(super) async fn guild_guest_command(
        &self,
        admitted: AdmittedSession,
        intent: GuildGuestIntent,
    ) -> Option<ChatIntentResult> {
        self.social().guild_guest_command(admitted, intent).await
    }

    pub(super) async fn party_chat_send(
        &self,
        admitted: AdmittedSession,
        text: String,
    ) -> ChatIntentResult {
        self.social().party_chat_send(admitted, text).await
    }

    pub(super) async fn guild_chat_send(
        &self,
        admitted: AdmittedSession,
        text: String,
    ) -> ChatIntentResult {
        self.social().guild_chat_send(admitted, text).await
    }

    pub(super) async fn public_chat_admit(
        &self,
        admitted: AdmittedSession,
        _rooms: ChatRoomSet,
    ) -> ChatRoomSet {
        self.social().public_chat_admit(admitted, _rooms).await
    }

    pub(super) async fn public_chat_preflight(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
        intent: &ChatIntent,
    ) -> Option<Option<ChatIntentResult>> {
        self.social()
            .public_chat_preflight(admitted, command_id, intent)
            .await
    }
}
