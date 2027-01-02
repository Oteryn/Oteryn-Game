//! Fights of the Crystal server from their rows: the real rows of each group run through
//! the real tick, on the donor's own tiles.
use super::super::opposed_forces::local;
use super::super::stage::fixture::{arena, damage, health, spawn, walk};
use super::*;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use std::cell::RefCell;
use std::collections::BTreeSet;

#[path = "boss_room_emperor_tests.rs"]
mod emperor;
#[path = "boss_room_ferumbras_tests.rs"]
mod ferumbras;
#[path = "boss_room_lost_use_tests.rs"]
mod lost_use;
#[path = "boss_room_open_tests.rs"]
mod open;

const SECOND: u64 = 1_000_000;
const ROWS: &str =
    include_str!("../../../../quests/src/quest/world_callbacks/boss_room_fights.json");

struct Fight {
    runtime: ChannelRuntimeV1,
    party: Vec<(ExactActorRef, GameSessionId)>,
    encounter: Encounter,
    fight: RoomFight,
    moved: RefCell<Vec<(ExactActorRef, MovementLocalPosition)>>,
    feedback: Feedback,
    hit: u32,
    /// The objects of the map that matter, with the turns of the fight.
    objects: BTreeSet<(Position, u16)>,
    shown: usize,
    /// Something stands on every tile.
    full: bool,
}

fn key(name: &str) -> String {
    format!("oteryn:creature.{name}")
}

fn tile(x: u16, y: u16, z: i8) -> Position {
    Position { x, y, floor: -z }
}

/// The fight of this row with its team already inside.
fn enter(row: &str, creatures: &[(&str, i64)]) -> Result<Fight, CarrierError> {
    #[derive(serde::Deserialize)]
    struct File {
        callbacks: Vec<Callback>,
    }
    let broken = |_| CarrierError::PlanConflict;
    let mut file: File = serde_json::from_str(ROWS).map_err(broken)?;
    if row == "count-vlarkorth" {
        file.callbacks = oteryn_gameplay_quests::quest::world_callbacks::load()
            .map_err(|_| CarrierError::PlanConflict)?
            .into_iter()
            .filter(|callback| callback.key.ends_with("boss-fight-count-vlarkorth"))
            .collect();
    }
    if row == "ugly-monster" {
        file.callbacks.push(
            oteryn_gameplay_quests::quest::world_callbacks::boss_room::ugly_monster_callback()
                .map_err(|_| CarrierError::PlanConflict)?,
        );
    }
    let encounter = file
        .callbacks
        .into_iter()
        .find(|callback| callback.key == format!("oteryn:quest-callback/boss-fight-{row}"))
        .and_then(|callback| callback.effects.encounter.clone())
        .ok_or(CarrierError::PlanConflict)?;
    let named: Vec<_> = creatures
        .iter()
        .map(|&(name, health)| (key(name), health))
        .collect();
    let named: Vec<_> = named
        .iter()
        .map(|(name, health)| (name.as_str(), *health))
        .collect();
    let mut starts: Vec<MovementLocalPosition> = Vec::new();
    for (step, pad) in (0..).zip(encounter.players.iter().take(3)) {
        let to = local(pad.to);
        starts.push(MovementLocalPosition {
            x: to.x + step,
            ..to
        });
    }
    if let Some(EncounterPhase::BossRoom(room)) = &encounter.phase
        && room.open
    {
        // Two players of an open room wait before its door, or inside when it has none.
        let wait = room.doors.first();
        starts = vec![local(wait.map_or(encounter.room_max, |door| door.back)); 2];
        starts[1].x -= 1;
    }
    let (mut runtime, party) = arena(&named, &starts)?;
    // The bare profiles of the arena carry no death scripts; the fight counts its own deaths.
    runtime.use_classic_creature_deaths()?;
    let actors = encounter
        .monsters
        .iter()
        .map(|monster| spawn(&mut runtime, &monster.creature, local(monster.position)))
        .collect::<Result<Vec<_>, _>>()?;
    let Some(EncounterPhase::BossRoom(room)) = encounter.phase.clone() else {
        return Err(CarrierError::PlanConflict);
    };
    let fight = RoomFight::bind(&mut runtime, &encounter, &room, (&actors, &party), 0)?;
    Ok(Fight {
        runtime,
        party,
        encounter,
        fight,
        moved: RefCell::new(Vec::new()),
        feedback: Vec::new(),
        hit: 0,
        objects: BTreeSet::new(),
        shown: 0,
        full: false,
    })
}

