use super::super::chat_intent::host::ComposedFreshAdmission;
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
                    // The wire admits names no character can have, such as one byte: they
                    // answer as any other unknown name does.
                    GuildGuestIntent::InviteByName { name } => match named(name) {
                        Some(target) => GuildGuestEdit::Invite(target),
                        None => return Some(result(ChatDisposition::NotAllowed)),
                    },
                    GuildGuestIntent::ExcludeByName { name } => match named(name) {
                        Some(target) => GuildGuestEdit::Exclude(target),
                        None => return Some(result(ChatDisposition::NotAllowed)),
                    },
                    GuildGuestIntent::Send { .. } => return None,
                };
                let edited = retry_custody(self.root, "guild_chat_guest", || {
                    let edit = edit.clone();
                    async move {
                        let runtime = self.runtime.lock().await;
                        let Some(fence) = qualified_fence(&admitted, &runtime) else {
                            return Ok(Err(ChatDisposition::Rejected));
                        };
                        custody_answer(
                            self.root
                                .edit_guild_chat_guest(self.character, self.holder, fence, edit)
                                .await
                                .map(|edited| edited.then_some(())),
                        )
                    }
                })
                .await;
                match edited {
                    Ok(()) => result(ChatDisposition::Ok),
                    // `Rejected` is a lost fence: it has no answer, as below.
                    Err(refused) => result(refused),
                }
            }
        };
        if accepted.disposition == ChatDisposition::Rejected {
            return None;
        }
        Some(accepted)
    }
}
