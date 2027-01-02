use super::*;
use crate::domain::guild::GuildId;
use crate::gameplay_transport::host::{SocialHost, SocialOwner};
use oteryn_protocol_oteryn::chat::{
    CAPABILITY_CHAT_SYSTEM_MESSAGE_V1, ChatLine,
    guild_guest::{CAPABILITY_CHAT_GUILD_GUEST_V1, GUILD_GUEST_RANK},
};

impl<H: SocialHost> SocialOwner<'_, '_, '_, '_, H> {
    pub async fn guild_chat_next(
        &self,
        admitted: AdmittedSession,
        remaining: &mut usize,
    ) -> Option<ChatLine> {
        while *remaining > 0 {
            let candidate = self.host.chat().peek_line(admitted.game_session_id)?;
            if let ChatLine::Room { .. } = &candidate {
                *remaining -= 1;
                if let Some(line) = self
                    .host
                    .chat()
                    .accept_public_room_line(&admitted, &candidate)
                {
                    return Some(line);
                }
                continue;
            }
            if let ChatLine::PrivateChannel(_) = &candidate {
                let destination = self
                    .host
                    .chat()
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
                    .host
                    .chat()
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
                        self.host
                            .await_current_join_transport(admitted.runtime_actor?, admitted)
                            .await?,
                    )
                } else {
                    None
                };
                let capabilities = admitted.continuity.selected_capabilities;
                let mut line = self.host.chat().next_line(
                    admitted.game_session_id,
                    capabilities.contains(CAPABILITY_CHAT_SYSTEM_MESSAGE_V1),
                    Some(&candidate),
                )?;
                if let ChatLine::Local { mode, .. } = &mut line {
                    *mode = mode.for_listener(
                        capabilities.contains(
                            oteryn_protocol_oteryn::presentation::CAPABILITY_AMBIENT_SOUND_V1,
                        ),
                        capabilities
                            .contains(oteryn_protocol_oteryn::chat::CAPABILITY_MONSTER_YELL_V1),
                    );
                }
                return Some(line);
            };
            if !self.host.chat().guild.matches(&admitted) {
                return None;
            }
            let guild = GuildId::from_bytes(line.guild_id).ok()?;
            let runtime = self.runtime.lock().await;
            let fence = qualified_fence(&admitted, &runtime)?;
            *remaining -= 1;
            let sent_at = self
                .host
                .chat()
                .guild_sent_at_micros(admitted.game_session_id, &candidate);
            let guest_capable = admitted
                .continuity
                .selected_capabilities
                .contains(CAPABILITY_CHAT_GUILD_GUEST_V1);
            if line.rank == GUILD_GUEST_RANK && !guest_capable {
                self.host
                    .chat()
                    .discard_guild_line(&admitted, &candidate, sent_at);
                continue;
            }
            let mut taken = false;
            let accepted = if let (true, Some(sent_at)) = (guest_capable, sent_at) {
                self.root
                    .with_guild_guest_custody(
                        self.character,
                        self.holder,
                        fence,
                        guild,
                        Some(sent_at),
                        |membership, guest, _| {
                            let line = self.host.chat().accept_guild_line(
                                &admitted,
                                &candidate,
                                Some(sent_at),
                                membership.is_some() || guest,
                            );
                            taken = line.is_some();
                            line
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
                            let line = self.host.chat().accept_guild_line(
                                &admitted,
                                &candidate,
                                sent_at,
                                membership.is_some(),
                            );
                            taken = line.is_some();
                            line
                        },
                    )
                    .await
            };
            match accepted {
                Ok(Some(line)) => return Some(line),
                Ok(None) => self.host.chat().guild.dropped(),
                // The pass failed after the line was taken, and nobody has seen it.
                Err(_) if taken => {
                    self.host.chat().put_back_line(admitted.game_session_id);
                    return None;
                }
                // The line stays first in the bounded queue. The next cadence asks again.
                Err(error) if custody_is_transient(&error) => return None,
                Err(_) => {
                    self.host
                        .chat()
                        .discard_guild_line(&admitted, &candidate, sent_at);
                    self.host.chat().guild.dropped();
                }
            }
        }
        None
    }

    pub async fn guild_war_chat_notice(
        &self,
        admitted: AdmittedSession,
    ) -> Option<(ChatLine, i64)> {
        if !self.host.chat().guild.poll_war_notices(&admitted) {
            return None;
        }
        // A notice that was written already is not read again while its cursor is behind.
        if let Some(written) = self
            .host
            .chat()
            .guild
            .unacked_war_notice(admitted.game_session_id)
            && !self.write_guild_war_cursor(admitted, written).await
        {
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

    pub async fn ack_guild_war_chat_notice(&self, admitted: AdmittedSession, notice: i64) {
        // If writing the cursor fails, the next poll writes it first. The next connection can
        // replay the notice.
        self.host
            .chat()
            .guild
            .set_unacked_war_notice(admitted.game_session_id, Some(notice));
        self.write_guild_war_cursor(admitted, notice).await;
    }

    async fn write_guild_war_cursor(&self, admitted: AdmittedSession, notice: i64) -> bool {
        let fence = {
            let runtime = self.runtime.lock().await;
            qualified_fence(&admitted, &runtime)
        };
        let Some(fence) = fence else {
            return false;
        };
        let written = self
            .root
            .guild_war_notice(self.character, self.holder, fence, Some(notice))
            .await
            .is_ok();
        if written {
            self.host
                .chat()
                .guild
                .set_unacked_war_notice(admitted.game_session_id, None);
        }
        written
    }
}