impl Fight {
    /// One tick; the moves of players are written down, not walked.
    fn tick(&mut self, second: u64) -> Result<bool, CarrierError> {
        let runs = self.on_stage(|fight, runtime, stage, feedback| {
            fight.advance(runtime, stage, second * SECOND, feedback)
        });
        for cue in &self.fight.cues[self.shown..] {
            if let Cue::Mirror {
                at,
                ids,
                appearance,
            } = cue
            {
                self.objects.remove(&(*at, ids[0]));
                if *appearance > 0 {
                    self.objects.insert((*at, *appearance));
                }
            }
        }
        self.shown = self.fight.cues.len();
        runs
    }

    /// Every second of this range; the fight goes on through all of them.
    fn run(&mut self, seconds: std::ops::RangeInclusive<u64>) -> Result<(), CarrierError> {
        for second in seconds {
            assert!(self.tick(second)?, "second {second}");
        }
        Ok(())
    }

    /// The given player uses the item on the first living `creature`.
    fn offer(
        &mut self,
        by: (usize, u64),
        item: u32,
        creature: &str,
        second: u64,
    ) -> Result<Option<ItemAnswer>, CarrierError> {
        let creature = *self
            .actors(creature)
            .first()
            .ok_or(CarrierError::PlanConflict)?;
        self.offer_at(by, item, Aim::Creature(creature), second)
    }

    fn offer_at(
        &mut self,
        (player, use_id): (usize, u64),
        item: u32,
        aim: Aim,
        second: u64,
    ) -> Result<Option<ItemAnswer>, CarrierError> {
        let command = self.command(player, use_id)?;
        let (player, item) = (self.party[player], format!("oteryn:item.tibia.i{item}"));
        Ok(self.on_stage(|fight, runtime, stage, _| {
            let vocation = (stage.vocation)(runtime, player.0, player.1);
            let offer = ItemOffer {
                player,
                aim,
                item: &item,
                vocation,
                command,
                now_us: second * SECOND,
            };
            fight.offer_item(runtime, stage, &offer)
        }))
    }

    fn command(&self, player: usize, use_id: u64) -> Result<CommandRef, CarrierError> {
        let id = crate::foundation::CommandId::new(use_id).map_err(|_| CarrierError::WrongScope)?;
        Ok(CommandRef::new(self.party[player].1, id))
    }

    /// Whether these words stood over this tile.
    fn cried(&self, at: Position, text: &str) -> bool {
        self.fight.cues.iter().any(
            |cue| matches!(cue, Cue::Cry(_, tile, _, line) if *tile == local(at) && *line == text),
        )
    }

    fn said(&self, text: &str) -> bool {
        self.fight
            .cues
            .iter()
            .any(|cue| matches!(cue, Cue::Say(_, _, line) if *line == text))
    }

