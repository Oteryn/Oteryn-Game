use super::*;
use crate::content::NativeEntryMovementCells;
use crate::foundation::{ChannelId, CharacterId, CharacterLease, NodeId, WorldId};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use std::collections::BTreeSet;

type TestResult<T> = Result<T, Box<dyn std::error::Error>>;

struct RoomFixture {
    runtime: ChannelRuntimeV1,
    cells: NativeEntryMovementCells,
    actor: ExactActorRef,
    session: GameSessionId,
    room: world_callbacks::Encounter,
    boss_health: i64,
}

fn id(tag: u8) -> [u8; 16] {
    [1, 0, 0, 0, 0, tag, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, tag]
}

impl RoomFixture {
    fn new() -> TestResult<Self> {
        let world = WorldId::decode(&id(1))?;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_reward_boss_fixture(
                world, None,
            );
        let native = controller
            .active()
            .and_then(|generation| generation.native_gameplay())
            .ok_or("fixture creature policies")?;
        let (pin, cells, _, spawn) = pin.into_channel_parts();
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            ChannelId::decode(&id(2))?,
            NodeId::decode(&id(3))?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            4,
            pin,
        )?;
        native.install_companion_policies(&mut runtime)?;
        let (actor, session) = admit_player(&mut runtime, 4)?;
        runtime.initialize_first_entry_position(actor)?;
        let start = runtime.read_actor_position(actor)?.position();
        let spawn = spawn.ok_or("fixture spawn")?;
        let (_, x, y, floor) = spawn.cells().first().ok_or("fixture creature cell")?;
        let boss = MovementLocalPosition {
            x: *x,
            y: *y,
            floor: *floor,
        };
        let landing = [
            (boss.x + 1, boss.y),
            (boss.x - 1, boss.y),
            (boss.x, boss.y + 1),
            (boss.x, boss.y - 1),
        ]
        .into_iter()
        .map(|(x, y)| MovementLocalPosition {
            x,
            y,
            floor: boss.floor,
        })
        .find(|at| {
            *at != start
                && cells.index().lookup(
                    cells.scope(),
                    LogicalCell {
                        x: at.x,
                        y: at.y,
                        z: i32::from(at.floor),
                    },
                ) == Ok(CollisionClass::Walkable)
        })
        .ok_or("fixture arena landing")?;
        let pos = |at| native_position(at).ok_or("fixture source coordinate");
        let from = pos(start)?;
        let to = pos(landing)?;
        let boss_position = pos(boss)?;
        let creature = "oteryn:creature.rat";
        let boss_health = runtime.companion_policy(creature)?.maximum_health;
        let room = world_callbacks::Encounter {
            minimum_level: 8,
            players: vec![world_callbacks::EncounterPlayer { from, to }],
            monsters: vec![world_callbacks::EncounterMonster {
                alternatives: vec![],
                position: boss_position,
                creature: creature.into(),
            }],
            room_min: Position {
                x: to.x.min(boss_position.x),
                y: to.y.min(boss_position.y),
                floor: to.floor,
            },
            room_max: Position {
                x: to.x.max(boss_position.x),
                y: to.y.max(boss_position.y),
                floor: to.floor,
            },
            spectator_bounds: None,
            return_after_ms: None,
            group_lease: None,
            return_position: None,
            visit_timeout: None,
            timing: None,
            phase: None,
            skirmish: None,
            sequence: None,
            busy: None,
        };
        Ok(Self {
            runtime,
            cells,
            actor,
            session,
            room,
            boss_health,
        })
    }

    fn enter(&mut self, project: impl FnOnce() -> bool) -> TestResult<Vec<ExactActorRef>> {
        let [member] = self.room.players.as_slice() else {
            return Err("fixture member".into());
        };
        let [monster] = self.room.monsters.as_slice() else {
            return Err("fixture monster".into());
        };
        let doors = BTreeSet::new();
        let proof = crate::map::floor::prepare_quest_encounter_member(
            &self.runtime,
            &self.cells,
            self.actor,
            self.session,
            self.runtime.read_actor_position(self.actor)?,
            local(member.to),
            false,
            &doors,
            false,
        )
        .map_err(|error| format!("{error:?}"))?;
        let (_, creatures) = self.runtime.commit_quest_encounter_entry_with_roster(
            vec![proof],
            &[(&monster.creature, self.boss_health, local(monster.position))],
            project,
        )?;
        Ok(creatures)
    }

    fn visit(&self, creatures: Vec<ExactActorRef>) -> ReturningVisit {
        ReturningVisit {
            timer: RoomReturn {
                exit: local(self.room.players[0].from),
                entrant: (self.actor, self.session),
                party: Vec::new(),
                lease_generation: 1,
                scope: self.runtime.encounter_owner_scope(),
            },
            visit: EncounterVisit {
                abandonment_scope: None,
                room: self.room.clone(),
                participants: vec![(self.actor, self.session)],
                creatures,
                native_claim: None,
                lease: None,
                recovery: None,
                follow_up: None,
                defeated: Vec::new(),
                moonsnow: None,
                mimar: None,
                timira_wave: None,
                access: None,
                phosphorus: false,
            },
        }
    }
}

