//! Native monster profiles, synchronous summons and the existing physical melee owner.
//! Uses the actual positioned census, bound Creature policies and existing AI-4
//! owner. Ordinary creatures use their independent Movement-owner step deadlines.
#[cfg(test)]
use crate::movement::relocate::{accepted_entry_movement, cell_open, creature_cell_admissible};

use super::{
    ComposedFreshAdmission,
    source_death::{KillDrainError, KillOutcome},
};
#[cfg(test)]
use crate::content::LogicalCell;
use crate::content::QualifiedNativeEntryRoom;
use crate::foundation::ChannelRuntimeV1;
#[cfg(test)]
use crate::foundation::GameSessionId;
#[cfg(test)]
use crate::foundation::MovementLocalPosition;
#[cfg(test)]
use crate::foundation::owner_timer::SemanticTimeMicros;

#[cfg(test)]
use oteryn_gameplay_dispatch_monsters::gameplay_transport::monster_ai_cycle::{bundle_cells, current_player_target};
#[cfg(any(test, feature = "test-support"))]
pub use oteryn_gameplay_dispatch_monsters::gameplay_transport::monster_ai_cycle::drive_owner_spawns;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_monsters::gameplay_transport::monster_ai_cycle::melee_targets;
#[cfg(test)]
use oteryn_gameplay_dispatch_monsters::gameplay_transport::monster_ai_cycle::{
    backlog_runs_on, local_target_indices, next_monster_ai_pass_us, swing_window, think_candidates,
};
use oteryn_gameplay_dispatch_monsters::gameplay_transport::monster_ai_cycle::PlayerBite;
#[cfg(test)]
use oteryn_gameplay_dispatch_monsters::gameplay_transport::monster_ai_cycle::spite_step_allows_cycle;
use oteryn_gameplay_dispatch_monsters::gameplay_transport::source_death::source_death_silent;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn monster_ai_room(&self) -> Option<&QualifiedNativeEntryRoom> {
        self.rooms().gate_monster_ai()
    }

    pub(in crate::gameplay_transport) async fn drain_monster_melee(&self) {
        self.monsters().drain_monster_melee().await;
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn drain_monster_melee_at(
        &self,
        now: oteryn_simulation_determinism::SemanticTimeMicros,
    ) {
        self.monsters().drain_monster_melee_at(now).await;
    }

    /// Crystal runs a creature's onDeath and its rewards on the death itself.
    /// Drive the ordered source owner turns until the queued head death task
    /// completes; its retained predecessors run first, fresh thinks never run.
    /// Returns whether that head death left the queue.
    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn drive_head_source_death(&self) -> bool {
        matches!(
            self.drive_head_source_death_durable().await,
            Ok(KillOutcome::Worked)
        )
    }

    pub(in crate::gameplay_transport) async fn drive_head_source_death_durable(
        &self,
    ) -> Result<KillOutcome, KillDrainError> {
        const TURNS: usize = 8;
        let Some(head) = self
            .runtime
            .lock()
            .await
            .next_source_creature_death()
            .map_err(|_| ())?
        else {
            return Ok(KillOutcome::Idle);
        };
        self.states.spell_states.lock().await.source_death_stop = None;
        for _ in 0..TURNS {
            let permit = self.spell_lane_permit().await?;
            Box::pin(self.drain_monster_melee_with_permit(permit, self.owner_now())).await?;
            match self.runtime.lock().await.next_source_creature_death() {
                Ok(Some(current)) if current == head => {}
                Ok(_) => return Ok(KillOutcome::Worked),
                Err(_) => return Err(KillDrainError::local(())),
            }
        }
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        let native = self
            .active_generation
            .and_then(|active| active.native_gameplay());
        source_death_silent(&runtime, &mut states, native, &head);
        Ok(KillOutcome::Idle)
    }

    /// Whether the oldest corpse of an uncredited source death took this owner turn.
    pub(super) async fn uncredited_source_corpse_worked(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    ) -> Result<bool, KillDrainError> {
        Ok(self.drain_uncredited_source_corpse(permit).await? == KillOutcome::Worked)
    }

    /// Whether the selected creature source step took this owner turn.
    pub(super) async fn selected_creature_source_step_worked(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        now: u64,
    ) -> Result<bool, KillDrainError> {
        Ok(self
            .drain_selected_creature_source_step(permit, now)
            .await?
            == KillOutcome::Worked)
    }

    /// Drop the shared Rotten area caches of this World that nothing uses any more.
    pub(super) fn gc_shared_rotten_areas(&self, now: u64) {
        self.activity_runtimes
            .gc_rotten_area_caches(*self.world_id.as_bytes(), now);
    }

    /// The shared Rotten area cache of one World, artifact and activation.
    pub(super) fn shared_rotten_area(
        &self,
        key: oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::rotten_area::CacheKey,
    ) -> Option<
        std::sync::Arc<
            std::sync::Mutex<
                oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::rotten_area::SharedCache,
            >,
        >,
    >{
        self.activity_runtimes.rotten_area_cache(key)
    }

    /// The deadline of the oldest source work, whichever family owns it.
    pub(super) fn next_source_work_due(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
        native: &crate::content::native_gameplay::NativeGameplayState,
    ) -> Result<Option<u64>, ()> {
        Ok(super::source_death::next_source_work(runtime, states, native)?.map(|(_, due)| due))
    }

    /// The vitals that a monster bite reaches, with the player's defence and charms.
    pub(super) fn player_bite_vitals<'v>(
        &'v self,
        bite: PlayerBite<'v>,
    ) -> impl crate::ability::creature_bite::CreatureBiteVitals + 'v {
        super::attack::player_block::PlayerBiteVitals {
            quest_sessions: Some(&self.states.quest_sessions),
            conditions: bite.conditions.map(|conditions| {
                super::attack::player_block::IncomingMeleeConditions {
                    source: bite.source,
                    definitions: conditions.definitions,
                    root: bite.root.clone(),
                    occurrence: bite.occurrence,
                    occurrence_text: conditions.occurrence_text,
                    stamp: conditions.stamp,
                }
            }),
            charm: Some(super::attack::player_block::IncomingCharm {
                source: bite.source,
                catalogue: self.imported_charms,
                root: bite.root,
                occurrence: bite.occurrence,
                sequence: bite.sequence,
                race: bite.race,
                base_damage: 0,
            }),
            states: bite.states,
            attack: bite.attack,
            formula: bite.formula,
            trained: bite.trained,
        }
    }

    pub(super) async fn drain_monster_melee_with_permit(
        &self,
        permit: crate::durability::spell_owner_commit::SpellLanePermit,
        now: oteryn_simulation_determinism::SemanticTimeMicros,
    ) -> Result<(), KillDrainError> {
        self.monsters()
            .drain_monster_melee_with_permit(permit, now)
            .await
    }
}

