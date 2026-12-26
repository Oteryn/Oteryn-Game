use super::super::chat_intent::host::ComposedFreshAdmission;
use super::*;
use crate::domain::guild::GuildId;
use oteryn_protocol_oteryn::chat::{
    CAPABILITY_CHAT_SYSTEM_MESSAGE_V1, ChatLine,
    guild_guest::{CAPABILITY_CHAT_GUILD_GUEST_V1, GUILD_GUEST_RANK},
};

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
                match self
                    .private_channel_accept(admitted, &candidate, destination)
                    .await
                {
                    Ok(Some(line)) => return Some(line),
                    Ok(None) => continue,
                    Err(_) => return None,
                }
            }
            if let ChatLine::Party { .. } = &candidate {
                let destination = self
                    .states
                    .chat
                    .party_destination(admitted.game_session_id)?;
                *remaining -= 1;
                match self
                    .party_chat_accept(admitted, &candidate, destination)
                    .await
                {
                    Ok(Some(line)) => return Some(line),
                    Ok(None) => continue,
                    Err(LineKept) => return None,
                }
            }
            let ChatLine::Guild(line) = &candidate else {
                let _tell_transport = if matches!(candidate, ChatLine::Private { .. }) {
                    Some(
                        self.await_current_join_transport(admitted.runtime_actor?, admitted)
                            .await?,
                    )
                } else {
                    None
                };
                let capabilities = admitted.continuity.selected_capabilities;
                let mut line = self.states.chat.next_line(
                    admitted.game_session_id,
                    capabilities.contains(CAPABILITY_CHAT_SYSTEM_MESSAGE_V1),
                    Some(&candidate),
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
            let sent_at = self
                .states
                .chat
                .guild_sent_at_micros(admitted.game_session_id, &candidate);
            let guest_capable = admitted
                .continuity
                .selected_capabilities
                .contains(CAPABILITY_CHAT_GUILD_GUEST_V1);
            if line.rank == GUILD_GUEST_RANK && !guest_capable {
                self.states
                    .chat
                    .discard_guild_line(&admitted, &candidate, sent_at);
                continue;
            }
            let accepted = if let (true, Some(sent_at)) = (guest_capable, sent_at) {
                self.root
                    .with_guild_guest_custody(
                        self.character,
                        self.holder,
                        fence,
                        guild,
                        Some(sent_at),
                        |membership, guest, _| {
                            self.states.chat.accept_guild_line(
                                &admitted,
                                &candidate,
                                Some(sent_at),
                                membership.is_some() || guest,
                            )
                        },
                    )
                    .await
            } else {
                self.root
                    .with_guild_chat_custody(
                        self.character,
                        self.holder,
                        fence,
                        Some(guild),
                        |membership, _| {
                            self.states.chat.accept_guild_line(
                                &admitted,
                                &candidate,
                                sent_at,
                                membership.is_some(),
                            )
                        },
                    )
                    .await
            };
            match accepted {
                Ok(Some(line)) => return Some(line),
                Ok(None) => self.states.chat.guild.dropped(),
                // The line stays first in the bounded queue. The next cadence asks again.
                Err(error) if custody_is_transient(&error) => return None,
                Err(_) => {
                    self.states
                        .chat
                        .discard_guild_line(&admitted, &candidate, sent_at);
                    self.states.chat.guild.dropped();
                }
            }
        }
        None
    }

    pub(in super::super) async fn guild_war_chat_notice(
        &self,
        admitted: AdmittedSession,
    ) -> Option<(ChatLine, i64)> {
        if !self.states.chat.guild.poll_war_notices(&admitted) {
            return None;
        }
        let fence = {
            let runtime = self.runtime.lock().await;
            qualified_fence(&admitted, &runtime)?
        };
        let notice = self
            .root
            .guild_war_notice(self.character, self.holder, fence, None)
            .await
            .ok()??;
        let line = if notice.guild_room_visible {
            ChatLine::Guild(oteryn_protocol_oteryn::chat::guild_room::GuildChatLine {
                guild_id: notice.guild,
                rank: 1,
                speaker_name: "[Guild War]".into(),
                text: notice.message,
            })
        } else {
            // The client hides guild-room lines once its membership snapshot is Absent.
            let text = format!("[Guild War] {}", notice.message);
            if admitted
                .continuity
                .selected_capabilities
                .contains(CAPABILITY_CHAT_SYSTEM_MESSAGE_V1)
            {
                ChatLine::System { text }
            } else {
                // Same downgrade as the chat egress for clients without system lines.
                ChatLine::Private {
                    speaker_name: "Game".into(),
                    text,
                }
            }
        };
        Some((line, notice.id))
    }

    pub(in super::super) async fn ack_guild_war_chat_notice(
        &self,
        admitted: AdmittedSession,
        notice: i64,
    ) {
        let fence = {
            let runtime = self.runtime.lock().await;
            qualified_fence(&admitted, &runtime)
        };
        if let Some(fence) = fence {
            // If writing the cursor fails, the next connection can replay the notice.
            let _ = self
                .root
                .guild_war_notice(self.character, self.holder, fence, Some(notice))
                .await;
        }
    }
}
