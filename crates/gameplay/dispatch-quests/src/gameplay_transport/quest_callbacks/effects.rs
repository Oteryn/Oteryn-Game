//! Part of `gameplay_transport::quest_callbacks::effects`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ExactActorRef, GameSessionId, MovementPositionSnapshot};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::boot::BundleMap;
use crate::map::facts::QuestCallbackProjection;
use crate::map::overlay::TilePos;
use crate::map::view::{EntryFacts, MapFacts, placement_key};
use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::underwater_drown::underwater;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::native;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::{local, tile};
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Facing, Position};
use oteryn_protocol_oteryn::world_object::UseDisposition;

pub fn facing(direction: Facing) -> crate::foundation::MovementFacing {
    use crate::foundation::MovementFacing as F;
    match direction {
        Facing::North => F::North,
        Facing::East => F::East,
        Facing::South => F::South,
        Facing::West => F::West,
    }
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub fn prepare_quest_projection(
        &self,
        map: &BundleMap,
        callback: &Callback,
        close: bool,
        after: &mut EntryFacts,
    ) -> Result<Option<QuestCallbackProjection>, UseDisposition> {
        if let Some(pair) = callback.effects.paired_transform {
            return crate::gameplay_transport::quest_callbacks::source_transforms::prepare_pair(
                map, pair, close,
            )
            .map(Some);
        }
        if let Some(target) = &callback.effects.target_transform {
            return crate::gameplay_transport::quest_callbacks::source_transforms::prepare(
                map, target,
            )
            .map(Some);
        }
        if let Some(presence) = &callback.effects.item_presence {
            let pos = tile(presence.position);
            let facts = map
                .facts
                .movement_item_facts(presence.appearance)
                .ok_or(UseDisposition::Rejected)?;
            // Only fixed legitimate overlays may project through this owner.
            let beregar_portal = callback.key
                == crate::gameplay_transport::quest_callbacks::pythius_portal::OPEN
                && (pos.x, pos.y, pos.floor, facts.appearance_id) == PORTAL_BINDINGS.pythius;
            let source_projection = beregar_portal
                || crate::map::floor::is_ladder_appearance(facts.appearance_id)
                || oteryn_gameplay_quests::quest::shards_laboratory::is_seal_rune(
                    callback, presence,
                );
            if map.facts.house_tile(pos)
                || facts.pickupable
                || !source_projection
                || map.overlay.base().tile(pos.x, pos.y, pos.floor).is_none()
            {
                return Err(UseDisposition::Rejected);
            }
            return Ok(Some(QuestCallbackProjection::ItemPresence {
                position: pos,
                entry: facts,
            }));
        }
        if callback
            .effects
            .scene
            .as_ref()
            .is_some_and(|s| s.machine.is_some())
        {
            return super::scene::machine::prepare(map, callback, after);
        }
        if callback.effects.scene.is_some() {
            return self.prepare_quest_scene(map, callback, close);
        }
        if let Some(pair) = &callback.effects.portals {
            let facts = map
                .facts
                .movement_item_facts(pair.appearance)
                .ok_or(UseDisposition::Rejected)?;
            if facts.pickupable {
                return Err(UseDisposition::Rejected);
            }
            let endpoint = |index: usize| {
                let portal = &pair.portals[index];
                let at = tile(portal.position);
                let to = tile(portal.destination);
                if map.facts.house_tile(at)
                    || map.facts.house_tile(to)
                    || map.overlay.base().tile(at.x, at.y, at.floor).is_none()
                    || map.overlay.base().tile(to.x, to.y, to.floor).is_none()
                {
                    return Err(UseDisposition::Rejected);
                }
                Ok((at, to, facts))
            };
            let expires = pair
                .lifetime_us
                .map(|delay| {
                    self.owner_now()
                        .get()
                        .checked_add(delay)
                        .ok_or(UseDisposition::Exhausted)
                })
                .transpose()?;
            return Ok(Some(QuestCallbackProjection::Portals {
                endpoints: [endpoint(0)?, endpoint(1)?],
                expires,
            }));
        }
        if let Some(cycle) = &callback.effects.item_cycle {
            let pos = tile(cycle.position);
            if map.facts.house_tile(pos) {
                return Err(UseDisposition::Rejected);
            }
            let base = map
                .overlay
                .base()
                .tile(pos.x, pos.y, pos.floor)
                .ok_or(UseDisposition::Rejected)?;
            let mut candidates = base
                .ids()
                .iter()
                .zip(base.depths())
                .filter(|(_, d)| **d == 0)
                .enumerate()
                .filter_map(|(o, (id, _))| {
                    let ordinal = u8::try_from(o).ok()?;
                    let k = placement_key(pos, ordinal)?;
                    let facts = map.facts.base_entry(pos, ordinal, *id)?;
                    (facts.appearance_id == cycle.remove && !map.facts.base_hidden(k)).then_some(k)
                });
            let remove = candidates.next();
            if candidates.next().is_some() {
                return Err(UseDisposition::Rejected);
            }
            // Crystal's asymmetric branch never resurrects the removed 1270.
            // A subsequent use without it creates 1025 without toggling the lever.
            let create = if close || remove.is_none() {
                if !close {
                    after.appearance_id = callback.lever.ok_or(UseDisposition::Rejected)?[0];
                }
                Some(
                    map.facts
                        .movement_item_facts(cycle.create)
                        .ok_or(UseDisposition::Rejected)?,
                )
            } else {
                None
            };
            if create.is_some_and(|facts| facts.pickupable) {
                return Err(UseDisposition::Rejected);
            }
            return Ok(Some(QuestCallbackProjection::ItemCycle {
                position: pos,
                remove: if create.is_none() { remove } else { None },
                create,
            }));
        }
        Ok(None)
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "one portal step binds the exact actor, session, entry and arrival effect"
    )]
    pub async fn commit_callback_portal(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        entered: MovementPositionSnapshot,
        (pos, to): (TilePos, TilePos),
        arrival_effect: Option<u16>,
        still_admitted: impl FnOnce() -> bool + Send,
    ) -> MovementPositionSnapshot {
        let Some(map) = self.bundle_map() else {
            return entered;
        };
        let optional_pvp = match self
            .host
            .special_movement_policy(permit, actor, session)
            .await
        {
            Ok(policy) => policy,
            Err(busy) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(busy);
                return entered;
            }
        };
        let locks = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                let runtime = self.runtime.lock().await;
                if let Ok(states) = self.states.spell_states.try_lock() {
                    break (runtime, states);
                }
                // Keep the established runtime -> spell-state lock order, but
                // wait for a busy state owner without holding the runtime.
                drop(runtime);
                drop(self.states.spell_states.lock().await);
            }
        })
        .await;
        let Ok((mut runtime, mut states)) = locks else {
            return entered;
        };
        if runtime.read_actor_position(actor) != Ok(entered)
            || states.is_dead(actor)
            || !states.spell_idle(&runtime, actor, session)
            || !self.states.player_trades.physical(session, None)
        {
            return entered;
        }
        if vortex {
            crate::gameplay_transport::encounter_phases::health_limits::cleanse(
                &mut runtime, &mut states, actor, session, self.owner_now().get() / 1000,
            );
            return entered;
        }
        // The policy lookup awaited outside the owner. A lever/expiry may have
        // removed the pair while it was in flight; never teleport through that stale read.
        if !still_admitted() {
            return entered;
        }
        let closed = crate::map::floor::BundleDoors(&map.facts);
        let blocked =
            oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::locks::pz_blocked(
                &states,
                actor,
                session,
                self.owner_now(),
            );
        let Ok(proof) = crate::map::floor::prepare_quest_callback_teleport(
            &runtime,
            &self.movement_cells,
            actor,
            session,
            entered,
            local(Position {
                x: to.x,
                y: to.y,
                floor: to.floor,
            }),
            blocked,
            &closed,
        ) else {
            return entered;
        };
        let Ok(snapshot) = runtime.commit_source_step(proof) else {
            return entered;
        };
        if let Some(effect) = arrival_effect {
            map.facts.emit_movement_effect(to, effect);
        } else if pos == tile(oteryn_gameplay_quests::quest::dreamer_fire_bug::SOURCE)
            && to == tile(oteryn_gameplay_quests::quest::dreamer_fire_bug::DESTINATION)
        {
            map.facts.emit_movement_effect(to, 11);
        }
        states.stage_special_movement_step(
            &runtime,
            map,
            actor,
            session,
            self.owner_now().get(),
            Some(entered.position()),
            snapshot.position(),
            optional_pvp,
        );
        states.stage_underwater_step(
            &runtime,
            actor,
            session,
            self.owner_now().get(),
            underwater(map, entered.position()),
            underwater(map, snapshot.position()),
        );
        snapshot
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortalBindings<'a> {
    pub ritual: &'a str,
    pub pythius: (u16, u16, i8, u16),
    pub questpc7_grave_knight_passage_4: &'a str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static PORTAL_BINDINGS: std::sync::LazyLock<PortalBindings<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/quests/callback-portals.json"
        ))
        .expect("invalid callback-portals content")
    });

