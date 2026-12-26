//! Owner-cycle work for the solo eastern Citadel encounter.
use super::*;
use oteryn_protocol_oteryn::{analyser::AnalyserDamageSource, zones_nologout::ServerMessage};

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::encounter::moonsnow::Attempt;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::encounter::moonsnow::FLOCK;

pub(super) const ENTRY: &str = "oteryn:quest-callback/authored-shards/magnolia-entry";

fn say(owner: &ComposedFreshAdmission<'_, '_, '_>, session: GameSessionId, line: &str) {
    owner
        .states
        .server_messages
        .send_current(session, ServerMessage::StatusText(line.into()));
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport::quest_callbacks) fn tick_moonsnow(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        visits: &mut EncounterVisits,
        map: &BundleMap,
    ) {
        let now = self.owner_now().get();
        let scope = runtime.encounter_owner_scope();
        let mut show_escape = false;
        for visit in visits.returns.iter_mut().map(|pending| &mut pending.visit) {
            let (Some(attempt), [(player, session)]) =
                (&mut visit.moonsnow, visit.participants.as_slice())
            else {
                continue;
            };
            if visit.abandonment_scope != Some(scope)
                || !runtime.read_actor_position(*player).is_ok_and(|cell| {
                    let at = cell.position();
                    room_contains(&visit.room, at) || attempt.contains_escape_corridor(at)
                })
                || states.is_dead(*player)
            {
                continue;
            }
            if !attempt.escape_open && runtime.retains_corpse_projection(attempt.boss) {
                attempt.escape_open = true;
                say(self, *session, FLOCK.collapse);
            }
            show_escape |= attempt.escape_open;
            if runtime.moonsnow_revival_due(attempt.boss) {
                if states
                    .apply_creature_damage_kind(
                        runtime,
                        *player,
                        *session,
                        FLOCK.ice_damage,
                        crate::player_lethal::PlayerHitKind::Ice,
                        crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now),
                        AnalyserDamageSource::Creature(None),
                    )
                    .is_some()
                {
                    runtime.finish_moonsnow_revival(attempt.boss);
                    say(self, *session, FLOCK.victory);
                    if let Some(at) = runtime
                        .read_actor_position(*player)
                        .ok()
                        .and_then(|at| native(at.position()))
                    {
                        map.facts.emit_movement_effect(at, FLOCK.effect);
                    }
                }
            } else if attempt.bring_birds(runtime, &mut visit.creatures, now) {
                say(self, *session, FLOCK.feast);
            }
        }
        super::escape_sources::sync(map, show_escape);
    }

    pub(in crate::gameplay_transport) fn play_moonsnow_fiddle(
        &self,
        runtime: &ChannelRuntimeV1,
        player: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        let Ok(position) = runtime.read_actor_position(player) else {
            return false;
        };
        let Ok(mut visits) = self.states.quest_callbacks.encounters.lock() else {
            return false;
        };
        let scope = runtime.encounter_owner_scope();
        let Some(visit) = visits
            .returns
            .iter_mut()
            .map(|pending| &mut pending.visit)
            .find(|visit| {
                visit.abandonment_scope == Some(scope)
                    && visit.participants.as_slice() == [(player, session)]
                    && visit.moonsnow.is_some()
                    && room_contains(&visit.room, position.position())
            })
        else {
            return false;
        };
        let played = visit
            .moonsnow
            .as_mut()
            .is_some_and(|attempt| attempt.delay_birds(runtime, self.owner_now().get()));
        if played {
            say(self, session, FLOCK.song);
        }
        played
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn try_moonsnow_fiddle(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: super::super::super::item_view::ItemKey,
    ) -> Option<UseOutcome> {
        use super::super::super::item_view::ItemKey;
        let ItemKey::Instance(id) = item else {
            return None;
        };
        let fence = command.item_fence?;
        if super::super::super::use_admission::rules_out(command, Some(item), |definition| {
            definition.production_key == FLOCK.fiddle
        }) {
            return None;
        }
        let in_room = |at: MovementLocalPosition| {
            at.floor == FLOCK.floor
                && (FLOCK.fiddle_x.0..=FLOCK.fiddle_x.1).contains(&at.x)
                && (FLOCK.fiddle_y.0..=FLOCK.fiddle_y.1).contains(&at.y)
        };
        if !self
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .is_ok_and(|at| in_room(at.position()))
        {
            return None;
        }
        let _permit = self.optional_spell_lane_permit().await?;
        let inventory = self
            .root
            .read_item_use_inventory(self.character, self.holder, fence)
            .await
            .ok()?;
        let selected = inventory
            .backpack
            .iter()
            .flat_map(|bag| bag.entries.iter())
            .chain(inventory.nested.iter().map(|(_, item)| item))
            .any(|entry| {
                entry.item.item_instance_id == id
                    && entry.item.definition.production_key == FLOCK.fiddle
            });
        if !selected {
            return None;
        }
        let (runtime, states) = self.lock_callback_guards().await;
        let played = !states.is_dead(actor)
            && states.spell_idle(&runtime, actor, command.game_session_id)
            && self
                .states
                .player_trades
                .physical(command.game_session_id, Some(id))
            && self.play_moonsnow_fiddle(&runtime, actor, command.game_session_id);
        Some(UseOutcome {
            disposition: if played {
                UseDisposition::Committed
            } else {
                UseDisposition::NotPossible
            },
            ..UseOutcome::rejected()
        })
    }
}
