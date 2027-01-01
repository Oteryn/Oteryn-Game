//! Visible-player filter facts; no Account IDs, other Guild IDs, ranks or private roster data.

use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use crate::spell::Vocation;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    AdmissionRefusal, AdmittedSession,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_look::{
    RuntimeLook, runtime_look_creature,
};
use oteryn_protocol_oteryn::battle_metadata::{PlayerMetadata, encode_reply};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

pub fn vocation_family(vocation: Vocation) -> u8 {
    match vocation {
        Vocation::None => 0,
        Vocation::Sorcerer | Vocation::MasterSorcerer => 1,
        Vocation::Druid | Vocation::ElderDruid => 2,
        Vocation::Paladin | Vocation::RoyalPaladin => 3,
        Vocation::Knight | Vocation::EliteKnight => 4,
        Vocation::Monk | Vocation::ExaltedMonk => 5,
    }
}

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    pub async fn battle_metadata_page(
        &self,
        admitted: AdmittedSession,
        refs: &[EntityRef],
        include_summons: bool,
    ) -> Option<Vec<u8>> {
        let actor = admitted.runtime_actor?;
        let fence = admitted.item_fence?;
        let mut rows = refs
            .iter()
            .map(|entity| PlayerMetadata {
                entity: *entity,
                vocation: None,
                same_guild: None,
            })
            .collect::<Vec<_>>();
        let observations = {
            let mut runtime = self.runtime.lock().await;
            if !oteryn_gameplay_dispatch_core::gameplay_transport::battle_instinct_status::actor_is_current(&runtime, admitted) {
                return None;
            }
            let mut observations = Vec::new();
            for (index, reference) in refs.iter().enumerate() {
                if let Ok(RuntimeLook::Player {
                    actor: target,
                    session,
                    ..
                }) = runtime_look_creature(
                    &mut runtime,
                    self.states.chat.npc_talk(),
                    actor,
                    *reference,
                ) {
                    rows[index].vocation =
                        self.states.spell_states.try_lock().ok().and_then(|states| {
                            states
                                .get(&runtime, target, session)
                                .map(|state| vocation_family(state.character_facts().vocation))
                        });
                    let character = runtime
                        .bound_attacker_lease(target, session)
                        .ok()
                        .map(|lease| *lease.character_id().as_bytes());
                    observations.push((index, target, session, character));
                }
            }
            observations
        };
        let characters = observations
            .iter()
            .filter_map(|(index, _, _, character)| character.map(|character| (*index, character)))
            .collect::<Vec<_>>();
        if !characters.is_empty() {
            let ids = characters
                .iter()
                .map(|(_, character)| *character)
                .collect::<Vec<_>>();
            let retry = oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(self.root);
            let allies = retry
                .retry_unavailable(async || {
                    self.root
                        .read_battle_guild_allies(self.character, self.holder, fence, &ids)
                        .await
                        .map_err(|error| match error {
                            crate::durability::guild::GuildError::Unavailable(error)
                                if error.is_holder_unavailable() =>
                            {
                                AdmissionRefusal::Unavailable
                            }
                            _ => AdmissionRefusal::Rejected,
                        })
                })
                .await
                .ok();
            if let Some(allies) = allies {
                for ((index, _), same) in characters.iter().zip(allies) {
                    rows[*index].same_guild = Some(same);
                }
            }
        }
        let mut runtime = self.runtime.lock().await;
        if !oteryn_gameplay_dispatch_core::gameplay_transport::battle_instinct_status::actor_is_current(&runtime, admitted) {
            return None;
        }
        for (index, target, session, character) in observations {
            let current = matches!(runtime_look_creature(&mut runtime,self.states.chat.npc_talk(),actor,refs[index]),Ok(RuntimeLook::Player {actor:current,session:current_session,..}) if current==target && current_session==session);
            let same_character = character.is_none_or(|character| {
                runtime
                    .bound_attacker_lease(target, session)
                    .is_ok_and(|lease| lease.character_id().as_bytes() == &character)
            });
            if !current || !same_character {
                rows[index].vocation = None;
                rows[index].same_guild = None;
            }
        }
        if include_summons {
            // Validate current placement and view under the same runtime lock
            // as the combat ownership observation. Only the flag leaves here.
            let mut summons = Vec::new();
            for row in &rows {
                if row.vocation.is_some() || row.same_guild.is_some() {
                    continue;
                }
                if let Ok(RuntimeLook::Text(_)) = runtime_look_creature(
                    &mut runtime,
                    self.states.chat.npc_talk(),
                    actor,
                    row.entity,
                ) && let Some(target) = runtime.placed_actor_named(row.entity.identity)
                    && runtime.companion_snapshot(target).is_ok_and(|snapshot| {
                        snapshot.state.master.is_some()
                            || runtime.native_summon_master(target).is_some()
                    })
                {
                    summons.push(row.entity);
                }
            }
            drop(runtime);
            return oteryn_protocol_oteryn::battle_metadata::encode_actor_reply(&rows, &summons);
        }
        // The rows are owned: the Channel does not wait for their bytes.
        drop(runtime);
        encode_reply(&rows)
    }
}