fn native_position(at: MovementLocalPosition) -> Option<Position> {
    let tile = native(at)?;
    Some(Position {
        x: tile.x,
        y: tile.y,
        floor: tile.floor,
    })
}

fn admit_player(
    runtime: &mut ChannelRuntimeV1,
    tag: u8,
) -> TestResult<(ExactActorRef, GameSessionId)> {
    let session = GameSessionId::decode(&id(tag))?;
    let reservation = runtime.reserve_fresh_session(session)?;
    let actor = runtime.commit_fresh_session(reservation)?;
    runtime.bind_attacker_lease(
        actor,
        session,
        CharacterLease::new(CharacterId::decode(&id(tag))?, 1)?,
    )?;
    Ok((actor, session))
}

fn run_room_test(test: impl FnOnce() -> TestResult<()> + Send + 'static) -> TestResult<()> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || test().map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "boss room test thread failed")?
        .map_err(Into::into)
}

#[test]
fn boss_room_entry_refused_when_occupied() -> TestResult<()> {
    run_room_test(|| {
        let mut f = RoomFixture::new()?;
        let callbacks = PendingCallbacks::default();
        let entrant = (f.actor, f.session, None);
        let away_from_spawn = local(f.room.players[0].to);
        let boss = f.runtime.admit_pinned_test_creature(away_from_spawn)?;
        let mut visits = callbacks.encounters.lock().map_err(|_| "visits")?;
        visits.returns.enqueue(100, f.visit(vec![boss]));
        drop(visits);
        assert!(callbacks.boss_room_occupied(
            &f.runtime,
            &f.room,
            &f.runtime.positioned_melee_census()?,
            entrant
        ));
        f.runtime.remove_encounter_actor(boss)?;
        assert!(!callbacks.boss_room_occupied(
            &f.runtime,
            &f.room,
            &f.runtime.positioned_melee_census()?,
            entrant
        ));
        let (occupant, session) = admit_player(&mut f.runtime, 5)?;
        f.runtime.initialize_source_pinned_lab_player_position(
            occupant,
            session,
            away_from_spawn,
        )?;
        assert!(callbacks.boss_room_occupied(
            &f.runtime,
            &f.room,
            &f.runtime.positioned_melee_census()?,
            entrant
        ));
        Ok(())
    })
}

#[test]
fn boss_room_entry_teleports_and_spawns() -> TestResult<()> {
    run_room_test(|| {
        let mut f = RoomFixture::new()?;
        let before = f.runtime.read_actor_position(f.actor)?;
        assert!(f.enter(|| false).is_err());
        assert_eq!(f.runtime.read_actor_position(f.actor)?, before);
        assert_eq!(f.runtime.positioned_melee_census()?.len(), 1);
        let creatures = f.enter(|| true)?;
        assert_eq!(
            f.runtime.read_actor_position(f.actor)?.position(),
            local(f.room.players[0].to)
        );
        assert!(matches!(creatures.as_slice(), [boss] if f.runtime.contains_live_creature(*boss)));
        let callbacks = PendingCallbacks::default();
        callbacks
            .encounters
            .lock()
            .map_err(|_| "visits")?
            .returns
            .enqueue(100, f.visit(creatures));
        assert_eq!(callbacks.next_encounter_due_us(), Some(100));
        Ok(())
    })
}

