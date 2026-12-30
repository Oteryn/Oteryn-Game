//! Crystal 201189f through the last puzzle before the missing four-offering room.
//! Prepare Premium, carrot, Fire Bug, Death Ring and travel between colour controls.
//! The existing chosen journey continues from the shortcut to the follower report.
use super::fixture::{Harness, debug, id};
use super::full_world_support::{
    ChannelContentPin, FreshAdmissionAuthority, MovementLocalPosition, NativeItemWeights,
    SelectedCapabilities,
};
use super::quest_world_callbacks_fixtures::{input_item, local};
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::content::{CollisionClass, LogicalCell};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::quest_log::QuestLogLines;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_quests::quest::{
    dreamer_carrot, dreamer_death_ring, dreamer_fire_bug,
    dreamer_puzzles::{TOKENS, WALL_CONTROLS},
    loader::load_embedded_quest_state,
    world_callbacks::{self, Callback, Offering, Position},
};
use oteryn_protocol_oteryn::{
    world_object::UseDisposition,
    world_spatial::{StepDirection, StepDisposition},
};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
    time::{Duration, Instant},
};

const NAME: &str = "dreamer_source_slice";
const START: Position = pos(32861, 32240, 9);
// Crystal actions_walls.lua and actions_tic_tac_teleport.lua on the committed cells.
const WALL_EXIT: (i32, i32) = (32762, 32290);
// actions_tic_tac_teleport.lua: either lever of action 8033 lifts these pillars. They close the
// only way from the token hall to the exit, so the lever outside is the one a player pulls.
const BOARD_GATE: (std::ops::RangeInclusive<i32>, i32) = (32835..=32838, 32285);
const fn pos(x: u16, y: u16, z: i8) -> Position {
    Position { x, y, floor: -z }
}

#[test]
fn dreamer_source_slice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    use super::kill_reward_e2e_fixtures::scenario_thread;
    let started = Instant::now();
    let result =
        scenario_thread::run_async_with_stack(scenario_thread::LARGE_STACK_BYTES, async |admin| {
            let harness = Harness::create_appearance(admin, NAME).await?;
            scenario_thread::with_fixture(harness, exercise).await
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

async fn exercise(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let journal = oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&lowered)?;
    let catalogue = Arc::new(lowered.catalogue().clone());
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, active_pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active production content")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    // Use only the pinned regions around the challenge.
    let rooms: Vec<_> = (32720..=33008)
        .step_by(32)
        .flat_map(|x| (32192..=32384).step_by(32).map(move |y| (x, y)))
        .collect();
    let world = super::qc_pinned_world::world_near(native, &rooms)?;

    let cells = world
        .movement_cells(active_pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = world.frame_binding_digest(world_id);
    let server = generation.identity().server_artifact_digest();
    let client = generation.identity().client_artifact_digest();
    let start = local(START);
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        server,
        client,
        frame,
        world.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let deps = Dependencies::with_content(
        pin,
        active_pin.qualified_room().clone(),
        native.spell_book().clone(),
    )?;
    let combat_room = active_pin
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            world.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: start.x,
                y: start.y,
                floor: start.floor,
            },
        )
        .ok_or("field rune room")?;
    let mut owner = deps.owner(h, &authority);
    owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&combat_room));
    owner.active_generation = Some(generation);
    owner.quest_catalogue = Some(catalogue);
    owner.quest_log_content = Some(QuestLogLines::new(journal.content).ok_or("quest log")?);
    super::dreamer_room_fixtures::field_policy(&mut owner, &deps.admitted)?;
    owner.movement_cells = (&cells).into();
    let mut admitted = deps.admitted;
    deps.runtime
        .lock()
        .await
        .initialize_pinned_test_position(deps.actor, start)
        .map_err(debug)?;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("journey character fence")?;
    deps.bind_lease(fence.item_fence()).await?;
    admitted.item_fence = Some(fence.item_fence());
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(server.as_slice()).bind(client.as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            server,
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    let template = crate::durability::starter_grant::StarterTemplate {
        definition: super::viola_book_fixtures::definition(2854),
        ..crate::durability::starter_grant::StarterTemplate::main()
    };
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &NativeItemWeights(native),
            &template,
        )
        .await
        .map_err(debug)?;
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    owner.premium_coordinator = Some(&premium);
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        &offered,
        &[
            3,
            4,
            6,
            11,
            12,
            13,
            14,
            15,
            16,
            18,
            oteryn_protocol_oteryn::world_object::CAPABILITY_RUNE_USE_V1,
            25,
            30,
            oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_STACK_COUNT_V1,
            oteryn_protocol_oteryn::world_object::CAPABILITY_FIELD_RUNES_V1,
        ],
    )
    .ok_or("journey capabilities")?;
    deps.initialize(&owner).await;
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    assert!(owner.track_restored(
        admitted.game_session_id,
        admitted.runtime_actor.ok_or("journey actor")?,
        &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
        fence,
    ));

    // Equipment from outside the quest.
    for (serial, item) in [(60, 3595), (61, 5467), (62, 6299)] {
        input_item(
            &owner,
            fence.item_fence(),
            &Offering {
                position: START,
                item: item_key(item),
                count: 1,
            },
            serial,
            true,
        )
        .await?;
    }
    let callbacks = world_callbacks::load_for(lowered.catalogue())?;
    let entrance = callbacks
        .iter()
        .find(|row| row.key == dreamer_death_ring::JOURNEY_RESET)
        .ok_or("entrance")?;
    let prefix = entrance
        .storage
        .iter()
        .find_map(|row| row.track.strip_suffix("/s1"))
        .ok_or("stage prefix")?;
    let mut journey = Journey {
        prefix,
        owner,
        admitted,
        h,
        mission: 0,
        inventory: inventory(h).await?,
    };
    journey.check("fresh character").await?;
    let chests = super::quest_catalogue_chests_fixtures::cases_including(|key| {
        key.contains(".dreamers_challenge.")
    })?;
    let chest = |uid| {
        chests
            .iter()
            .find(|c| c.unique == uid)
            .ok_or("Dreamer chest")
    };
    journey.entrance(chest(6195)?).await?;
    journey.puzzles(&callbacks, chest(6196)?).await
}
struct Journey<'a, 'f, 's> {
    owner: ComposedFreshAdmission<'a, 'f, 's>,
    admitted: AdmittedSession,
    h: &'a Harness,
    prefix: &'a str,
    mission: u8,
    inventory: BTreeMap<String, i64>,
}

