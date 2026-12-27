//! Source-bound cannon use and recurring vulnerability in the excavation room.
use super::cannon_window::{Battery, Charge};
use super::*;
use crate::durability::consume_transform::{ConsumeTransformFences, ConsumeTransformRequest};
use crate::gameplay_transport::encounter_phases::{PaidEffect, PaidUse};
use crate::gameplay_transport::{item_ref_admission::NativeItemWeights, item_view::ItemKey};
use oteryn_gameplay_encounters::bosses::phase_controller::gates;
use oteryn_gameplay_quests::quest::make_believe;
use oteryn_protocol_oteryn::world_object::{UseIntent, UseTarget, encode_item_use_intent};

// The Crystal arena has walkable side platforms around the i20660 central void.

pub(super) fn upper_floor(at: MovementLocalPosition) -> bool {
    at.floor == EXCAVATION.upper_floor
        && (EXCAVATION.upper_x.0..=EXCAVATION.upper_x.1).contains(&at.x)
        && (EXCAVATION.upper_y.0..=EXCAVATION.upper_y.1).contains(&at.y)
}

pub(super) struct Attempt {
    boss: ExactActorRef,
    battery: Battery,
    roster_clock: u64,
    /// The time of the visit is over; it only waits for the loads that are still open.
    closing: bool,
    miners: Vec<ExactActorRef>,
    souls: super::mimar_souls::Roster,
}

impl Attempt {
    pub(super) fn arm(
        runtime: &mut ChannelRuntimeV1,
        actors: &[ExactActorRef],
        now: u64,
    ) -> Result<Self, crate::foundation::CarrierError> {
        let [boss, left, right, first_soul, second_soul] = *actors else {
            return Err(crate::foundation::CarrierError::PlanConflict);
        };
        if !runtime.matches_live_creature_identity(boss, make_believe::MIMAR.as_bytes())
            || ![first_soul, second_soul].into_iter().all(|soul| {
                runtime.matches_live_creature_identity(soul, make_believe::TRAPPED_SOUL.as_bytes())
            })
        {
            return Err(crate::foundation::CarrierError::CreatureTargetMismatch);
        }
        runtime.set_mimar_cannon_charge(left, 0)?;
        runtime.set_mimar_cannon_charge(right, 0)?;
        gates::protect(runtime, &[boss])?;
        Ok(Self {
            boss,
            battery: Battery::new([left, right]),
            roster_clock: now,
            closing: false,
            miners: Vec::new(),
            souls: super::mimar_souls::Roster::new([first_soul, second_soul], now),
        })
    }

    /// A battery without the checks of [`Self::arm`]: the boss, both cannons, both souls.
    #[cfg(test)]
    pub(super) fn unarmed(actors: [ExactActorRef; 5]) -> Self {
        let [boss, left, right, first_soul, second_soul] = actors;
        Self {
            boss,
            battery: Battery::new([left, right]),
            roster_clock: 0,
            closing: false,
            miners: Vec::new(),
            souls: super::mimar_souls::Roster::new([first_soul, second_soul], 0),
        }
    }

    /// Whether the visit of this battery must stay for a load whose answer is missing. After
    /// the first call nobody starts a new load.
    pub(super) fn waits_for_loads(&mut self, owes_load: impl Fn(ExactActorRef) -> bool) -> bool {
        self.closing = true;
        self.battery.cannons().into_iter().any(owes_load)
    }

