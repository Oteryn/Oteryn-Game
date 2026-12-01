use super::*;
use crate::map::facts::QuestCallbackProjection;
use crate::map::view::EntryFacts;
use oteryn_gameplay_quests::quest::world_callbacks::Facing;

pub(super) fn facing(direction: Facing) -> crate::foundation::MovementFacing {
    use crate::foundation::MovementFacing as F;
    match direction {
        Facing::North => F::North,
        Facing::East => F::East,
        Facing::South => F::South,
        Facing::West => F::West,
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn prepare_quest_projection(
        &self,
        map: &BundleMap,
        callback: &Callback,
        close: bool,
        after: &mut EntryFacts,
    ) -> Result<Option<QuestCallbackProjection>, UseDisposition> {
        if let Some(pair) = callback.effects.paired_transform {
            return super::source_transforms::prepare_pair(map, pair, close).map(Some);
        }
        if let Some(target) = &callback.effects.target_transform {
            return super::source_transforms::prepare(map, target).map(Some);
        }
        if let Some(presence) = &callback.effects.item_presence {
            let pos = tile(presence.position);
            let facts = map
                .facts
                .movement_item_facts(presence.appearance)
                .ok_or(UseDisposition::Rejected)?;
            // Initially admit known walkable ladders; projections cannot mint portable value
            // or introduce collision without an owning collision catalogue.
            if map.facts.house_tile(pos)
                || facts.pickupable
                || !crate::map::floor::is_ladder_appearance(facts.appearance_id)
                || map.overlay.base().tile(pos.x, pos.y, pos.floor).is_none()
            {
                return Err(UseDisposition::Rejected);
            }
            return Ok(Some(QuestCallbackProjection::ItemPresence {
                position: pos,
                entry: facts,
            }));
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

    pub(super) async fn step_dynamic_quest_portal(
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
        let now = self.owner_now().get();
        let library_step = self
            .states
            .spell_states
            .lock()
            .await
            .encounter_phases
            .library_step_surface(entered.position(), now);
        let zelos_gate = entered.position()
            == oteryn_gameplay_encounters::bosses::phase_controller::king_zelos::GATE;
        let dynamic_to = map.facts.quest_portal_step(pos, self.owner_now().get());
        let zelos_legacy_exit = entered.position()
            == oteryn_gameplay_encounters::bosses::phase_controller::king_zelos::LEGACY_EXIT;
        if !library_step && !zelos_gate && !zelos_legacy_exit && dynamic_to.is_none() {
            return entered;
        }
        self.commit_portal_destination(
            permit,
            actor,
            session,
            entered,
            pos,
            library_step,
            |runtime, states| {
                if zelos_gate {
                    let destination = states.encounter_phases.zelos_gate_destination(
                        runtime,
                        actor,
                        session,
                        entered.position(),
                        self.owner_now().get() / 1000,
                    );
                    if destination.is_none() {
                        self.states.chat.push_quest_feedback(
                            session,
                            "Defeat all four Lich Knights to break the ritual.",
                        );
                    }
                    Some((destination.unwrap_or(origin.position()), None))
                } else if zelos_legacy_exit
                    && !states.encounter_phases.zelos_active(runtime)
                    && self.zelos_eligible(session)
                {
                    // A save parked inside the former guardian room can still reach the new lever.
                    let staging = self
                        .callback_content()
                        .iter()
                        .find(|callback| {
                            callback.key == "oteryn:quest-callback/questpc7-grave-knight-passage-4"
                        })
                        .and_then(|callback| callback.teleport)?;
                    Some((local(staging), None))
                } else {
                    let portal = dynamic_to.filter(|portal| {
                        map.facts.quest_portal_step(pos, self.owner_now().get()) == Some(*portal)
                    })?;
                    let to = portal.destination;
                    Some((
                        local(Position {
                            x: to.x,
                            y: to.y,
                            floor: to.floor,
                        }),
                        portal.arrival_effect,
                    ))
                }
            },
        )
        .await
    }

    pub(super) async fn commit_callback_portal(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        entered: MovementPositionSnapshot,
        (pos, to): (TilePos, TilePos),
        still_admitted: impl FnOnce() -> bool + Send,
    ) -> MovementPositionSnapshot {
        self.commit_portal_destination(permit, actor, session, entered, pos, false, |_, _| {
            still_admitted().then(|| {
                (
                    local(Position {
                        x: to.x,
                        y: to.y,
                        floor: to.floor,
                    }),
                    None,
                )
            })
        })
        .await
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "the live movement and route evidence are explicit"
    )]
    async fn commit_portal_destination(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        entered: MovementPositionSnapshot,
        pos: TilePos,
        library_step: bool,
        destination: impl FnOnce(
            &ChannelRuntimeV1,
            &ChannelSpellStates,
        ) -> Option<(MovementLocalPosition, Option<u16>)>
        + Send,
    ) -> MovementPositionSnapshot {
        let Some(map) = self.bundle_map() else {
            return entered;
        };
        let optional_pvp = self.special_movement_policy(permit, actor, session).await;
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
        let blocked = super::super::pvp_live::pz_blocked(&states, actor, session, self.owner_now());
        let (snapshot, arrival_effect) = if library_step {
            let now = self.owner_now().get();
            let mut outfit = None;
            let next = states.encounter_phases.library_step(
                entered.position(),
                now,
                |key, fight, appearance, action| {
                    use oteryn_gameplay_encounters::bosses::phase_controller::secret_library::{
                        TOME_ACTION, VORTEX_ACTION,
                    };
                    if !fight.admitted_step(&runtime, actor, session)
                        || !map
                            .facts
                            .encounter_step_item_present(key, pos, appearance, action)
                    {
                        return None;
                    }
                    match action {
                        TOME_ACTION => {
                            let (slot, to) =
                                fight.free_side_room(now, entered.position(), actor)?;
                            let closed = crate::map::floor::BundleDoors(&map.facts);
                            let proof = crate::map::floor::prepare_quest_callback_teleport(
                                &runtime,
                                &self.movement_cells,
                                actor,
                                session,
                                entered,
                                to,
                                blocked,
                                &closed,
                            )
                            .ok()?;
                            let snapshot = runtime.commit_source_step(proof).ok()?;
                            fight.enter_side_room(slot, actor, session, now);
                            Some(snapshot)
                        }
                        VORTEX_ACTION => {
                            let player = states.get(&runtime, actor, session)?;
                            let next = library_vortex_outfit(self, player, actor, key, now)?;
                            if !map
                                .facts
                                .project_encounter_step_item(key, pos, appearance, action, true)
                            {
                                return None;
                            }
                            fight.consume_vortex(entered.position());
                            outfit = Some(next);
                            Some(entered)
                        }
                        _ => None,
                    }
                },
            );
            if let Some(outfit) = outfit {
                if states.commit(&runtime, actor, session, outfit) {
                    self.states
                        .chat
                        .push_quest_feedback(session, "The remains deporalize you temporarily.");
                    map.facts.emit_movement_effect(pos, 12);
                }
                return entered;
            }
            let Some(snapshot) = next else {
                return entered;
            };
            (snapshot, None)
        } else {
            let Some((to, arrival_effect)) = destination(&runtime, &states) else {
                return entered;
            };
            let closed = crate::map::floor::BundleDoors(&map.facts);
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
            (snapshot, arrival_effect)
        };
        let to = snapshot.position();
        if let Some(effect) = arrival_effect
            && let Some(destination) = native(to)
        {
            map.facts.emit_movement_effect(destination, effect);
        } else if pos == tile(oteryn_gameplay_quests::quest::dreamer_fire_bug::SOURCE)
            && let Some(destination) = native(to)
            && destination == tile(oteryn_gameplay_quests::quest::dreamer_fire_bug::DESTINATION)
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

fn library_vortex_outfit(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: &crate::spell::cast::PlayerSpellState,
    actor: ExactActorRef,
    phase_key: u64,
    now: u64,
) -> Option<crate::spell::cast::PlayerSpellState> {
    use crate::foundation::{
        ApplicationFacts, ConditionDefinition, ConditionSourceKind, ConditionValues,
    };
    use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};
    const LOOK_TYPE: u32 = 1065;
    let native = owner.active_generation?.native_gameplay()?;
    let appearance = native.spell_appearances()?.for_look_type(LOOK_TYPE)?;
    let definition = ConditionDefinition::new(
        "library.mazzinor-vortex",
        1,
        ConditionValues::Outfit {
            look_type: LOOK_TYPE,
            duration_ms: 30_000,
        },
    )?
    .with_appearance(appearance.selection())?;
    let mut occurrence = [0; 16];
    occurrence[..8].copy_from_slice(&phase_key.to_be_bytes());
    occurrence[8..].copy_from_slice(&actor.placement_identity()[..8]);
    let root = GameplayDecisionRoot::from_bytes(native.source_digest());
    let mut next = player.clone();
    next.conditions
        .apply(
            &definition,
            Some("source:mazzinor-vortex".to_owned()),
            ConditionSourceKind::Field,
            &[],
            &ApplicationFacts {
                now,
                base_speed: u16::try_from(player.owned_base_speed()).ok()?,
                mana_shield_capacity: 0,
                target_reentry_protected: false,
                source_reentry_protected: false,
                target_is_player: true,
                decision_root: &root,
                occurrence: DecisionOccurrenceId::from_bytes(occurrence),
            },
        )
        .ok()?;
    next.source_set_batch_revision(player.revision().checked_add(1)?);
    Some(next)
}
