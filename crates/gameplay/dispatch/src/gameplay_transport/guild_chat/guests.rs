use super::super::ComposedFreshAdmission;
use super::*;
use crate::domain::{
    CharacterId,
    guild::{GuildId, GuildName},
};
use crate::durability::guild_chat::{GuildGuestEdit, GuildGuestTarget};
use oteryn_protocol_oteryn::chat::guild_guest::GuildGuestIntent;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in super::super) async fn guild_guest_command(
        &self,
        admitted: AdmittedSession,
        intent: GuildGuestIntent,
    ) -> Option<ChatIntentResult> {
        if !self.states.chat.guild.matches(&admitted) {
            return None;
        }
        let accepted = match intent {
            GuildGuestIntent::Send { guild, text } => {
                let guild = GuildId::from_bytes(guild).ok()?;
                self.guild_chat_send_to(admitted, text, Some(guild)).await
            }
            intent => {
                let id = |bytes| {
                    CharacterId::from_bytes(bytes)
                        .ok()
                        .map(GuildGuestTarget::Character)
                };
                let named = |name: String| GuildName::parse(&name).ok().map(GuildGuestTarget::Name);
                let edit = match intent {
                    GuildGuestIntent::Invite { character } => {
                        GuildGuestEdit::Invite(id(character)?)
                    }
                    GuildGuestIntent::Exclude { character } => {
                        GuildGuestEdit::Exclude(id(character)?)
                    }
                    GuildGuestIntent::InviteByName { name } => GuildGuestEdit::Invite(named(name)?),
                    GuildGuestIntent::ExcludeByName { name } => {
                        GuildGuestEdit::Exclude(named(name)?)
                    }
                    GuildGuestIntent::Send { .. } => return None,
                };
                let runtime = self.runtime.lock().await;
                let fence = qualified_fence(&admitted, &runtime)?;
                match self
                    .root
                    .edit_guild_chat_guest(self.character, self.holder, fence, edit)
                    .await
                {
                    Ok(true) => result(ChatDisposition::Ok),
                    Ok(false) => result(ChatDisposition::NotAllowed),
                    Err(_) => result(ChatDisposition::ChatUnavailable),
                }
            }
        };
        if accepted.disposition == ChatDisposition::Rejected {
            return None;
        }
        Some(accepted)
    }
}