#[test]
fn boss_room_cleared_after_window() -> TestResult<()> {
    run_room_test(|| {
        let mut f = RoomFixture::new()?;
        let creatures = f.enter(|| true)?;
        let mut visits = EncounterVisits::default();
        visits.returns.enqueue(100, f.visit(creatures.clone()));
        let (spectator, spectator_session) = admit_player(&mut f.runtime, 5)?;
        let landing = local(f.room.players[0].to);
        f.runtime.initialize_source_pinned_lab_player_position(
            spectator,
            spectator_session,
            landing,
        )?;
        visits.expire_returns(&mut f.runtime, 99, |_| false, |_, _, _| false);
        assert_eq!(visits.next_due_us(), Some(100));
        assert!(f.runtime.contains_live_creature(creatures[0]));
        visits.expire_returns(&mut f.runtime, 100, |_| false, |_, _, _| false);
        assert_eq!(visits.next_due_us(), Some(100));
        assert!(!f.runtime.contains_live_creature(creatures[0]));
        assert_eq!(
            f.runtime.read_actor_position(spectator)?.position(),
            landing
        );

        let doors = BTreeSet::new();
        let eject = |runtime: &mut ChannelRuntimeV1, (actor, session, before), exit| {
            crate::map::floor::prepare_quest_encounter_ejection(
                runtime, &f.cells, actor, session, before, exit, &doors,
            )
            .is_ok_and(|proof| runtime.commit_source_step(proof).is_ok())
        };
        visits.expire_returns(&mut f.runtime, 101, |_| false, eject);
        assert_eq!(visits.next_due_us(), None);
        assert!(!f.runtime.contains_live_creature(creatures[0]));
        assert_eq!(
            f.runtime.read_actor_position(f.actor)?.position(),
            local(f.room.players[0].from)
        );
        assert_eq!(
            f.runtime.read_actor_position(spectator)?.position(),
            landing
        );
        Ok(())
    })
}

#[test]
fn a_visit_waits_for_a_cannon_load_without_an_answer() -> TestResult<()> {
    run_room_test(|| {
        let mut f = RoomFixture::new()?;
        let creatures = f.enter(|| true)?;
        let cannon = creatures[0];
        let mut visit = f.visit(creatures);
        visit.visit.mimar = Some(mimar::Attempt::unarmed([cannon; 5]));
        let mut visits = EncounterVisits::default();
        visits.returns.enqueue(100, visit);
        let owed = |open| open == cannon;
        visits.expire_returns(&mut f.runtime, 100, owed, |_, _, _| true);
        assert!(
            f.runtime.contains_live_creature(cannon),
            "the taken Crystal still loads its cannon"
        );
        let again = 100 + OPEN_LOAD_US;
        assert_eq!(visits.returns.next_due_us(), Some(again));
        visits.expire_returns(&mut f.runtime, again, |_| false, |_, _, _| true);
        assert!(!f.runtime.contains_live_creature(cannon));
        assert_eq!(visits.returns.next_due_us(), None);
        Ok(())
    })
}

#[test]
fn regional_return_only_ejects_the_entering_session() -> TestResult<()> {
    run_room_test(|| {
        let mut f = RoomFixture::new()?;
        let creatures = f.enter(|| true)?;
        let mut visits = EncounterVisits::default();
        visits.returns.enqueue(100, f.visit(creatures.clone()));
        let saved = f.runtime.read_actor_position(f.actor)?.position();
        let character = f.runtime.present_player_lease(f.actor)?.1.character_id();
        f.runtime.remove_terminal_session(f.session, f.actor)?;
        let replacement = GameSessionId::decode(&id(5))?;
        let reservation = f.runtime.reserve_fresh_session(replacement)?;
        let actor = f.runtime.commit_fresh_session(reservation)?;
        assert_ne!(actor, f.actor);
        f.runtime
            .bind_attacker_lease(actor, replacement, CharacterLease::new(character, 2)?)?;
        f.runtime
            .initialize_source_pinned_lab_player_position(actor, replacement, saved)?;

        visits.expire_returns(
            &mut f.runtime,
            100,
            |_| false,
            |runtime, (actor, session, before), exit| {
                crate::map::floor::prepare_quest_encounter_ejection(
                    runtime,
                    &f.cells,
                    actor,
                    session,
                    before,
                    exit,
                    &BTreeSet::new(),
                )
                .is_ok_and(|proof| runtime.commit_source_step(proof).is_ok())
            },
        );
        assert_eq!(f.runtime.read_actor_position(actor)?.position(), saved);
        assert_eq!(visits.next_due_us(), None);
        assert!(!f.runtime.contains_live_creature(creatures[0]));
        Ok(())
    })
}

