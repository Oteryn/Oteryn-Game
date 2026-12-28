//! GUILD-EMBLEM-1: Tibia's guild emblem of each positioned player, relative to the session's
//! character, from the durable guild membership and guild-war owner.
use crate::gameplay_transport::host::{AdmittedSession, SocialHost, SocialOwner};
use oteryn_protocol_oteryn::guild_emblem::{CAPABILITY_GUILD_EMBLEM_V1, GuildEmblem};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

impl<H: SocialHost> SocialOwner<'_, '_, '_, '_, H> {
    pub async fn observe_own_guild_emblems(
        &self,
        admitted: AdmittedSession,
    ) -> Option<Vec<GuildEmblem>> {
        if !admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_GUILD_EMBLEM_V1)
        {
            return None;
        }
        let fence = admitted.item_fence?;
        if fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
        {
            return None;
        }
        // Resolve positioned players and their bound characters in the observer's scope.
        let (in_house, players): (bool, Vec<(EntityRef, [u8; 16])>) = {
            let runtime = self.runtime.lock().await;
            let observer = admitted.runtime_actor?;
            if runtime.house_observer(observer).ok()?.is_some() {
                let players = runtime
                    .house_visible_players(observer, admitted.game_session_id)
                    .ok()?
                    .into_iter()
                    .map(|entity| {
                        let (_, resident) = runtime.house_observer(entity.actor).ok()??;
                        Some((
                            EntityRef {
                                identity: entity.actor.placement_identity(),
                                generation: entity.generation,
                            },
                            *resident.lease.character_id().as_bytes(),
                        ))
                    })
                    .collect::<Option<Vec<_>>>()?;
                (true, players)
            } else {
                let visible = runtime.visible_players_and_npcs();
                let mut players = Vec::new();
                for (actor, _, session) in runtime.positioned_melee_player_census().ok()? {
                    let Ok(lease) = runtime.bound_attacker_lease(actor, session) else {
                        continue;
                    };
                    let Some(entity) = visible.players.iter().find(|p| p.actor == actor) else {
                        continue;
                    };
                    players.push((
                        EntityRef {
                            identity: actor.placement_identity(),
                            generation: entity.generation,
                        },
                        *lease.character_id().as_bytes(),
                    ));
                }
                (false, players)
            }
        };
        let viewed: Vec<[u8; 16]> = players.iter().map(|(_, character)| *character).collect();
        // The once-per-second read of the whole Channel answers without a write connection.
        let known = if in_house {
            None
        } else {
            self.host.owner_copies().guild_emblems(&fence, &viewed)
        };
        let emblems = match known {
            Some(emblems) => emblems,
            None => self
                .root
                .read_guild_emblems(
                    self.character,
                    self.holder,
                    fence,
                    self.host.resident_origin(admitted).await,
                    viewed,
                )
                .await
                .ok()??,
        };
        Some(
            players
                .iter()
                .filter_map(|(entity, character)| {
                    let (_, emblem) = emblems.iter().find(|(id, _)| id == character)?;
                    Some(GuildEmblem {
                        entity: *entity,
                        emblem: *emblem,
                    })
                })
                .collect(),
        )
    }
}