impl Journey<'_, '_, '_> {
    async fn check(&self, interaction: &str) -> TestResult {
        let states: Vec<(String, i64)> = sqlx::query_as(
            "SELECT track_key,value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key LIKE $2 ORDER BY track_key LIMIT 32")
            .bind(id(41).as_slice()).bind(format!("{}/%", self.prefix)).fetch_all(&self.h.pool).await?;
        for stage in 1..=7 {
            let key = format!("{}/s{stage}", self.prefix);
            let value = states
                .iter()
                .find(|(track, _)| track == &key)
                .map_or(0, |(_, value)| *value);
            assert_eq!(
                value,
                i64::from(stage <= self.mission),
                "{interaction}, mission {stage}"
            );
        }
        let completed: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_character_quest_states WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 AND completed_character_revision IS NOT NULL)")
            .bind(id(41).as_slice()).bind(dreamer_fire_bug::QUEST).fetch_one(&self.h.pool).await?;
        assert!(!completed, "{interaction}, premature completion");
        assert_eq!(
            inventory(self.h).await?,
            self.inventory,
            "{interaction}, inventory"
        );
        Ok(())
    }

    fn update(&mut self, item: u16, delta: i64) {
        let key = item_key(item);
        let quantity = self.inventory.entry(key.clone()).or_default();
        *quantity += delta;
        if *quantity == 0 {
            self.inventory.remove(&key);
        }
    }

    async fn entrance(
        &mut self,
        backpack: &super::quest_catalogue_chests_fixtures::CatalogueChest,
    ) -> TestResult {
        self.claim(backpack).await?;
        self.update(2854, 1);
        self.check("Hugo's backpack and refused replay").await?;
        let nested: Vec<(String, i64)> = sqlx::query_as(
            "SELECT i.definition_production_key,i.quantity::bigint FROM game_item_nested_entries n
             JOIN game_item_instances i USING(item_instance_id)
             JOIN game_item_instances root ON root.item_instance_id=n.parent_item_instance_id
             JOIN game_item_container_entries e ON e.item_instance_id=root.item_instance_id
             WHERE e.character_id=encode($1,'hex')::uuid AND root.definition_production_key=$2
             ORDER BY i.definition_production_key LIMIT 5",
        )
        .bind(id(41).as_slice())
        .bind(item_key(2854))
        .fetch_all(&self.h.pool)
        .await?;
        assert_eq!(
            nested,
            [2816, 3285, 3352, 3558].map(|item| (item_key(item), 1))
        );
        self.walk(pos(32861, 32239, 9), 0).await?;
        self.arrived(dreamer_carrot::DESTINATION).await?;
        self.update(3595, -1);
        self.check("premium carrot step").await?;
        self.use_item(dreamer_fire_bug::SOURCE, 3134, Some(2243))
            .await?;
        self.check("retained Fire Bug after ignition").await?;
        self.walk(dreamer_fire_bug::SOURCE, 0).await?;
        self.arrived(dreamer_fire_bug::DESTINATION).await?;
        self.check("Fire Bug portal").await?;
        self.drop_item(pos(32857, 32225, 11), 6299, 1).await?;
        self.update(6299, -1);
        self.check("Death Ring MOVE offering").await?;
        self.walk(pos(32857, 32230, 11), 0).await?;
        self.arrived(dreamer_death_ring::DESTINATION).await?;
        self.mission = 1;
        self.check("Death Ring room exit").await
    }

    async fn puzzles(
        &mut self,
        callbacks: &[Callback],
        book: &super::quest_catalogue_chests_fixtures::CatalogueChest,
    ) -> TestResult {
        let callback = |key: &str| {
            callbacks
                .iter()
                .find(|c| c.key == key)
                .ok_or_else(|| format!("missing {key}"))
        };
        let colour = callback("oteryn:quest-callback/m07/dreamer-riddle-exit")?;
        let wall = callback(oteryn_gameplay_quests::quest::dreamer_puzzles::WALL_EXIT)?;
        let board = callback(oteryn_gameplay_quests::quest::dreamer_puzzles::BOARD_EXIT)?;
        let source = |row: &Callback| {
            row.selector
                .native
                .as_ref()
                .map(|n| n.position)
                .ok_or("puzzle source")
        };

        for (index, (control, count)) in COLOUR_MOVES.into_iter().enumerate() {
            let plate = if control < 6 {
                pos(32816, 32334 + control, 9)
            } else {
                pos(32818 + control - 6, 32332, 9)
            };
            let beside = pos(
                plate.x - u16::from(control < 6),
                plate.y - u16::from(control >= 6),
                9,
            );
            if index > 0 {
                // Every press is a real step; only the plain floor between two of the 124
                // switch changes is skipped, or the journey outlasts its time limit.
                super::l6_native_signs_fixtures::relocate(
                    &self.owner,
                    self.admitted.runtime_actor.ok_or("actor")?,
                    self.admitted.game_session_id,
                    beside,
                )
                .await?;
            }
            for _ in 0..count {
                self.walk(plate, 0).await?;
                self.walk(beside, 0).await?;
                self.check("matching-colour floor switch").await?;
            }
        }
        self.walk(source(colour)?, 0).await?;
        self.arrived(colour.teleport.ok_or("colour exit")?).await?;
        self.walk(pos(32765, 32275, 14), 0).await?;
        self.mission = 2;
        self.check("matching-colour exit and wall room approach")
            .await?;
        // The cave ring leads to this teleport. The teleport at 32762,32280 stands inside the
        // walled room and only leads back out to the ring.
        self.walk(pos(32764, 32305, 14), 0).await?;
        self.arrived(pos(32762, 32289, 14)).await?;
        // movement_wall_teleport.lua returns the player to the ring with walls still up.
        self.walk(pos(32762, 32290, 14), 0).await?;
        self.arrived(wall.failure_teleport.ok_or("closed exit")?)
            .await?;
        self.check("closed wall exit refused").await?;
        self.walk(pos(32764, 32305, 14), 0).await?;
        self.arrived(pos(32762, 32289, 14)).await?;
        for (x, y) in WALL_CONTROLS {
            self.use_item(pos(x, y, 14), 2772, None).await?;
            self.check("wall lever").await?;
        }
        self.walk(pos(32762, 32290, 14), 0).await?;
        self.arrived(wall.teleport.ok_or("wall exit")?).await?;
        self.mission = 3;
        self.check("open wall exit").await?;

        self.claim(book).await?;
        self.update(2821, 1);
        self.check("Book of the Lost Heroes").await?;
        let book: String = sqlx::query_scalar(
            "SELECT t.text FROM game_item_texts t JOIN game_item_instances i USING(item_instance_id) \
             JOIN game_item_container_entries e USING(item_instance_id) \
             WHERE e.character_id=encode($1,'hex')::uuid AND i.definition_production_key=$2 LIMIT 1",
        )
        .bind(id(41).as_slice())
        .bind(item_key(2821))
        .fetch_one(&self.h.pool)
        .await?;
        assert_eq!(
            book,
            "Book of the Lost Heroes\nAskuro\nMantar\nIldoni\nMaxmof\nXemodo\nOxanti"
        );
        self.dispense_tokens().await?;
        self.update(3547, 8);
        self.update(3548, 12);
        self.check("token switch").await?;
        self.dispense_tokens().await?;
        self.update(3547, 8);
        self.update(3548, 12);
        self.check("token switch can replenish lost pieces").await?;
        for (x, y, item) in **TOKENS {
            self.drop_item(pos(x, y, 14), item, 1).await?;
            self.update(item, -1);
            self.check("tic-tac-toe token placed through MOVE").await?;
        }
        self.use_item(pos(32836, 32278, 14), 2772, None).await?;
        // Cross the passage before the inner lever restores the pillars.
        self.walk(pos(32835, 32286, 14), 0).await?;
        self.use_item(pos(32834, 32285, 14), 2772, None).await?;
        self.use_item(pos(32834, 32285, 14), 2772, None).await?;
        self.check("tic-tac-toe switch").await?;
        self.walk(source(board)?, 0).await?;
        self.arrived(board.teleport.ok_or("board landing")?).await?;
        self.mission = 4;
        self.check("tic-tac-toe exit").await?;
        super::dreamer_room_fixtures::dream_room!(self, self.h);
        self.update(2874, 1);
        self.check("dream room").await
    }

    fn tick(&mut self, duration: Duration) -> TestResult {
        self.owner.clock_origin = self
            .owner
            .clock_origin
            .checked_sub(duration)
            .ok_or("fixture clock")?;
        Ok(())
    }

    async fn current(&self) -> TestResult<MovementLocalPosition> {
        super::full_world_support::position(
            &self.owner,
            self.admitted.runtime_actor.ok_or("actor")?,
        )
        .await
    }

    async fn arrived(&self, expected: Position) -> TestResult {
        assert_eq!(self.current().await?, local(expected), "journey landing");
        Ok(())
    }

    async fn walk(&mut self, target: Position, reach: u16) -> TestResult {
        let current = self.current().await?;
        let cells = &self.owner.movement_cells;
        let map = self.owner.bundle_map().ok_or("world")?;
        let destination = local(target);
        if current.floor != destination.floor {
            return Err(format!("cannot approach {destination:?} from {current:?}").into());
        }
        let mut frontier = VecDeque::from([(current.x, current.y)]);
        let mut parents = BTreeMap::from([((current.x, current.y), None)]);
        let mut end = None;
        for _ in 0..4096 {
            let Some((x, y)) = frontier.pop_front() else {
                break;
            };
            if x.abs_diff(destination.x).max(y.abs_diff(destination.y)) <= u32::from(reach) {
                end = Some((x, y));
                break;
            }
            for direction in [
                StepDirection::North,
                StepDirection::East,
                StepDirection::South,
                StepDirection::West,
                StepDirection::NorthEast,
                StepDirection::SouthEast,
                StepDirection::SouthWest,
                StepDirection::NorthWest,
            ] {
                // The wall room's exit tile is its centre, so the levers are reached diagonally.
                if direction.is_diagonal()
                    && !(current.floor == 14
                        && x.abs_diff(WALL_EXIT.0).max(y.abs_diff(WALL_EXIT.1)) <= 1)
                {
                    continue;
                }
                let (dx, dy) = direction.delta();
                let next = (x + dx, y + dy);
                if parents.contains_key(&next)
                    || next
                        .0
                        .abs_diff(destination.x)
                        .max(next.1.abs_diff(destination.y))
                        > 80
                {
                    continue;
                }
                let cell = LogicalCell {
                    x: next.0,
                    y: next.1,
                    z: i32::from(current.floor),
                };
                // Travel between the colour controls without pressing another switch.
                // Approach offerings from a free neighbour, keeping the board intact.
                if current.floor == 14
                    && TOKENS
                        .iter()
                        .any(|&(x, y, _)| (i32::from(x), i32::from(y)) == next)
                {
                    continue;
                }
                let colour_switch = current.floor == 9
                    && ((next.0 == 32816 && (32334..=32339).contains(&next.1))
                        || (next.1 == 32332 && (32818..=32823).contains(&next.0)));
                // Crystal's movement_wall_teleport.lua sends an early step out of the wall room.
                let wall_exit = current.floor == 14 && next == WALL_EXIT;
                // The static cells keep the pillars; the live World says whether they are lifted.
                let lifted_gate = current.floor == 14
                    && next.1 == BOARD_GATE.1
                    && BOARD_GATE.0.contains(&next.0)
                    && !map.facts.quest_callback_blocked(
                        map.overlay.base(),
                        crate::map::overlay::TilePos {
                            x: u16::try_from(next.0)?,
                            y: u16::try_from(next.1)?,
                            floor: target.floor,
                        },
                        false,
                    );
                if !(lifted_gate
                    || matches!(
                        cells.index().lookup(cells.scope(), cell),
                        Ok(CollisionClass::Walkable)
                    ))
                    || (next != (destination.x, destination.y)
                        && (colour_switch
                            || wall_exit
                            || crate::map::floor::is_teleport(cells, cell)))
                {
                    continue;
                }
                parents.insert(next, Some(((x, y), direction)));
                frontier.push_back(next);
            }
        }
        let mut at =
            end.ok_or_else(|| format!("no production route from {current:?} to {target:?}"))?;
        let mut steps = Vec::new();
        while let Some(&(previous, direction)) = parents.get(&at).and_then(Option::as_ref) {
            steps.push(direction);
            at = previous;
        }
        for direction in steps.into_iter().rev() {
            self.tick(Duration::from_millis(450))?;
            let (outcome, _) = self
                .owner
                .paced_step(
                    self.admitted.runtime_actor.ok_or("actor")?,
                    self.admitted.game_session_id,
                    direction,
                )
                .await;
            assert_eq!(
                outcome.disposition,
                StepDisposition::Moved,
                "approaching {target:?}"
            );
            if direction.is_diagonal() {
                // A diagonal step costs three cardinal beats.
                self.tick(Duration::from_millis(900))?;
            }
        }
        Ok(())
    }

    async fn dispense_tokens(&mut self) -> TestResult {
        self.use_item(pos(32838, 32263, 14), 2772, Some(2272))
            .await?;
        self.check("first pull only turns the lever").await?;
        // USE addresses the original placement, including after its first turn.
        self.use_item(pos(32838, 32263, 14), 2772, Some(2272))
            .await?;
        for (at, item, count) in [
            (pos(32838, 32264, 14), 3547, 8),
            (pos(32839, 32263, 14), 3548, 12),
        ] {
            self.walk(at, 1).await?;
            self.admitted = super::dreamer_board_fixtures::pickup(
                &self.owner,
                self.admitted,
                at,
                item_reference(&self.owner, item)?,
                count,
            )
            .await?;
        }
        Ok(())
    }

    async fn use_item(&mut self, at: Position, appearance: u16, uid: Option<u16>) -> TestResult {
        self.walk(at, 1).await?;
        let map = self.owner.bundle_map().ok_or("world")?;
        let base = map.overlay.base();
        let tile = base.tile(at.x, at.y, at.floor).ok_or("source tile")?;
        let ordinal = super::qc_pinned_world::ordinal(tile, appearance, uid)?;

        let result = super::classic_quest_native_fixtures::use_object(
            &mut self.owner,
            &mut self.admitted,
            at,
            ordinal,
        )
        .await?;
        assert_eq!(
            result,
            UseDisposition::Committed,
            "USE {appearance} at {at:?}"
        );
        Ok(())
    }

    async fn claim(
        &mut self,
        chest: &super::quest_catalogue_chests_fixtures::CatalogueChest,
    ) -> TestResult {
        let (x, y, floor) = chest.position;
        let at = Position { x, y, floor };
        self.walk(at, 1).await?;
        let map = self.owner.bundle_map().ok_or("world")?;
        let tile = map.overlay.base().tile(x, y, floor).ok_or("reward tile")?;
        let ordinal = super::qc_pinned_world::ordinal(tile, chest.appearance, Some(chest.unique))?;
        super::classic_quest_native_fixtures::reward(
            &mut self.owner,
            &mut self.admitted,
            at,
            ordinal,
        )
        .await
    }

    async fn drop_item(&mut self, at: Position, item: u16, count: u8) -> TestResult {
        if item != 6299 {
            self.walk(at, 1).await?;
        }
        let reference = item_reference(&self.owner, item)?;
        let (next, outcome, _) = super::map_seed_planting_fixtures::drop_exchange_at(
            &self.owner,
            self.admitted,
            self.admitted.continuity.next_command_id,
            None,
            reference,
            count,
            false,
            oteryn_protocol_oteryn::item_view::WorldTilePosition {
                x: i32::from(at.x),
                y: i32::from(at.y),
                floor: -i16::from(at.floor),
            },
        )
        .await?;
        self.admitted = next;
        assert_eq!(
            outcome,
            Some(oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Moved),
            "MOVE item {item} to {at:?}"
        );
        Ok(())
    }
}
fn item_key(item: u16) -> String {
    format!("oteryn:item.tibia.i{item}")
}