#[cfg(test)]
mod tests {
    mod creature_step_tests;
    use super::*;
    #[test]
    fn spite_step_failure_allows_the_rest_of_the_monster_cycle() {
        for error in [
            crate::durability::DurabilityError::CommitRejected,
            crate::durability::DurabilityError::CommitOutcomeUnknown,
        ] {
            assert!(spite_step_allows_cycle(Err(error.into())));
        }
        assert!(spite_step_allows_cycle(Ok(true)));
        assert!(!spite_step_allows_cycle(Ok(false)));
    }

    fn position(x: i32, floor: i16) -> MovementLocalPosition {
        MovementLocalPosition { x, y: 0, floor }
    }
    /// SPAWN-1a (Codex 4239269255): with no native gameplay manifest the fixture rats still
    /// respawn on the owner turn; the drive reads no melee content.
    #[test]
    #[allow(clippy::expect_used)]
    fn a_fixture_rat_respawns_without_native_gameplay_content() {
        use {
            crate::foundation::{ChannelId, NodeId, WorldId},
            oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin,
        };
        let world = WorldId::decode(&[1, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1])
            .expect("world");
        let channel = ChannelId::decode(&[1, 0, 0, 0, 0, 2, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2])
            .expect("channel");
        let node =
            NodeId::decode(&[1, 0, 0, 0, 0, 3, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 3]).expect("node");
        let room = crate::content::qualify_native_entry_room(world).expect("entry room");
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            channel,
            node,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            8,
            ChannelContentPin::test(world),
        )
        .expect("runtime");
        let source = room.spawn_source().expect("D116 spawn source");
        assert_eq!(
            runtime.realize_activation_spawns(vec![source.activation_facts()]),
            Ok(2)
        );
        let (point, _, live) = runtime.spawn_point_creatures()[0];
        assert!(runtime.kill_creature_for_test(live.expect("live rat")));
        drive_owner_spawns(&mut runtime, 0);
        let due = runtime.pending_respawn(point).expect("pending").due_micros;
        drive_owner_spawns(&mut runtime, due);
        assert!(runtime.spawn_point_creatures()[0].2.is_none());
        // Admission runs 4,200 ms after the warning (CREATURE-AI-0 §6.3).
        drive_owner_spawns(&mut runtime, due + 4_200_000);
        assert!(runtime.spawn_point_creatures()[0].2.is_some());
    }

    /// SPAWN-CEILINGS-1 (Codex 4243189401): thinks left due by `CREATUREAI0-RL-05` resume in the
    /// next owner window, not one think interval later, and only one pass per interval swings.
    #[test]
    fn a_think_backlog_resumes_in_the_next_owner_window_and_swings_keep_their_interval() {
        use crate::ai_think::{
            CREATURE_THINK_INTERVAL_MILLIS, CREATUREAI0_THINK_WINDOW_MICROS,
            CREATUREAI0_THINKS_PER_WINDOW,
        };
        let interval = CREATURE_THINK_INTERVAL_MILLIS * 1_000;
        // No think pending sooner: the next swing pass.
        assert_eq!(
            next_monster_ai_pass_us(1_234_567, 2_234_567, None),
            2_234_567
        );
        assert_eq!(
            next_monster_ai_pass_us(1_234_567, 2_234_567, Some(2_234_567)),
            2_234_567
        );
        // A think still due now: the start of the next owner window.
        assert_eq!(
            next_monster_ai_pass_us(1_234_567, 2_234_567, Some(1_000_000)),
            1_250_000
        );
        assert_eq!(
            next_monster_ai_pass_us(1_250_000, 2_234_567, Some(1_250_000)),
            1_300_000
        );
        // A bounded pass that left thinks due goes on in the same window while it has room.
        assert!(backlog_runs_on(1_234_567, Some(1_234_567), true));
        assert!(!backlog_runs_on(1_234_567, Some(1_234_567), false));
        assert!(!backlog_runs_on(1_234_567, Some(1_234_568), true));
        assert!(!backlog_runs_on(1_234_567, None, true));
        // A think due before the next swing pass: its own time.
        assert_eq!(
            next_monster_ai_pass_us(1_234_567, 2_234_567, Some(1_600_000)),
            1_600_000
        );
        assert_eq!(
            next_monster_ai_pass_us(1_234_567, 2_234_567, Some(1_234_568)),
            1_234_568,
            "a future think keeps its own deadline even within this owner window"
        );
        // N thinks due at once run 1,024 per owner window, oldest due first; each think is due
        // again one interval later. Returns the passes until every first think ran, the last
        // pass's time, the swing passes and the next pass after it.
        let simulate = |total: usize| {
            let mut due = std::collections::BTreeMap::from([(0_u64, total)]);
            let (mut first, mut now, mut swing_due) = (total, 0_u64, 0_u64);
            let (mut passes, mut swings) = (0_usize, 0_usize);
            loop {
                passes += 1;
                if now >= swing_due {
                    swing_due = now + interval;
                    swings += 1;
                }
                let mut budget = CREATUREAI0_THINKS_PER_WINDOW;
                while budget > 0 {
                    let Some(mut entry) = due.first_entry() else {
                        break;
                    };
                    if *entry.key() > now {
                        break;
                    }
                    let (key, taken) = (*entry.key(), (*entry.get()).min(budget));
                    *entry.get_mut() -= taken;
                    if *entry.get() == 0 {
                        entry.remove();
                    }
                    budget -= taken;
                    if key == 0 {
                        first -= taken;
                    }
                    *due.entry(now + interval).or_default() += taken;
                }
                let next = next_monster_ai_pass_us(now, swing_due, due.keys().next().copied());
                if first == 0 {
                    return (passes, now, swings, next);
                }
                assert_eq!(next, now + CREATUREAI0_THINK_WINDOW_MICROS);
                now = next;
            }
        };
        // 83,000 (an activation's worth): ceil(83,000 / 1,024) = 82 windows, about 4 s, not
        // 82 s; swings stay one pass per interval (0, 1, 2, 3 and 4 s) and, with more due than
        // RL-05 serves in an interval, the backlog keeps the next pass in the next window.
        let (passes, now, swings, next) = simulate(83_000);
        assert_eq!(passes, 83_000_usize.div_ceil(CREATUREAI0_THINKS_PER_WINDOW));
        assert_eq!(now, 81 * CREATUREAI0_THINK_WINDOW_MICROS);
        assert_eq!(swings, 5);
        assert_eq!(next, now + CREATUREAI0_THINK_WINDOW_MICROS);
        // 15,000: 15 windows, one swing, then the next pass is the first cohort's next think.
        let (passes, now, swings, next) = simulate(15_000);
        assert_eq!(passes, 15);
        assert_eq!(now, 14 * CREATUREAI0_THINK_WINDOW_MICROS);
        assert_eq!(swings, 1);
        assert_eq!(next, interval);
    }

    /// SPAWN-CEILINGS-1 (Codex 4242381774): a pass swings every targeting monster up to
    /// `CREATUREAI0-RL-05`, not the old 8, and above it the cursor serves the rest next.
    #[test]
    fn a_pass_swings_every_targeting_monster_up_to_the_think_budget() {
        use crate::ai_think::CREATUREAI0_THINKS_PER_WINDOW;
        assert_eq!(swing_window(0, 5), (0, 0));
        for len in [65, 256, 257, 300] {
            assert_eq!(swing_window(len, 0), (0, len));
            assert_eq!(swing_window(len, len + 3), (3, len));
        }
        assert_eq!(
            swing_window(CREATUREAI0_THINKS_PER_WINDOW, 0),
            (0, CREATUREAI0_THINKS_PER_WINDOW)
        );
        let len = CREATUREAI0_THINKS_PER_WINDOW + 1;
        let (cursor, count) = swing_window(len, 0);
        assert_eq!((cursor, count), (0, CREATUREAI0_THINKS_PER_WINDOW));
        // The monster left over swings first in the next pass.
        assert_eq!(
            swing_window(len, cursor + count),
            (CREATUREAI0_THINKS_PER_WINDOW, CREATUREAI0_THINKS_PER_WINDOW)
        );
    }

    /// CREATURE-MOVE-1: a creature steps only onto an open walkable ordinary cell.
    #[test]
    fn creature_steps_are_admitted_only_onto_open_walkable_cells() {
        assert!(cell_open(true, false, false, Some((false, false))));
        assert!(
            !cell_open(false, false, false, Some((false, false))),
            "blocked"
        );
        assert!(
            !cell_open(true, true, false, Some((false, false))),
            "closed door"
        );
        // `doors` holds every door cell, open or closed, so an open doorway is refused too: a
        // creature standing there would not count in the door-close occupancy.
        assert!(
            !cell_open(true, true, false, Some((false, false))),
            "open door cell (CREATURE-DOOR-1)"
        );
        assert!(
            !cell_open(true, false, false, Some((true, false))),
            "protection zone"
        );
        assert!(
            !cell_open(true, false, false, Some((false, true))),
            "floor change"
        );
        // WORLD-INTERACTION-0 §6.5: monsters never enter a teleport tile.
        assert!(
            !cell_open(true, false, true, Some((false, false))),
            "teleport"
        );
        assert!(!cell_open(true, false, false, None), "unknown tile facts");
    }

    /// NEWHAVEN-TELEPORT-1 (WORLD-INTERACTION-0 §6.5): on a bundle World a creature never steps
    /// onto a teleport tile, while an ordinary grass tile of the same bundle admits it.
    #[test]
    #[allow(clippy::expect_used)]
    fn a_creature_never_steps_onto_a_bundle_teleport() {
        use crate::foundation::{ChannelId, WorldId};
        use crate::map::boot::tests::{floor_items, floor_pins, teleport_bundle};
        let world = WorldId::decode(&[1, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1])
            .expect("world");
        let channel = ChannelId::decode(&[1, 0, 0, 0, 0, 2, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2])
            .expect("channel");
        let room = crate::content::qualify_native_entry_room(world).expect("entry room");
        let (bytes, load) = teleport_bundle();
        let booted = crate::map::boot::boot(&bytes, &floor_pins(load), world, channel, floor_items)
            .expect("boot");
        let cells = booted
            .movement_cells(room.movement_cells())
            .expect("bundle cells");
        let none = std::collections::BTreeSet::new();
        let at = |x, y| MovementLocalPosition { x, y, floor: 8 };
        assert!(creature_cell_admissible(&cells, &none, at(2, 0)));
        assert!(!creature_cell_admissible(&cells, &none, at(0, 1)));
        assert!(crate::map::floor::is_teleport(
            &cells,
            LogicalCell { x: 0, y: 1, z: 8 }
        ));
        assert!(!crate::map::floor::is_teleport(
            &cells,
            LogicalCell { x: 2, y: 0, z: 8 }
        ));
    }

    /// CREATURE-MOVE-1: a cell outside the qualified room is refused whatever the doors say.
    #[test]
    #[allow(clippy::expect_used)]
    fn a_cell_outside_the_room_is_refused() {
        use crate::foundation::WorldId;
        let world = WorldId::decode(&[1, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1])
            .expect("world");
        let room = crate::content::qualify_native_entry_room(world).expect("entry room");
        let outside = MovementLocalPosition {
            x: 100_000,
            y: 0,
            floor: 0,
        };
        assert!(!creature_cell_admissible(
            room.movement_cells(),
            &std::collections::BTreeSet::new(),
            outside
        ));
    }

    /// The accepted entry room's real cells and its real door runtime, bound as `node/serve.rs`
    /// binds it at activation.
    #[allow(clippy::expect_used)]
    fn entry_room_and_door(
        world: crate::foundation::WorldId,
        channel: crate::foundation::ChannelId,
    ) -> (
        QualifiedNativeEntryRoom,
        crate::world_runtime::LocalObjectRuntime,
    ) {
        let room = crate::content::qualify_native_entry_room(world).expect("entry room");
        let door_content = room.door().clone();
        let scope = crate::foundation::RuntimeScopeRefV1::channel(world, channel);
        let generation = crate::foundation::ScopeOwnershipGeneration::new(1).expect("generation");
        let fence = crate::world_runtime::ScopeContentGenerationFence::for_activation(
            scope,
            generation,
            crate::world_runtime::ReferenceContentGeneration::from_content(&door_content)
                .expect("door content generation"),
        );
        let door =
            crate::world_runtime::bind_native_entry_door(&door_content, &fence, scope, generation)
                .expect("door runtime");
        (room, door)
    }

    fn cell(x: i32, y: i32) -> MovementLocalPosition {
        MovementLocalPosition { x, y, floor: 0 }
    }

    /// CREATURE-MOVE-1 (Codex 4242014304), ENTRY-SPELL-TILES-1: the accepted entry room qualifies
    /// a tile for every placed cell, none a protection-zone or floor-change tile; its ordinary
    /// Walkable cells admit a creature step, while its Blocked cell, its door cell (closed or
    /// open) and cells outside it refuse.
    #[test]
    #[allow(clippy::expect_used)]
    fn the_accepted_entry_room_admits_creature_steps_onto_its_ordinary_cells() {
        use crate::foundation::{ChannelId, WorldId};
        let world = WorldId::decode(&[1, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1])
            .expect("world");
        let channel = ChannelId::decode(&[1, 0, 0, 0, 0, 2, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2])
            .expect("channel");
        let (room, mut door) = entry_room_and_door(world, channel);
        let cells = room.movement_cells();
        assert!(accepted_entry_movement(cells));
        let east = LogicalCell { x: 1, y: 0, z: 0 };
        let flags = cells
            .spell_tiles()
            .lookup(cells.scope(), east)
            .expect("the accepted entry room qualifies its tiles")
            .flags();
        assert!(!flags.protection_zone && !flags.floor_change);
        assert_eq!(
            cells
                .spell_tiles()
                .lookup(cells.scope(), LogicalCell { x: 3, y: 0, z: 0 })
                .err(),
            Some(crate::content::SpellTileLookupError::Absent),
            "a cell outside the room has no tile"
        );
        let closed = door.collision_cells().clone();
        assert_eq!(
            closed.iter().copied().collect::<Vec<_>>(),
            vec![LogicalCell { x: 1, y: -1, z: 0 }],
            "the entry door cell"
        );
        for (x, y) in [(0, 0), (1, 0), (2, 0), (2, -1)] {
            assert!(
                creature_cell_admissible(cells, &closed, cell(x, y)),
                "ordinary cell ({x}, {y})"
            );
        }
        assert!(
            !creature_cell_admissible(cells, &closed, cell(0, -1)),
            "Blocked"
        );
        assert!(
            !creature_cell_admissible(cells, &closed, cell(1, -1)),
            "closed door"
        );
        assert!(
            !creature_cell_admissible(cells, &closed, cell(3, 0)),
            "outside"
        );
        // Opening the door leaves its collision footprint, the set the AI pass reads, unchanged.
        assert!(matches!(
            door.attempt_use(0, &std::collections::BTreeSet::new()),
            Ok(crate::world_runtime::LocalObjectUseOutcome::Committed { .. })
        ));
        let open = door.collision_cells().clone();
        assert_eq!(open, closed);
        assert!(
            !creature_cell_admissible(cells, &open, cell(1, -1)),
            "open door cell (CREATURE-DOOR-1)"
        );
        // Without the door set the doorway is ordinary Walkable terrain: the door set alone
        // refuses it.
        assert!(creature_cell_admissible(
            cells,
            &std::collections::BTreeSet::new(),
            cell(1, -1)
        ));
    }

    /// BUNDLE-MONSTER-AI-1: on a bundle World the step rule reads the bundle's tile facts and its
    /// own collision index: an ordinary walkable cell admits a creature step, while a protection
    /// zone, water, a wall, a floor-change stair and cells outside the bundle refuse. The
    /// bundle cells are recognised, the entry room's are not.
    #[test]
    #[allow(clippy::expect_used)]
    fn a_bundle_admits_creature_steps_only_onto_ordinary_walkable_cells() {
        use crate::map::spell_tiles::tests::{id, world};
        let world_id = crate::foundation::WorldId::decode(&id(1)).expect("world");
        let entry = crate::content::qualify_native_entry_room(world_id).expect("entry room");
        let cells = world()
            .movement_cells(entry.movement_cells())
            .expect("bundle cells");
        assert!(bundle_cells(&cells) && !bundle_cells(entry.movement_cells()));
        let none = std::collections::BTreeSet::new();
        let at = |x| MovementLocalPosition { x, y: 0, floor: 7 };
        for x in [1, 13] {
            assert!(creature_cell_admissible(&cells, &none, at(x)), "grass {x}");
        }
        for (x, why) in [
            (2, "protection zone"),
            (3, "water"),
            (4, "wall"),
            (5, "floor-change stair"),
            (0, "outside"),
            (14, "outside"),
        ] {
            assert!(!creature_cell_admissible(&cells, &none, at(x)), "{why}");
        }
    }

    #[test]
    fn remote_players_do_not_consume_local_perception_budget() {
        let mut targets = vec![(position(100, 7), false, false); 65];
        targets.push((position(1, 7), false, false));
        assert_eq!(
            local_target_indices(position(0, 7), false, targets.into_iter().enumerate()),
            vec![65]
        );
        let mut crowded = vec![(position(2, 7), false, false); 64];
        crowded.push((position(1, 7), false, false));
        assert_eq!(
            local_target_indices(position(0, 7), false, crowded.into_iter().enumerate()),
            std::iter::once(64).chain(0..63).collect::<Vec<_>>()
        );
    }
    #[test]
    fn protected_nearest_and_unseen_players_do_not_block_legal_target() {
        let targets = vec![
            (position(1, 7), false, true),
            (position(1, 7), true, false),
            (position(1, 8), false, false),
            (position(2, 7), false, false),
        ];
        assert_eq!(
            local_target_indices(position(0, 7), false, targets.iter().copied().enumerate()),
            vec![3]
        );
        assert_eq!(
            local_target_indices(position(0, 7), true, targets.into_iter().enumerate()),
            vec![1, 3]
        );
    }

    /// W01a: production selection observes the current player owner, including a hit between
    /// censuses; dead or stale sessions never become zero-health winning candidates.
    #[test]
    #[allow(clippy::expect_used)]
    fn monster_candidates_read_live_health_and_refuse_dead_or_stale_players() {
        use crate::ability::creature_bite::CreatureBiteVitals;
        use crate::gameplay_transport::actor_spell::{ChannelSpellStates, tests as player};
        let (mut runtime, actor, session) = player::runtime_with_player(85);
        runtime
            .initialize_movement_test_position(actor, position(1, 7))
            .expect("position");
        let mut states = ChannelSpellStates::default();
        states
            .initialize(
                &runtime,
                actor,
                session,
                player::FACTS,
                (0, 0),
                oteryn_simulation_determinism::SemanticTimeMicros::from_micros(0),
            )
            .expect("current player state");
        let targets = [(actor, position(1, 7), session, false, false)];
        assert_eq!(
            think_candidates(&runtime, &states, 0, &targets)[0].health,
            u64::from(player::FACTS.max_health)
        );
        states
            .apply_creature_damage(
                &mut runtime,
                actor,
                session,
                1,
                SemanticTimeMicros::from_micros(0),
            )
            .expect("current damage owner");
        assert_eq!(
            think_candidates(&runtime, &states, 0, &targets)[0].health,
            u64::from(player::FACTS.max_health - 1)
        );
        let stale_session = player::runtime_with_player(84).2;
        assert!(
            think_candidates(
                &runtime,
                &states,
                0,
                &[(actor, position(1, 7), stale_session, false, false)],
            )
            .is_empty()
        );
        states
            .apply_creature_damage(
                &mut runtime,
                actor,
                session,
                player::FACTS.max_health,
                SemanticTimeMicros::from_micros(0),
            )
            .expect("lethal damage owner");
        assert!(think_candidates(&runtime, &states, 0, &targets).is_empty());
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn lethal_player_remains_observable_but_cannot_hide_the_next_living_target() {
        use crate::ability::creature_bite::CreatureBiteVitals;
        use crate::gameplay_transport::actor_spell::{ChannelSpellStates, tests as player};
        let (mut runtime, dead, dead_session) = player::runtime_with_player(86);
        let living_session = player::runtime_with_player(87).2;
        let reservation = runtime
            .reserve_fresh_session(living_session)
            .expect("second player");
        let living = runtime
            .commit_fresh_session(reservation)
            .expect("live actor");
        runtime
            .initialize_movement_test_position(dead, position(1, 7))
            .expect("first position");
        runtime
            .initialize_movement_test_position(living, position(2, 7))
            .expect("second position");
        let mut states = ChannelSpellStates::default();
        let now = SemanticTimeMicros::from_micros(0);
        let initialized_at = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(0);
        for (actor, session) in [(dead, dead_session), (living, living_session)] {
            states
                .initialize(
                    &runtime,
                    actor,
                    session,
                    player::FACTS,
                    (0, 0),
                    initialized_at,
                )
                .expect("actual current vitals owner");
        }
        let hit = states
            .apply_creature_damage(
                &mut runtime,
                dead,
                dead_session,
                player::FACTS.max_health,
                now,
            )
            .expect("actual lethal vitals write");
        assert_eq!(hit.damage.health_after, 0);
        assert!(hit.death.is_some());
        assert!(
            states.get(&runtime, dead, dead_session).is_some(),
            "death remains observable"
        );
        assert!(current_player_target(&runtime, &states, dead, dead_session).is_none());
        assert!(current_player_target(&runtime, &states, living, living_session).is_some());
        let eligible = [(dead, dead_session), (living, living_session)]
            .into_iter()
            .filter(|(actor, session)| {
                current_player_target(&runtime, &states, *actor, *session).is_some()
            })
            .map(|(actor, _)| {
                (
                    runtime
                        .read_actor_position(actor)
                        .expect("current position")
                        .position(),
                    false,
                    false,
                )
            });
        assert_eq!(
            local_target_indices(position(0, 7), false, eligible.enumerate()),
            vec![0]
        );
    }
    #[test]
    fn nx1_staff_ghost_is_excluded_even_from_stale_sense_invisible_candidates()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::gameplay_transport::actor_spell::{ChannelSpellStates, tests as player};
        let (mut runtime, actor, session) = player::runtime_with_player(86);
        runtime
            .initialize_movement_test_position(actor, position(1, 7))
            .map_err(|e| format!("{e:?}"))?;
        let mut states = ChannelSpellStates::default();
        states
            .initialize(
                &runtime,
                actor,
                session,
                player::FACTS,
                (0, 0),
                oteryn_simulation_determinism::SemanticTimeMicros::from_micros(0),
            )
            .ok_or("vitals")?;
        let targets = [(actor, position(1, 7), session, false, false)];
        assert_eq!(think_candidates(&runtime, &states, 0, &targets).len(), 1);
        runtime
            .set_staff_visibility(actor, session, true, false)
            .map_err(|e| format!("{e:?}"))?;
        assert!(think_candidates(&runtime, &states, 0, &targets).is_empty());
        runtime
            .set_staff_visibility(actor, session, false, true)
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(think_candidates(&runtime, &states, 0, &targets).len(), 1);
        Ok(())
    }
}