    pub(super) fn next_due_us(&self) -> Option<u64> {
        [
            self.battery.deadline(),
            Some(self.roster_clock),
            Some(self.souls.next_due()),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    pub(super) fn tick_souls(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        creatures: &mut Vec<ExactActorRef>,
        cells: &crate::content::NativeEntryMovementCells,
        map: &BundleMap,
        now: u64,
    ) {
        self.souls
            .tick(runtime, self.boss, creatures, cells, map, now);
    }

    pub(super) fn refresh_miners(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        creatures: &mut Vec<ExactActorRef>,
        cells: &crate::content::NativeEntryMovementCells,
        map: &BundleMap,
        now: u64,
    ) {
        if self.roster_clock > now {
            return;
        }
        self.roster_clock = now.saturating_add(EXCAVATION.miner_wave_us);
        // Keep a miner's generation until its corpse settlement releases it.
        // The corpse projection outlives the actor slot, which the next wave can reuse.
        self.miners.retain(|&actor| {
            runtime.contains_live_creature(actor)
                || runtime.corpse_projection_pinned(actor)
                || (runtime.read_actor_position(actor).is_ok()
                    && runtime.remove_encounter_actor(actor).is_err())
        });
        creatures.retain(|actor| runtime.contains_live_creature(*actor));
        if !runtime.contains_live_creature(self.boss) {
            self.battery.reset();
            return;
        }
        let Ok(policy) = runtime.companion_policy(EXCAVATION.miner) else {
            return;
        };
        let health = policy.maximum_health;
        for (x, y) in EXCAVATION.miner_cells {
            if self.miners.len() == EXCAVATION.miner_cells.len() {
                break;
            }
            let at = MovementLocalPosition {
                x,
                y,
                floor: EXCAVATION.upper_floor,
            };
            if super::mimar_souls::arena_cell_free(at, runtime, cells, map)
                && let Ok(actor) = runtime.admit_encounter_actor(EXCAVATION.miner, health, at)
            {
                if runtime
                    .install_creature_policy(actor, EXCAVATION.miner)
                    .is_ok()
                {
                    self.miners.push(actor);
                    creatures.push(actor);
                } else {
                    let _ = runtime.remove_encounter_actor(actor);
                }
            }
        }
    }

    pub(super) fn tick(&mut self, runtime: &mut ChannelRuntimeV1, now: u64) {
        if self.battery.reset_due(now)
            && gates::protect(runtime, &[self.boss]).is_ok()
            && self
                .battery
                .cannons()
                .into_iter()
                .all(|cannon| runtime.set_mimar_cannon_charge(cannon, 0).is_ok())
        {
            self.battery.reset();
        }
    }

    fn load(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        cannon: ExactActorRef,
        command: CommandRef,
        now: u64,
    ) -> Result<Charge, crate::foundation::CarrierError> {
        let mut charged = self.battery.clone();
        let charge = charged
            .load(cannon, command, now)
            .ok_or(crate::foundation::CarrierError::PlanConflict)?;
        match charge {
            Charge::Loading(value) => runtime.set_mimar_cannon_charge(cannon, value)?,
            Charge::Firing => {
                runtime.set_mimar_cannon_charge(cannon, EXCAVATION.charge)?;
                gates::unprotect(runtime, &[self.boss])?;
                self.souls.open_custodian_gate();
            }
        }
        self.battery = charged;
        Ok(charge)
    }
}

/// What became of a taken Crystal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Load {
    Done,
    /// The cannon stands but takes no load now.
    Refused,
    /// The fight ended, so nothing is left to load.
    Gone,
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn use_mimar_crystal(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        selected: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        let Some(target) = intent.use_with else {
            return Ok(None);
        };
        let Some(native) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return Ok(None);
        };
        let Some(item_fence) = command.item_fence else {
            return Ok(None);
        };
        let wire = encode_item_use_intent(intent).map_err(|_| ())?;
        let cause = CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).map_err(|_| ())?,
        );
        let reject = |disposition| {
            Ok(Some(UseOutcome {
                disposition,
                ..UseOutcome::rejected()
            }))
        };
        let in_arena = |runtime: &ChannelRuntimeV1| {
            runtime.read_actor_position(actor).ok().filter(|origin| {
                origin.position().floor == EXCAVATION.lower_floor
                    && (EXCAVATION.lower_x.0..=EXCAVATION.lower_x.1).contains(&origin.position().x)
                    && (EXCAVATION.lower_y.0..=EXCAVATION.lower_y.1).contains(&origin.position().y)
            })
        };
        if in_arena(&*self.runtime.lock().await).is_none() {
            return Ok(None);
        }
        // A load whose answer got lost keeps its place in the cannon, so it comes first.
        self.settle_lost_uses().await;
        let Some(permit) = self.optional_spell_lane_permit().await else {
            return Err(());
        };
        let mut runtime = self.runtime.lock().await;
        let Some(origin) = in_arena(&runtime) else {
            return Ok(None);
        };
        if self.states.spell_states.lock().await.is_dead(actor) {
            return reject(UseDisposition::Rejected);
        }
        let Some(cannon) = runtime
            .visible_entities()
            .creatures
            .iter()
            .find(|entry| {
                entry.actor.placement_identity() == target.identity
                    && entry.generation == target.generation
                    && [make_believe::LEFT_CANNON, make_believe::RIGHT_CANNON]
                        .iter()
                        .any(|key| {
                            runtime.matches_live_creature_identity(entry.actor, key.as_bytes())
                        })
            })
            .map(|entry| entry.actor)
        else {
            return Ok(None);
        };
        let Ok(at) = runtime.read_actor_position(cannon) else {
            return Ok(None);
        };
        if origin.position().x.abs_diff(at.position().x) > 1
            || origin.position().y.abs_diff(at.position().y) > 1
        {
            return reject(UseDisposition::TooFar);
        }
        let read_attempt = |check: &mut dyn FnMut(&mut Attempt) -> Option<()>| {
            let mut visits = self.states.quest_callbacks.encounters.lock().ok()?;
            let entry = visits
                .returns
                .iter_mut()
                .map(|pending| &mut pending.visit)
                .find(|visit| {
                    visit
                        .participants
                        .contains(&(actor, command.game_session_id))
                        && visit
                            .mimar
                            .as_ref()
                            .is_some_and(|attempt| attempt.battery.cannons().contains(&cannon))
                })?;
            check(entry.mimar.as_mut()?)
        };
        let inventory = self
            .root
            .read_item_use_inventory(self.character, self.holder, item_fence)
            .await
            .map_err(|_| ())?;
        let definition = native
            .item_index()
            .and_then(|index| index.definition_ref("Item", EXCAVATION.crystal, "definition-r1"))
            .ok_or(())?;
        let wanted = inventory
            .backpack
            .iter()
            .flat_map(|container| &container.entries)
            .chain(inventory.nested.iter().map(|(_, entry)| entry))
            .map(|entry| &entry.item)
            .find(|item| {
                item.definition.production_key == EXCAVATION.crystal
                    && match intent.target {
                        UseTarget::Item(_) => {
                            selected == Some(ItemKey::Instance(item.item_instance_id))
                        }
                        UseTarget::ItemByDefinition(candidate) => candidate == definition,
                        _ => false,
                    }
            })
            .map(|item| item.item_instance_id);
        // The runtime lock is held across the durable write, so no other load
        // interleaves. A lost outcome stays an open paid use: its retry or the
        // Channel's own pass settles the load from the durable receipt.
        let recovered = wanted.is_none();
        let mut writer = None;
        let result = if let Some(source) = wanted {
            let waiting = {
                let states = self.states.spell_states.lock().await;
                states
                    .encounter_phases
                    .paid_uses
                    .cannon_loads(cannon, cause)
            };
            if !self
                .states
                .player_trades
                .physical(command.game_session_id, Some(source))
                || read_attempt(&mut |attempt| {
                    attempt.tick(&mut runtime, self.owner_now().get());
                    (!attempt.closing
                        && attempt.battery.can_load(cannon, waiting)
                        && runtime.contains_live_creature(attempt.boss))
                    .then_some(())
                })
                .is_none()
            {
                return reject(UseDisposition::Rejected);
            }
            writer = {
                let states = self.states.spell_states.lock().await;
                let uses = &states.encounter_phases.paid_uses;
                uses.open(cause, &wire, item_fence, PaidEffect::Cannon(cannon))
            };
            let Some(repeated) = writer.as_ref().map(|writer| writer.repeated) else {
                return reject(UseDisposition::Rejected);
            };
            let weights = NativeItemWeights(native).for_admission(self);
            let write = self.root.charge_mimar_cannon(
                ConsumeTransformFences {
                    permit: &permit,
                    recovery: self.character,
                    node: self.holder,
                    item: item_fence,
                },
                ConsumeTransformRequest {
                    command: cause,
                    source,
                    target: None,
                    intent: wire,
                },
                target,
                native,
                &weights,
            );
            #[cfg(test)]
            let write = crate::gameplay_transport::command_write::test_use_writer(write);
            match write.await {
                Ok(Some(result)) if result.disposition == UseDisposition::Committed => result,
                Ok(result) => {
                    // An earlier attempt of this command may still have taken the Crystal.
                    if !repeated {
                        self.close_paid_use(cause).await;
                    }
                    return reject(
                        result.map_or(UseDisposition::Rejected, |result| result.disposition),
                    );
                }
                // Only a pass that never started proves that the Crystal is still there.
                Err(error) => {
                    if error.is_holder_unavailable() && !repeated {
                        self.close_paid_use(cause).await;
                    }
                    return Err(());
                }
            }
        } else {
            match self
                .root
                .read_consume_transform_receipt(self.character, item_fence, cause, wire)
                .await
                .map_err(|_| ())?
            {
                Some(result)
                    if result.effects.get("cannon")
                        == Some(&serde_json::json!(target.identity))
                        && result
                            .effects
                            .get("generation")
                            .and_then(serde_json::Value::as_u64)
                            == Some(target.generation) =>
                {
                    result
                }
                _ => return Ok(None),
            }
        };
        let loaded = self.load_cannon(&mut runtime, cannon, cause);
        if loaded != Load::Refused {
            self.close_paid_use(cause).await;
        }
        drop(writer);
        // A settled receipt reports its durable spend even when the encounter moved on.
        if loaded != Load::Done && !recovered {
            return Err(());
        }
        reject(result.disposition)
    }

    /// Load the cannon with a taken Crystal, once per command.
    fn load_cannon(
        &self,
        runtime: &mut ChannelRuntimeV1,
        cannon: ExactActorRef,
        command: CommandRef,
    ) -> Load {
        let charge = {
            let Ok(mut visits) = self.states.quest_callbacks.encounters.lock() else {
                return Load::Gone;
            };
            let Some(attempt) = visits
                .returns
                .iter_mut()
                .filter_map(|pending| pending.visit.mimar.as_mut())
                .find(|attempt| attempt.battery.cannons().contains(&cannon))
            else {
                return Load::Gone;
            };
            if attempt.battery.has_loaded(command) {
                return Load::Done;
            }
            attempt.load(runtime, cannon, command, self.owner_now().get())
        };
        if matches!(charge, Ok(Charge::Firing)) {
            self.states
                .chat
                .push_quest_feedback(command.game_session_id(), EXCAVATION.discharge);
        }
        match charge {
            Ok(_) => Load::Done,
            Err(_) if runtime.contains_live_creature(cannon) => Load::Refused,
            Err(_) => Load::Gone,
        }
    }

    async fn close_paid_use(&self, command: CommandRef) {
        let states = self.states.spell_states.lock().await;
        states.encounter_phases.paid_uses.close(command);
    }

    /// Settle a load whose durable answer got lost: a taken Crystal still charges the cannon,
    /// also after its player left the fight. While the cannon stands but takes nothing (the
    /// battery just fired), the load waits for the next pass.
    pub(super) async fn settle_lost_load(
        &self,
        lost: &PaidUse,
        cannon: ExactActorRef,
        taken: bool,
    ) {
        let mut runtime = self.runtime.lock().await;
        let states = self.states.spell_states.lock().await;
        let uses = &states.encounter_phases.paid_uses;
        if taken && self.load_cannon(&mut runtime, cannon, lost.command) == Load::Refused {
            uses.defer(lost.command);
            return;
        }
        if taken || uses.is_lost(lost) {
            uses.close(lost.command);
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Excavation<'a> {
    miner: &'a str,
    miner_wave_us: u64,
    crystal: &'a str,
    miner_cells: [(i32, i32); 6],
    upper_x: (i32, i32),
    upper_y: (i32, i32),
    lower_x: (i32, i32),
    lower_y: (i32, i32),
    charge: u16,
    lower_floor: i16,
    upper_floor: i16,
    discharge: &'a str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static EXCAVATION: std::sync::LazyLock<Excavation<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../../content/quests/mimar-excavation.json"
    ))
    .expect("invalid mimar-excavation content")
});

#[test]
fn loads_excavation() {
    assert!(EXCAVATION.miner_wave_us > 0);
}
