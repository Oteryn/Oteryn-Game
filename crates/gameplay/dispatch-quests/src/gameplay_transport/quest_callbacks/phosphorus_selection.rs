//! Compose a W21 Start with the literal authenticated quest lever.

use crate::durability::quest_world_callback::QuestWorldPartyMember;
use crate::durability::quest_world_callback::phosphorus_world::PhosphorusSelection;
use crate::foundation::{CommandId, CommandRef, RuntimeScopeRefV1};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::view::MapFacts;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{AdmittedSession, UseCommand};
use oteryn_gameplay_quests::quest::make_believe::phosphorus_encounter;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn use_selected_phosphorus_lever(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
        context: [u8; 16],
        difficulty: u16,
    ) -> Option<bool> {
        let map = self.bundle_map()?;
        let callback = self
            .host
            .callback_content()
            .iter()
            .find(|callback| phosphorus_encounter(callback))?;
        let encounter = callback.effects.encounter.as_ref()?;
        let native = callback.selector.native.as_ref()?;
        let key = crate::map::view::placement_key(
            oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::tile(
                native.position,
            ),
            native.ordinal,
        )?;
        if !oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::matches(
            map, callback, key,
        ) {
            return None;
        }
        let (Some(actor), Ok(id)) = (admitted.runtime_actor, CommandId::new(command_id)) else {
            return Some(false);
        };
        let session = admitted.game_session_id;
        let command = CommandRef::new(session, id);
        let (scope, members) = {
            let runtime = self.runtime.lock().await;
            let scope = runtime.encounter_owner_scope();
            if !matches!(scope.0, RuntimeScopeRefV1::Channel { .. })
                || !runtime.read_actor_position(actor).ok().is_some_and(|at| {
                    encounter.players.iter().any(|seat| {
                        oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::local(
                            seat.from,
                        ) == at.position()
                    })
                })
            {
                return Some(false);
            }
            let Ok(candidates) = runtime.positioned_melee_census() else {
                return Some(false);
            };
            let members = encounter
                .players
                .iter()
                .filter_map(|seat| {
                    candidates.iter().find_map(|(actor, at, session)| {
                        let session = (*session)?;
                        (at.position() == oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::local(seat.from)).then_some((*actor, *at, session))
                    })
                })
                .collect::<Vec<_>>();
            (scope, members)
        };
        let mut selected = Vec::with_capacity(members.len());
        for (actor, at, session) in members {
            let Ok(Some(entry)) = self.current_quest_fence(session).await else {
                return Some(false);
            };
            if (entry.runtime_scope, entry.scope_ownership_generation) != scope {
                return Some(false);
            }
            selected.push(QuestWorldPartyMember {
                character: *entry.character_id.as_bytes(),
                session: *session.as_bytes(),
                connection_generation: entry.connection_generation.get(),
                lease_generation: entry.character_lease_generation,
                scope_generation: entry.scope_ownership_generation.get(),
                actor_placement: actor.placement_identity(),
                movement_revision: at.revision(),
            });
        }
        let Ok(difficulty) = u8::try_from(difficulty) else {
            return Some(false);
        };
        let selection = PhosphorusSelection {
            context,
            difficulty,
            members: selected,
        };
        {
            let Ok(mut pending) = self.states.quest_callbacks.phosphorus_selections.lock() else {
                return Some(false);
            };
            if pending
                .get(&command)
                .is_some_and(|retained| retained != &selection)
            {
                return Some(false);
            }
            pending.insert(command, selection);
        }
        let mut placement = map.overlay.base().digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        let used = self
            .host
            .use_quest_callback(
                actor,
                UseCommand {
                    game_session_id: session,
                    command_id,
                    item_fence: admitted.item_fence,
                },
                map,
                &WorldObjectTarget {
                    placement,
                    expected_revision: map.facts.object_revision(key),
                },
            )
            .await;
        if !self.host.has_pending_quest_callback(session)
            && let Ok(mut pending) = self.states.quest_callbacks.phosphorus_selections.lock()
        {
            pending.remove(&command);
        }
        Some(used.is_some_and(|outcome| outcome.disposition == UseDisposition::Committed))
    }
}
