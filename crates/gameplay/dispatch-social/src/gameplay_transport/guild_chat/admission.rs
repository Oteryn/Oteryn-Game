use super::*;
use crate::gameplay_transport::host::{SocialHost, SocialOwner};
use oteryn_protocol_oteryn::chat::guild_room::GuildRoomState;

impl<H: SocialHost> SocialOwner<'_, '_, '_, '_, H> {
    pub async fn guild_chat_admit(&self, admitted: AdmittedSession) -> GuildRoomState {
        retry_custody(self.root, "guild_chat_admit", || async {
            let runtime = self.runtime.lock().await;
            let Some(fence) = qualified_fence(&admitted, &runtime) else {
                return Ok(Err(ChatDisposition::Rejected));
            };
            custody_answer(
                self.root
                    .with_guild_chat_custody(
                        self.character,
                        self.holder,
                        fence,
                        None,
                        |membership, _| {
                            self.host.chat().guild.bind(admitted);
                            Some(membership.map_or(GuildRoomState::Absent, |member| {
                                GuildRoomState::Member {
                                    guild_id: *member.guild_id.as_bytes(),
                                    rank: member.rank.level(),
                                    motd: member.motd,
                                }
                            }))
                        },
                    )
                    .await,
            )
        })
        .await
        .unwrap_or(GuildRoomState::Unavailable)
    }
}