fn item_reference(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    item: u16,
) -> TestResult<std::num::NonZeroU32> {
    owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", &item_key(item), "definition-r1"))
        .ok_or_else(|| format!("active item binding for {item}").into())
}

async fn inventory(h: &Harness) -> TestResult<BTreeMap<String, i64>> {
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT i.definition_production_key,sum(i.quantity)::bigint FROM game_item_container_entries e          JOIN game_item_instances i USING(item_instance_id) WHERE e.character_id=encode($1,'hex')::uuid          AND i.lifecycle=1 GROUP BY i.definition_production_key ORDER BY i.definition_production_key LIMIT 64")
        .bind(id(41).as_slice()).fetch_all(&h.pool).await?;
    Ok(rows.into_iter().collect())
}

// Legal row/column presses that solve the committed B3 board, in zero-based control order.
const COLOUR_MOVES: [(u16, u16); 124] = [
    (2, 4),
    (11, 5),
    (2, 2),
    (11, 1),
    (0, 5),
    (8, 1),
    (0, 1),
    (8, 5),
    (6, 3),
    (1, 2),
    (6, 3),
    (1, 4),
    (6, 3),
    (3, 3),
    (6, 3),
    (3, 3),
    (5, 3),
    (8, 2),
    (5, 3),
    (8, 4),
    (4, 5),
    (9, 3),
    (4, 1),
    (9, 3),
    (5, 3),
    (10, 2),
    (5, 3),
    (10, 4),
    (6, 3),
    (2, 4),
    (6, 3),
    (2, 2),
    (1, 2),
    (7, 1),
    (1, 4),
    (7, 5),
    (10, 4),
    (4, 3),
    (10, 2),
    (4, 3),
    (4, 2),
    (9, 5),
    (4, 4),
    (9, 1),
    (1, 5),
    (7, 5),
    (1, 1),
    (7, 1),
    (9, 4),
    (0, 4),
    (9, 2),
    (0, 2),
    (5, 1),
    (7, 1),
    (5, 5),
    (7, 5),
    (11, 2),
    (5, 2),
    (11, 4),
    (5, 4),
    (7, 1),
    (1, 5),
    (7, 5),
    (1, 1),
    (7, 5),
    (0, 1),
    (7, 1),
    (0, 5),
    (8, 2),
    (2, 2),
    (8, 4),
    (2, 4),
    (11, 5),
    (4, 2),
    (11, 1),
    (4, 4),
    (8, 1),
    (2, 1),
    (8, 5),
    (2, 5),
    (2, 2),
    (8, 2),
    (2, 4),
    (8, 4),
    (9, 1),
    (2, 4),
    (9, 5),
    (2, 2),
    (7, 4),
    (0, 5),
    (7, 2),
    (0, 1),
    (4, 5),
    (6, 1),
    (4, 1),
    (6, 5),
    (5, 4),
    (6, 2),
    (5, 2),
    (6, 4),
    (4, 4),
    (6, 1),
    (4, 2),
    (6, 5),
    (4, 5),
    (9, 5),
    (4, 1),
    (9, 1),
    (9, 1),
    (5, 5),
    (9, 5),
    (5, 1),
    (8, 5),
    (1, 1),
    (8, 1),
    (1, 5),
    (0, 2),
    (10, 1),
    (0, 4),
    (10, 5),
    (0, 1),
    (10, 1),
    (0, 5),
    (10, 5),
];