    fn on_stage<R>(
        &mut self,
        run: impl FnOnce(&mut RoomFight, &mut ChannelRuntimeV1, &Stage<'_>, &mut Feedback) -> R,
    ) -> R {
        let (encounter, moved, objects) = (&self.encounter, &self.moved, &self.objects);
        let inside = |at: MovementLocalPosition| {
            encounter.areas().any(|[min, max]| {
                let (min, max) = (local(min), local(max));
                at.floor == min.floor
                    && (min.x..=max.x).contains(&at.x)
                    && (min.y..=max.y).contains(&at.y)
            })
        };
        let dead = |_| false;
        let full = self.full;
        let walkable = |_: &ChannelRuntimeV1, _: MovementLocalPosition| !full;
        let eject = |_: &mut ChannelRuntimeV1,
                     players: Vec<Player>,
                     to: MovementLocalPosition|
         -> Result<(), CarrierError> {
            moved
                .borrow_mut()
                .extend(players.iter().map(|player| (player.0, to)));
            Ok(())
        };
        let mirror =
            |at: Position, ids: [u16; 4]| ids.into_iter().find(|id| objects.contains(&(at, *id)));
        // The first three players: a knight, a druid and one without a vocation.
        let vocation = |_: &ChannelRuntimeV1, actor: ExactActorRef, _: GameSessionId| {
            let index = self.party.iter().position(|player| player.0 == actor)?;
            ["knight", "druid"].get(index).copied()
        };
        let stage = Stage {
            inside: &inside,
            dead: &dead,
            walkable: &walkable,
            eject: &eject,
            mirror: &mirror,
            vocation: &vocation,
        };
        run(
            &mut self.fight,
            &mut self.runtime,
            &stage,
            &mut self.feedback,
        )
    }

    fn actors(&self, name: &str) -> Vec<ExactActorRef> {
        self.fight.actors(&key(name))
    }

    fn at(&self, name: &str) -> Option<MovementLocalPosition> {
        let actor = *self.actors(name).first()?;
        self.runtime
            .companion_snapshot(actor)
            .ok()
            .map(|snapshot| snapshot.position)
    }

    fn hurt(&mut self, name: &str, amount: i64) -> Result<(), CarrierError> {
        let actor = *self
            .actors(name)
            .first()
            .ok_or(CarrierError::PlanConflict)?;
        self.hit += 1;
        damage(&mut self.runtime, actor, amount, self.hit)
    }

    /// Every living one dies; `true` once the fight is won.
    fn kill(&mut self, name: &str, second: u64) -> bool {
        let mut won = false;
        for actor in self.actors(name) {
            let at = self
                .runtime
                .companion_snapshot(actor)
                .map(|snapshot| snapshot.position);
            let (Ok(at), Ok(_)) = (at, self.runtime.remove_encounter_actor(actor)) else {
                continue;
            };
            won = self.fight.projected_death(actor, at, second * SECOND);
        }
        won
    }

    fn told(&self, text: &str) -> bool {
        self.feedback.iter().any(|(_, line)| *line == text)
    }
}

#[test]
fn the_shatterer_is_freed_by_four_levers_and_leaves_a_way_out() -> Result<(), CarrierError> {
    // actions_the_shatterer_levers.lua.
    let mut fight = enter(
        "the-shatterer",
        &[
            ("the_shatterer", 220_000),
            ("fury", 4_100),
            ("destroyer", 3_700),
        ],
    )?;
    let player = fight.party[0];
    let levers = [
        tile(33385, 32410, 14),
        tile(33403, 32391, 14),
        tile(33430, 32418, 14),
    ];
    for lever in levers {
        assert!(fight.fight.use_object(player, lever, 8911));
    }
    assert!(fight.tick(1)?);
    assert_eq!(fight.actors("fury").len(), 8);
    assert_eq!(fight.actors("destroyer").len(), 7);
    assert_eq!(
        fight.at("the_shatterer"),
        Some(local(tile(33406, 32418, 14)))
    );
    assert!(fight.fight.use_object(player, tile(33410, 32441, 14), 8911));
    assert!(fight.tick(2)?);
    assert_eq!(
        fight.at("the_shatterer"),
        Some(local(tile(33400, 32415, 14)))
    );
    assert!(fight.kill("the_shatterer", 3));
    assert!(fight.tick(4)?);
    assert!(fight.fight.cues.contains(&Cue::Item {
        at: local(tile(33393, 32438, 14)),
        appearance: 22761,
        remove: false
    }));
    assert!(fight.tick(122)?, "two minutes to leave");
    assert!(!fight.tick(123)?);
    assert!(fight.actors("fury").is_empty(), "the room is empty again");
    Ok(())
}

#[test]
fn the_sandking_hides_three_times_and_then_splits() -> Result<(), CarrierError> {
    // creaturescripts_sandking.lua.
    let mut fight = enter(
        "the-sandking",
        &[
            ("the_sandking_fake", 50_000),
            ("the_sandking", 50_000),
            ("sand_vortex", 20_000),
            ("sand_brood", 3_000),
        ],
    )?;
    let mut second = 1;
    for _ in 0..3 {
        assert!(fight.tick(second)?);
        fight.hurt("the_sandking_fake", 2_500)?;
        assert!(fight.tick(second + 1)?);
        assert_eq!(
            fight.actors("the_sandking_fake").len(),
            1,
            "not below 95 percent"
        );
        fight.hurt("the_sandking_fake", 1)?;
        assert!(fight.tick(second + 2)?);
        assert!(fight.actors("the_sandking_fake").is_empty());
        assert_eq!(fight.actors("sand_vortex").len(), 4);
        for wave in 3..=54 {
            assert!(fight.tick(second + wave)?);
        }
        assert_eq!(fight.actors("sand_brood").len(), 10);
        assert!(
            fight.actors("the_sandking_fake").is_empty(),
            "his brood lives"
        );
        assert!(!fight.kill("sand_brood", second + 55));
        for wave in 55..=60 {
            assert!(fight.tick(second + wave)?);
        }
        assert!(fight.actors("sand_vortex").is_empty());
        assert_eq!(
            fight.at("the_sandking_fake"),
            Some(local(tile(33099, 31859, 15)))
        );
        second += 61;
    }
    fight.hurt("the_sandking_fake", 25_000)?;
    assert!(fight.tick(second)?);
    assert_eq!(fight.actors("the_sandking_fake").len(), 1, "not below half");
    fight.hurt("the_sandking_fake", 1)?;
    assert!(fight.tick(second + 1)?);
    let three = fight.actors("the_sandking_fake");
    assert_eq!(three.len(), 3);
    assert!(
        three
            .iter()
            .all(|one| health(&fight.runtime, *one) == 25_000)
    );
    let first = three[0];
    let at = fight.runtime.companion_snapshot(first)?.position;
    fight.runtime.remove_encounter_actor(first)?;
    assert!(
        !fight
            .fight
            .projected_death(first, at, (second + 2) * SECOND)
    );
    assert!(fight.tick(second + 2)?);
    assert!(
        fight.actors("the_sandking_fake").is_empty(),
        "they share one life"
    );
    let king = fight.actors("the_sandking");
    assert_eq!(king.len(), 1);
    assert_eq!(health(&fight.runtime, king[0]), 25_000);
    assert!(fight.kill("the_sandking", second + 3));
    Ok(())
}

#[test]
fn the_world_devourer_waits_for_three_dead_bosses() -> Result<(), CarrierError> {
    // actions_final_lever.lua: every 30 seconds the rooms change until all three are dead.
    let mut fight = enter(
        "world-devourer",
        &[
            ("world_devourer", 25_000),
            ("the_hunger", 60_000),
            ("the_destruction", 60_000),
            ("the_rage", 60_000),
            ("spark_of_destruction", 1_000),
        ],
    )?;
    assert_eq!(fight.party.len(), 3);
    assert!(fight.tick(1)?);
    assert!(!fight.kill("the_hunger", 2));
    assert!(fight.tick(29)?);
    assert!(fight.moved.borrow().is_empty());
    assert!(fight.tick(31)?);
    assert_eq!(fight.moved.borrow().len(), 3, "one shift for every player");
    assert_eq!(fight.actors("the_hunger").len(), 1, "the dead one is back");
    assert_eq!(fight.at("the_rage"), Some(local(tile(32299, 31369, 14))));
    assert!(fight.actors("world_devourer").is_empty());
    for name in ["the_hunger", "the_destruction", "the_rage"] {
        assert!(!fight.kill(name, 40));
    }
    fight.moved.borrow_mut().clear();
    assert!(fight.tick(61)?);
    let middle: Vec<_> = fight.moved.borrow().iter().map(|entry| entry.1).collect();
    assert_eq!(middle.len(), 3);
    assert!(middle.iter().all(|at| at.y == 31357));
    assert_eq!(fight.actors("world_devourer").len(), 1);
    assert!(
        fight.actors("the_hunger").is_empty(),
        "only the devourer is left"
    );
    assert!(fight.tick(62)?);
    assert_eq!(fight.actors("spark_of_destruction").len(), 4);
    assert!(!fight.kill("spark_of_destruction", 63));
    assert!(fight.tick(73)?);
    assert_eq!(fight.actors("spark_of_destruction").len(), 4, "refilled");
    assert!(fight.kill("world_devourer", 74));
    Ok(())
}

/// The last boss finds no free tile: he comes as soon as there is one, and only once.
#[test]
fn a_boss_without_a_free_tile_comes_later() -> Result<(), CarrierError> {
    let mut fight = enter(
        "world-devourer",
        &[
            ("world_devourer", 25_000),
            ("the_hunger", 60_000),
            ("the_destruction", 60_000),
            ("the_rage", 60_000),
            ("spark_of_destruction", 1_000),
        ],
    )?;
    assert!(fight.tick(1)?);
    assert!(fight.tick(31)?);
    for name in ["the_hunger", "the_destruction", "the_rage"] {
        assert!(!fight.kill(name, 40));
    }
    fight.full = true;
    fight.run(61..=64)?;
    assert!(fight.actors("world_devourer").is_empty());
    fight.full = false;
    fight.run(65..=66)?;
    assert_eq!(fight.actors("world_devourer").len(), 1);
    assert!(fight.kill("world_devourer", 67));
    Ok(())
}

#[test]
fn the_brothers_take_turns_and_share_their_strength() -> Result<(), CarrierError> {
    // creaturescripts_sirs.lua.
    let (nictros, baeloc) = ("sir_nictros", "sir_baeloc");
    let mut fight = enter(
        "sir-baeloc-and-sir-nictros",
        &[(nictros, 150_000), (baeloc, 150_000)],
    )?;
    for second in 1..=14 {
        assert!(fight.tick(second)?);
    }
    assert_eq!(fight.at(nictros), Some(local(tile(33426, 31437, 13))));
    fight.hurt(nictros, 60_000)?;
    assert!(fight.tick(15)?);
    assert_eq!(fight.at(baeloc), Some(local(tile(33422, 31428, 13))));
    fight.hurt(nictros, 1)?;
    assert!(fight.tick(16)?);
    assert_eq!(fight.at(nictros), Some(local(tile(33427, 31428, 13))));
    assert_eq!(fight.at(baeloc), Some(local(tile(33423, 31437, 13))));
    fight.hurt(baeloc, 90_000)?;
    assert!(fight.tick(17)?);
    assert_eq!(fight.at(nictros), Some(local(tile(33424, 31437, 13))));
    assert!(fight.tick(19)?);
    let brother = fight.actors(baeloc);
    assert_eq!(
        health(&fight.runtime, brother[0]),
        78_000,
        "19 points behind"
    );
    assert!(fight.tick(21)?);
    assert_eq!(
        health(&fight.runtime, brother[0]),
        78_000,
        "8 points behind"
    );
    assert!(!fight.kill(nictros, 22), "one brother alone wins nothing");
    assert!(fight.kill(baeloc, 23));
    Ok(())
}

#[test]
fn a_seal_boss_opens_his_way_out_and_charges_the_kill() -> Result<(), CarrierError> {
    let mut fight = enter("plagirath", &[("plagirath", 290_000)])?;
    assert!(fight.tick(1)?);
    let boss = fight.actors("plagirath")[0];
    walk(&mut fight.runtime, boss, local(tile(33170, 31502, 13)))?;
    assert!(fight.tick(2)?);
    assert!(fight.kill("plagirath", 3));
    assert!(fight.tick(4)?);
    assert_eq!(fight.fight.room.charge, BossCharge::Kill);
    assert_eq!(fight.fight.room.cooldown_s, 158_400);
    assert!(fight.fight.cues.contains(&Cue::Item {
        at: local(tile(33174, 31511, 13)),
        appearance: 22761,
        remove: false
    }));
    assert!(!fight.tick(64)?);
    assert_eq!(fight.moved.borrow().len(), fight.party.len());
    Ok(())
}

#[test]
fn azerus_leaves_a_portal_where_he_fell_for_two_minutes() -> Result<(), CarrierError> {
    // actions_last_fight.lua: a wave of six each minute, Azerus after 18 seconds, killable
    // after three minutes, everything gone after five.
    let mut fight = enter(
        "azerus",
        &[
            ("rift_worm", 2_800),
            ("rift_scythe", 3_600),
            ("rift_brood", 3_000),
            ("war_golem", 4_300),
            ("azerus2", 7_500),
            ("azerus", 7_500),
        ],
    )?;
    assert!(fight.tick(0)?);
    assert_eq!(fight.actors("rift_worm").len(), 6);
    assert!(fight.tick(17)?);
    assert!(fight.actors("azerus2").is_empty());
    assert!(fight.tick(18)?);
    assert_eq!(fight.at("azerus2"), Some(local(tile(32783, 31167, 10))));
    assert!(!fight.kill("rift_worm", 20));
    assert!(fight.tick(60)?);
    assert_eq!(fight.actors("rift_scythe").len(), 6);
    assert!(fight.tick(120)?, "nobody has to stay in an open room");
    assert_eq!(fight.actors("rift_brood").len(), 6);
    assert!(fight.tick(180)?);
    assert_eq!(fight.actors("war_golem").len(), 6);
    assert!(fight.actors("azerus2").is_empty());
    assert_eq!(fight.at("azerus"), Some(local(tile(32783, 31167, 10))));
    assert!(fight.kill("azerus", 200));
    // creaturescritps_azerus_kill.lua: a portal where he fell, for two minutes, and no
    // other monster stays.
    assert!(fight.tick(201)?);
    for left in ["rift_scythe", "rift_brood", "war_golem"] {
        assert!(fight.actors(left).is_empty());
    }
    let portal = local(tile(32783, 31167, 10));
    let open = Cue::Item {
        at: portal,
        appearance: 1949,
        remove: false,
    };
    assert!(fight.fight.cues.contains(&open));
    assert!(fight.tick(319)?, "two minutes for the portal");
    assert!(!fight.tick(322)?);
    assert!(fight.moved.borrow().is_empty(), "nobody is sent away");
    Ok(())
}

#[test]
fn azerus_killed_in_the_last_moment_still_leaves_his_portal() -> Result<(), CarrierError> {
    let mut fight = enter(
        "azerus",
        &[
            ("rift_worm", 2_800),
            ("rift_scythe", 3_600),
            ("rift_brood", 3_000),
            ("war_golem", 4_300),
            ("azerus2", 7_500),
            ("azerus", 7_500),
        ],
    )?;
    for second in [0, 18, 60, 120, 180] {
        assert!(fight.tick(second)?);
    }
    assert!(fight.kill("azerus", 299));
    assert!(fight.tick(301)?, "the portal outlives the five minutes");
    let open = Cue::Item {
        at: local(tile(32783, 31167, 10)),
        appearance: 1949,
        remove: false,
    };
    assert!(fight.fight.cues.contains(&open));
    assert!(fight.actors("war_golem").is_empty());
    assert!(fight.tick(419)?);
    assert!(!fight.tick(422)?);
    Ok(())
}

#[test]
fn vlarkorths_shield_falls_to_the_remains_of_the_right_vocations() -> Result<(), CarrierError> {
    // grave_danger_count_vlarkorth.lua.
    const VOCATION: &str = "Only someone of the same vocation can use these remains.";
    const OPEN: &str = "The count is not protected by darkness right now.";
    let refused = |text| Some(ItemAnswer::Refused(Some(text)));
    let mut fight = enter(
        "count-vlarkorth",
        &[
            ("count_vlarkorth", 400_000),
            ("dark_knight", 9_000),
            ("dark_druid", 9_000),
            ("dark_sorcerer", 9_000),
            ("dark_paladin", 9_000),
            ("dark_merudri", 9_000),
            ("soulless_minion", 5_000),
        ],
    )?;
    assert!(fight.tick(1)?);
    assert_eq!(
        fight.offer((0, 1), 31203, "count_vlarkorth", 1)?,
        refused(OPEN)
    );
    assert_eq!(fight.offer((0, 2), 3031, "count_vlarkorth", 1)?, None);
    fight.hurt("count_vlarkorth", 60_000)?;
    assert!(fight.tick(2)?);
    assert!(fight.tick(3)?);
    // One Dark per player with a vocation; the third player has none.
    assert_eq!(fight.actors("dark_knight").len(), 1);
    assert_eq!(fight.actors("dark_druid").len(), 1);
    assert!(fight.said("Face your own darkness!"));
    let boss = fight.actors("count_vlarkorth")[0];
    fight.hurt("count_vlarkorth", 5_000)?;
    assert_eq!(health(&fight.runtime, boss), 340_000, "the shield blocks");
    assert_eq!(
        fight.offer((0, 3), 31205, "count_vlarkorth", 3)?,
        refused(VOCATION)
    );
    // Two uses wait for their items; a third finds no shield left to break.
    let claimed = Some(ItemAnswer::Claimed);
    assert_eq!(fight.offer((0, 4), 31203, "count_vlarkorth", 3)?, claimed);
    assert_eq!(fight.offer((1, 5), 31205, "count_vlarkorth", 3)?, claimed);
    assert_eq!(
        fight.offer((0, 6), 31203, "count_vlarkorth", 3)?,
        refused(OPEN)
    );
    let (first, second) = (fight.command(0, 4)?, fight.command(1, 5)?);
    assert!(fight.fight.settle_item(first, true));
    assert!(!fight.fight.settle_item(first, true), "one use runs once");
    assert!(fight.fight.settle_item(second, true));
    assert!(fight.tick(4)?);
    assert!(fight.said("The magic shield of protection is weakened!"));
    assert!(fight.said("The magic shield of protection breaks!"));
    fight.hurt("count_vlarkorth", 60_000)?;
    assert_eq!(health(&fight.runtime, boss), 280_000);
    assert!(fight.tick(5)?);
    assert!(fight.tick(6)?);
    assert_eq!(fight.actors("dark_knight").len(), 2, "the next shield");
    // An item that was not taken changes nothing, and the shield ends by itself.
    assert_eq!(fight.offer((0, 7), 31203, "count_vlarkorth", 7)?, claimed);
    let third = fight.command(0, 7)?;
    assert!(fight.fight.settle_item(third, false));
    assert!(fight.tick(125)?);
    assert!(!fight.said("The darkness fades and the shield dissolves!"));
    assert!(fight.tick(127)?);
    assert!(fight.said("The darkness fades and the shield dissolves!"));
    assert_eq!(
        fight.offer((0, 8), 31203, "count_vlarkorth", 127)?,
        refused(OPEN)
    );
    assert!(fight.kill("count_vlarkorth", 128));
    Ok(())
}

#[test]
fn soulless_minions_join_the_count_and_heal_him() -> Result<(), CarrierError> {
    let mut fight = enter(
        "count-vlarkorth",
        &[
            ("count_vlarkorth", 400_000),
            ("dark_knight", 9_000),
            ("dark_druid", 9_000),
            ("dark_sorcerer", 9_000),
            ("dark_paladin", 9_000),
            ("dark_merudri", 9_000),
            ("soulless_minion", 5_000),
        ],
    )?;
    let boss = fight.actors("count_vlarkorth")[0];
    let far = local(tile(33460, 31440, 13));
    let minion = spawn(&mut fight.runtime, &key("soulless_minion"), far)?;
    assert!(fight.tick(1)?);
    assert_eq!(fight.actors("soulless_minion"), [minion]);
    fight.hurt("count_vlarkorth", 1_000)?;
    assert!(fight.tick(3)?);
    assert_eq!(health(&fight.runtime, boss), 399_000, "too far away");
    walk(&mut fight.runtime, minion, local(tile(33457, 31434, 13)))?;
    assert!(fight.tick(5)?);
    let healed = health(&fight.runtime, boss) - 399_000;
    assert!((300..=545).contains(&healed), "{healed}");
    Ok(())
}

#[test]
fn guilt_wakes_the_corruptor_of_souls_for_half_a_minute() -> Result<(), CarrierError> {
    // actions_guilt.lua and creaturescripts_check_tile.lua.
    let mut fight = enter(
        "the-source-of-corruption",
        &[
            ("the_remorseless_corruptor", 100_000),
            ("the_corruptor_of_souls", 100_000),
            ("the_source_of_corruption", 500_000),
            ("zarcorix_of_yalahar", 16_000),
            ("stolen_soul", 15_000),
            ("soul_reaper", 15_000),
            ("dark_soul", 2_600),
        ],
    )?;
    assert!(fight.tick(1)?);
    let zarcorix = fight.actors("zarcorix_of_yalahar")[0];
    assert_eq!(fight.runtime.encounter_reflection(zarcorix), 100);
    let claimed = Some(ItemAnswer::Claimed);
    assert_eq!(
        fight.offer((0, 1), 25774, "the_remorseless_corruptor", 2)?,
        claimed
    );
    let command = fight.command(0, 1)?;
    assert!(fight.fight.settle_item(command, true));
    assert!(fight.tick(2)?);
    let boss = fight.actors("the_corruptor_of_souls")[0];
    fight.hurt("the_corruptor_of_souls", 30_000)?;
    // Another guilt starts the half minute again.
    assert_eq!(
        fight.offer((1, 2), 25774, "the_corruptor_of_souls", 20)?,
        claimed
    );
    let command = fight.command(1, 2)?;
    assert!(fight.fight.settle_item(command, true));
    assert!(fight.tick(20)?);
    assert!(fight.tick(49)?);
    assert_eq!(fight.actors("the_corruptor_of_souls"), [boss]);
    assert!(fight.tick(50)?);
    assert_eq!(fight.actors("the_remorseless_corruptor"), [boss]);
    assert_eq!(health(&fight.runtime, boss), 100_000);
    // Its wounds wait for the next guilt.
    fight.offer((0, 3), 25774, "the_remorseless_corruptor", 51)?;
    let command = fight.command(0, 3)?;
    assert!(fight.fight.settle_item(command, true));
    assert!(fight.tick(51)?);
    assert_eq!(health(&fight.runtime, boss), 70_000);
    assert!(!fight.kill("the_corruptor_of_souls", 52));
    assert!(fight.tick(52)?);
    assert_eq!(fight.actors("the_source_of_corruption").len(), 1);
    assert!(fight.kill("the_source_of_corruption", 53));
    Ok(())
}