#[test]
fn engenc_personal_encounter_pending_requires_original_command_and_physical_fences()
-> Result<(), String> {
    let (mut runtime, actor, session) =
        crate::gameplay_transport::actor_spell::tests::runtime_with_player(71);
    runtime
        .initialize_first_entry_position(actor)
        .map_err(|e| format!("{e:?}"))?;
    let expected = runtime
        .read_actor_position(actor)
        .map_err(|e| format!("{e:?}"))?;
    let command = |n| crate::foundation::CommandId::new(n).map_err(|e| format!("{e:?}"));
    let cause = QuestCause::Use(crate::foundation::CommandRef::new(session, command(7)?));
    let original = Pending {
        actor,
        session,
        expected,
        callback: "oteryn:quest-callback/engenc/asura/s2/entry".into(),
        key: 41,
        revision: 3,
        cause,
        origin: None,
        context: None,
        paid_arrivals: Vec::new(),
        gate_admitted: false,
        ingress_settled: false,
        nest_spawn: None,
        participants: Vec::new(),
        flame: None,
        flame_effect_sent: false,
        projection_target: None,
        ground_actors: None,
        selected_tool: None,
        fenced_scene: None,
    };
    let allowed = |pending: &Pending| {
        pending_encounter_matches(
            pending,
            actor,
            session,
            expected,
            &original.callback,
            original.key,
            original.revision,
            cause,
        )
    };
    assert!(allowed(&original));
    let mut changed = original.clone();
    changed.cause = QuestCause::Use(crate::foundation::CommandRef::new(session, command(8)?));
    assert!(
        !allowed(&changed),
        "another command cannot consume retained work"
    );
    let (_, _, foreign_session) =
        crate::gameplay_transport::actor_spell::tests::runtime_with_player(72);
    let reservation = runtime
        .reserve_fresh_session(foreign_session)
        .map_err(|e| format!("{e:?}"))?;
    let foreign = runtime
        .commit_fresh_session(reservation)
        .map_err(|e| format!("{e:?}"))?;
    changed = original.clone();
    changed.actor = foreign;
    assert!(!allowed(&changed));
    changed = original.clone();
    changed.session = foreign_session;
    assert!(!allowed(&changed));
    changed = original.clone();
    changed.revision += 1;
    assert!(!allowed(&changed));
    changed = original.clone();
    changed.key += 1;
    assert!(!allowed(&changed));
    changed = original.clone();
    changed.callback.push_str("-foreign");
    assert!(!allowed(&changed));
    Ok(())
}

#[test]
fn blocked_follow_up_wave_stays_pending_and_starts_once_its_tile_frees() -> TestResult<()> {
    run_room_test(|| {
        let mut f = RoomFixture::new()?;
        let creatures = f.enter(|| true)?;
        let [boss] = creatures.as_slice() else {
            return Err("fixture boss".into());
        };
        let boss = *boss;
        let occupied = f.runtime.read_actor_position(f.actor)?.position();
        let mut visit = f.visit(creatures.clone()).visit;
        visit.defeated = creatures;
        visit.follow_up = Some(world_callbacks::ClearedEncounterWave {
            destination: f.room.players[0].from,
            monsters: vec![world_callbacks::EncounterMonster {
                alternatives: vec![],
                position: native_position(occupied).ok_or("occupied tile")?,
                creature: "oteryn:creature.rat".into(),
            }],
        });
        let doors = BTreeSet::new();
        // The follow-up spawn tile is occupied (here by the player, as by a
        // previous wave's creature): the wave waits instead of failing the death.
        let start = start_follow_up_wave(
            &mut f.runtime,
            &f.cells,
            &doors,
            |_| false,
            |_, _| Some(false),
            &mut visit,
        );
        assert!(matches!(start, FollowUpStart::Waiting), "{start:?}");
        assert!(visit.follow_up_due());
        assert_eq!(visit.creatures, vec![boss]);

        // Once the tile is free the pending wave starts on a later attempt.
        f.runtime.remove_encounter_actor(boss)?;
        if let Some(wave) = visit.follow_up.as_mut() {
            wave.monsters[0].position = f.room.monsters[0].position;
        }
        let start = start_follow_up_wave(
            &mut f.runtime,
            &f.cells,
            &doors,
            |_| false,
            |_, _| Some(false),
            &mut visit,
        );
        let FollowUpStart::Started(players, _) = start else {
            return Err(format!("wave did not start: {start:?}").into());
        };
        assert_eq!(players.len(), 1);
        assert!(visit.follow_up.is_none() && visit.defeated.is_empty());
        assert!(
            matches!(visit.creatures.as_slice(), [wave] if f.runtime.contains_live_creature(*wave))
        );
        assert_eq!(
            f.runtime.read_actor_position(f.actor)?.position(),
            local(f.room.players[0].from)
        );
        Ok(())
    })
}
