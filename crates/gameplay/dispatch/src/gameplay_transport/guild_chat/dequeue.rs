use super::super::ComposedFreshAdmission;
use super::*;
use crate::domain::guild::GuildId;
use oteryn_protocol_oteryn::chat::guild_room::{GuildMembershipChange, GuildMembershipNotice};
use oteryn_protocol_oteryn::chat::{CAPABILITY_CHAT_SYSTEM_MESSAGE_V1, ChatLine};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in super::super) async fn guild_chat_next(
        &self,
        admitted: AdmittedSession,
        remaining: &mut usize,
    ) -> Option<ChatLine> {
        while *remaining > 0 {
            let candidate = self.states.chat.peek_line(admitted.game_session_id)?;
            if let ChatLine::Room { .. } = &candidate {
                *remaining -= 1;
                if let Some(line) = self
                    .states
                    .chat
                    .accept_public_room_line(&admitted, &candidate)
                {
                    return Some(line);
                }
                continue;
            }
            if let ChatLine::PrivateChannel(_) = &candidate {
                let destination = self
                    .states
                    .chat
                    .private_channel_destination(admitted.game_session_id)?;
                *remaining -= 1;
                if let Some(line) = self
                    .private_channel_accept(admitted, &candidate, destination)
                    .await
                {
                    return Some(line);
                }
                continue;
            }
            if let ChatLine::Party { .. } = &candidate {
                let destination = self
                    .states
                    .chat
                    .party_destination(admitted.game_session_id)?;
                *remaining -= 1;
                if let Some(line) = self
                    .party_chat_accept(admitted, &candidate, destination)
                    .await
                {
                    return Some(line);
                }
                continue;
            }
            let ChatLine::Guild(line) = &candidate else {
                let capabilities = admitted.continuity.selected_capabilities;
                let mut line = self.states.chat.next_line(
                    admitted.game_session_id,
                    capabilities.contains(CAPABILITY_CHAT_SYSTEM_MESSAGE_V1),
                )?;
                if let ChatLine::Local { mode, .. } = &mut line
                    && *mode == oteryn_protocol_oteryn::chat::ChatSpeechMode::MonsterSay
                    && !capabilities
                        .contains(oteryn_protocol_oteryn::presentation::CAPABILITY_AMBIENT_SOUND_V1)
                {
                    *mode = oteryn_protocol_oteryn::chat::ChatSpeechMode::Say;
                }
                return Some(line);
            };
            if !self.states.chat.guild.matches(&admitted) {
                return None;
            }
            let guild = GuildId::from_bytes(line.guild_id).ok()?;
            let runtime = self.runtime.lock().await;
            let fence = qualified_fence(&admitted, &runtime)?;
            *remaining -= 1;
            let accepted = self
                .root
                .with_guild_chat_custody(
                    self.character,
                    self.holder,
                    fence,
                    Some(guild),
                    |membership, _| {
                        if membership.is_some() {
                            self.states.chat.accept_guild_line(&admitted, &candidate)
                        } else if self.states.chat.discard_guild_line(&admitted, &candidate) {
                            Some(ChatLine::GuildMembership(GuildMembershipNotice {
                                guild_id: line.guild_id,
                                change: GuildMembershipChange::Removed,
                            }))
                        } else {
                            None
                        }
                    },
                )
                .await;
            match accepted {
                Ok(Some(line @ ChatLine::GuildMembership(_))) => {
                    self.states.chat.guild.forget(admitted.game_session_id);
                    return Some(line);
                }
                Ok(Some(line)) => return Some(line),
                Ok(None) => self.states.chat.guild.dropped(),
                Err(_) => {
                    let _ = self.states.chat.discard_guild_line(&admitted, &candidate);
                    self.states.chat.guild.dropped();
                }
            }
        }
        None
    }
}