#[test]
pub fn loads_portal_bindings() {
    assert!(PORTAL_BINDINGS.pythius.3 > 0);
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn step_dynamic_quest_portal(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
    ) -> MovementPositionSnapshot {
        let Some(map) = self.bundle_map() else {
            return entered;
        };
        let Some(pos) = native(entered.position()) else {
            return entered;
        };
        let zelos_gate = entered.position()
            == oteryn_gameplay_encounters::bosses::phase_controller::king_zelos::GATE;
        let portal = map.facts.quest_portal_step(pos, self.owner_now().get());
        let dynamic_to = portal.map(|portal| portal.destination);
        let zelos_legacy_exit = entered.position()
            == oteryn_gameplay_encounters::bosses::phase_controller::king_zelos::LEGACY_EXIT;
        let vortex = entered.position()
            == oteryn_gameplay_encounters::bosses::phase_controller::king_zelos::KING_POST;
        if !vortex && !zelos_gate && !zelos_legacy_exit && portal.is_none() {
            return entered;
        }
        let optional_pvp = match self
            .host
            .special_movement_policy(permit, actor, session)
            .await
        {
            Ok(policy) => policy,
            Err(busy) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(busy);
                return entered;
            }
        };
        let locks = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                let runtime = self.runtime.lock().await;
                if let Ok(states) = self.states.spell_states.try_lock() {
                    break (runtime, states);
                }
                // Keep the established runtime -> spell-state lock order, but
                // wait for a busy state owner without holding the runtime.
                drop(runtime);
                drop(self.states.spell_states.lock().await);
            }
        })
        .await;
        let Ok((mut runtime, mut states)) = locks else {
            return entered;
        };
        if runtime.read_actor_position(actor) != Ok(entered)
            || states.is_dead(actor)
            || !states.spell_idle(&runtime, actor, session)
            || !self.states.player_trades.physical(session, None)
        {
            return entered;
        }
        if vortex {
            crate::gameplay_transport::encounter_phases::health_limits::cleanse(
                &mut runtime, &mut states, actor, session, self.owner_now().get() / 1000,
            );
            return entered;
        }
        // The policy lookup awaited outside the owner. A lever/expiry may have
        // removed the pair while it was in flight; never teleport through that stale read.
        let to = if zelos_gate {
            let destination = states.encounter_phases.zelos_gate_destination(
                &runtime,
                actor,
                session,
                entered.position(),
                self.owner_now().get() / 1000,
            );
            if destination.is_none() {
                self.states
                    .chat
                    .push_quest_feedback(session, PORTAL_BINDINGS.ritual);
            }
            destination.unwrap_or(origin.position())
        } else if zelos_legacy_exit
            && !states.encounter_phases.zelos_active(&runtime)
            && self.zelos_eligible(session)
        {
            // A save parked inside the former guardian room can still reach the new lever.
            let Some(staging) = self
                .host
                .callback_content()
                .iter()
                .find(|callback| callback.key == PORTAL_BINDINGS.questpc7_grave_knight_passage_4)
                .and_then(|callback| callback.teleport)
            else {
                return entered;
            };
            local(staging)
        } else {
            let Some(portal) = portal.filter(|portal| {
                map.facts.quest_portal_step(pos, self.owner_now().get()) == Some(*portal)
            }) else {
                return entered;
            };
            local(Position {
                x: portal.destination.x,
                y: portal.destination.y,
                floor: portal.destination.floor,
            })
        };
        let closed = crate::map::floor::BundleDoors(&map.facts);
        let blocked =
            oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::locks::pz_blocked(
                &states,
                actor,
                session,
                self.owner_now(),
            );
        let Ok(proof) = crate::map::floor::prepare_quest_callback_teleport(
            &runtime,
            &self.movement_cells,
            actor,
            session,
            entered,
            to,
            blocked,
            &closed,
        ) else {
            return entered;
        };
        let Ok(snapshot) = runtime.commit_source_step(proof) else {
            return entered;
        };
        if let Some(effect) = portal
            .and_then(|portal| portal.arrival_effect)
            .filter(|_| !zelos_gate && !zelos_legacy_exit)
            && let Some(destination) = native(to)
        {
            map.facts.emit_movement_effect(destination, effect);
        } else if pos == tile(oteryn_gameplay_quests::quest::dreamer_fire_bug::SOURCE)
            && dynamic_to
                == Some(tile(
                    oteryn_gameplay_quests::quest::dreamer_fire_bug::DESTINATION,
                ))
            && let Some(destination) = native(to)
        {
            map.facts.emit_movement_effect(destination, 11);
        }
        states.stage_special_movement_step(
            &runtime,
            map,
            actor,
            session,
            self.owner_now().get(),
            Some(entered.position()),
            snapshot.position(),
            optional_pvp,
        );
        states.stage_underwater_step(
            &runtime,
            actor,
            session,
            self.owner_now().get(),
            underwater(map, entered.position()),
            underwater(map, snapshot.position()),
        );
        snapshot
    }
}
