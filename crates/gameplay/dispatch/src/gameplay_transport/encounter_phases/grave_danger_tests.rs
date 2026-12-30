//! The four Grave Danger fights, driven through the real tick.
use super::super::stage::fixture::{Room, arena, at, damage, health, is, spawn, walk};
use super::*;

const BOSS: &str = "oteryn:creature.boss";
const OTHER: &str = "oteryn:creature.other_form";
const ADD: &str = "oteryn:creature.add";
const SECOND: u64 = 1_000_000;

struct Fight {
    runtime: ChannelRuntimeV1,
    party: Vec<(ExactActorRef, GameSessionId)>,
    boss: ExactActorRef,
    grave: Grave,
    room: Room,
    feedback: Feedback,
}

fn start(
    fight: serde_json::Value,
    boss_health: i64,
    players: &[MovementLocalPosition],
    boss_at: MovementLocalPosition,
) -> Result<Fight, CarrierError> {
    let plan: GraveDanger = serde_json::from_value(serde_json::json!({
        "exit": {"x": 90, "y": 90, "floor": -13},
        "limit_ms": 1_200_000,
        "after_kill_ms": 60_000,
        "fight": fight,
    }))
    .map_err(|_| CarrierError::PlanConflict)?;
    let (mut runtime, party) = arena(
        &[(BOSS, boss_health), (OTHER, 100_000), (ADD, 1_000)],
        players,
    )?;
    let boss = spawn(&mut runtime, BOSS, boss_at)?;
    let grave = Grave::bind(&mut runtime, &[boss], &party, &plan, 0)?;
    Ok(Fight {
        runtime,
        party,
        boss,
        grave,
        room: Room::default(),
        feedback: Vec::new(),
    })
}

impl Fight {
    fn tick(&mut self, now_us: u64) -> Result<bool, CarrierError> {
        self.room.run(|stage| {
            self.grave
                .advance(&mut self.runtime, stage, now_us, &mut self.feedback)
        })
    }

    fn hit(&mut self, amount: i64, tag: u32) -> Result<(), CarrierError> {
        damage(&mut self.runtime, self.boss, amount, tag)
    }

    fn wipe(&mut self) {
        let actors: Vec<_> = self.party.iter().map(|player| player.0).collect();
        *self.room.dead.borrow_mut() = actors;
    }
}

fn krule() -> serde_json::Value {
    serde_json::json!({"duke_krule": {"first_cycle_ms": 3000, "cycle_ms": 16000,
        "active_ms": 6000, "pulse_ms": 2000, "pulses": 3, "radius_squared": 10,
        "min_damage": 1100, "max_damage": 2000, "fire_look": 49, "water_look": 286}})
}

#[test]
fn krule_transforms_after_damage_and_releases_the_players() -> Result<(), CarrierError> {
    let mut fight = start(
        krule(),
        100_000,
        &[at(110, 110), at(111, 110)],
        at(115, 115),
    )?;
    assert!(fight.tick(SECOND)?);
    assert!(fight.tick(30 * SECOND)?);
    assert!(fight.grave.forms.is_empty(), "no forms before he is hit");
    fight.hit(10, 1)?;
    assert!(fight.tick(31 * SECOND)?);
    assert!(fight.tick(34 * SECOND)?);
    assert_eq!(fight.grave.forms.len(), 2);
    assert!(fight.grave.form_look(fight.party[0].0).is_some());
    assert!(fight.tick(40 * SECOND)?);
    assert!(
        fight.grave.forms.is_empty(),
        "the forms end after six seconds"
    );
    Ok(())
}

#[test]
fn krule_room_is_cleared_on_timeout_and_wipe_and_held_after_the_kill() -> Result<(), CarrierError> {
    let mut timeout = start(krule(), 100_000, &[at(110, 110)], at(115, 115))?;
    assert!(!timeout.tick(1_200 * SECOND)?);
    assert_eq!(timeout.room.ejected.borrow().len(), 1);
    assert!(!timeout.runtime.contains_live_creature(timeout.boss));

    let mut wiped = start(krule(), 100_000, &[at(110, 110)], at(115, 115))?;
    wiped.wipe();
    assert!(!wiped.tick(SECOND)?);
    assert!(!wiped.runtime.contains_live_creature(wiped.boss));

    let mut won = start(krule(), 100_000, &[at(110, 110)], at(115, 115))?;
    won.hit(100_000, 1)?;
    assert!(won.grave.projected_death(won.boss, SECOND));
    assert!(won.tick(2 * SECOND)?);
    assert!(!won.tick(61 * SECOND)?);
    assert_eq!(won.room.ejected.borrow().len(), 1);
    Ok(())
}

fn osam() -> serde_json::Value {
    serde_json::json!({"earl_osam": {"center": {"x": 115, "y": 115, "floor": -13},
        "channel_creature": OTHER, "sphere_creature": ADD,
        "spheres": [{"x": 113, "y": 115, "floor": -13}, {"x": 117, "y": 115, "floor": -13}],
        "threshold_percent": 15, "step_ms": 1000, "sphere_heal": 5000,
        "return_after_ms": 1000, "scatter_radius": 4}})
}

#[test]
fn osam_clears_the_centre_channels_at_the_threshold_and_returns_healed() -> Result<(), CarrierError>
{
    // The second player stands on the centre tile.
    let mut fight = start(osam(), 100_000, &[at(110, 110), at(115, 115)], at(120, 120))?;
    fight.hit(14_999, 1)?;
    assert!(fight.tick(SECOND)?);
    assert!(
        is(&fight.runtime, fight.boss, BOSS),
        "one short of the threshold"
    );
    fight.hit(1, 2)?;
    assert!(fight.tick(2 * SECOND)?);
    assert!(is(&fight.runtime, fight.boss, OTHER));
    assert_eq!(fight.grave.boss_at(&fight.runtime)?, at(115, 115));
    assert_eq!(
        fight.room.ejected.borrow().first().map(|ejected| ejected.1),
        Some(at(115, 117))
    );
    assert_eq!(fight.grave.adds.len(), 2);
    fight.hit(500, 3)?;
    assert_eq!(
        health(&fight.runtime, fight.boss),
        85_000,
        "immune while channeling"
    );
    let mut now = 3 * SECOND;
    for _ in 0..8 {
        assert!(fight.tick(now)?);
        now += SECOND;
    }
    assert!(is(&fight.runtime, fight.boss, BOSS));
    assert!(fight.grave.adds.is_empty());
    assert_eq!(
        health(&fight.runtime, fight.boss),
        95_000,
        "two spheres healed"
    );
    fight.hit(5, 4)?;
    assert_eq!(health(&fight.runtime, fight.boss), 94_995);
    Ok(())
}

#[test]
fn osam_wipe_removes_the_spheres_and_the_earl() -> Result<(), CarrierError> {
    let mut fight = start(osam(), 100_000, &[at(110, 110)], at(120, 120))?;
    fight.hit(20_000, 1)?;
    assert!(fight.tick(SECOND)?);
    let spheres: Vec<_> = fight.grave.adds.iter().map(|add| add.actor).collect();
    assert_eq!(spheres.len(), 2);
    fight.wipe();
    assert!(!fight.tick(2 * SECOND)?);
    assert!(!fight.runtime.contains_live_creature(fight.boss));
    assert!(
        spheres
            .iter()
            .all(|&add| !fight.runtime.contains_live_creature(add))
    );
    Ok(())
}

fn azaram() -> serde_json::Value {
    serde_json::json!({"lord_azaram": {"soul_creature": OTHER, "splinter_creature": ADD,
        "splinters": [{"x": 112, "y": 112, "floor": -13}, {"x": 118, "y": 112, "floor": -13}],
        "threshold_percent": 20, "soul_health_percent": 30, "absorbs": 2,
        "return_after_ms": 500}})
}

#[test]
fn azaram_soul_absorbs_the_splinters_and_the_lord_keeps_his_health() -> Result<(), CarrierError> {
    let mut fight = start(azaram(), 200_000, &[at(110, 110)], at(115, 115))?;
    fight.hit(39_999, 1)?;
    assert!(fight.tick(SECOND)?);
    assert!(is(&fight.runtime, fight.boss, BOSS));
    fight.hit(1, 2)?;
    assert!(fight.tick(2 * SECOND)?);
    assert!(is(&fight.runtime, fight.boss, OTHER));
    assert_eq!(health(&fight.runtime, fight.boss), 30_000);
    fight.hit(500, 3)?;
    assert_eq!(
        health(&fight.runtime, fight.boss),
        30_000,
        "the soul is immune"
    );
    let adds: Vec<_> = fight
        .grave
        .adds
        .iter()
        .map(|add| (add.actor, add.at))
        .collect();
    for (tag, &(add, _)) in (10..).zip(&adds) {
        damage(&mut fight.runtime, add, 1_000, tag)?;
    }
    assert!(fight.tick(3 * SECOND)?);
    assert_eq!(fight.grave.splinters.len(), 2);
    for (index, &(_, spot)) in adds.iter().enumerate() {
        walk(&mut fight.runtime, fight.boss, spot)?;
        assert!(fight.tick((4 + u64::try_from(index).unwrap_or(0)) * SECOND)?);
    }
    assert!(fight.tick(7 * SECOND)?);
    assert!(is(&fight.runtime, fight.boss, BOSS));
    assert_eq!(health(&fight.runtime, fight.boss), 160_000);
    assert!(fight.grave.splinters.is_empty());
    Ok(())
}

#[test]
fn azaram_timeout_removes_the_splinters() -> Result<(), CarrierError> {
    let mut fight = start(azaram(), 200_000, &[at(110, 110)], at(115, 115))?;
    fight.hit(40_000, 1)?;
    assert!(fight.tick(SECOND)?);
    let adds: Vec<_> = fight.grave.adds.iter().map(|add| add.actor).collect();
    assert!(!fight.tick(1_200 * SECOND)?);
    assert!(!fight.runtime.contains_live_creature(fight.boss));
    assert!(
        adds.iter()
            .all(|&add| !fight.runtime.contains_live_creature(add))
    );
    assert_eq!(fight.room.ejected.borrow().len(), 1);
    Ok(())
}

const MIRRORS: [u16; 4] = [31474, 31475, 31476, 31477];

fn scarlett() -> serde_json::Value {
    serde_json::json!({"scarlett_etzel": {
        "armor": {"x": 120, "y": 101, "floor": -13}, "armor_item": 31482,
        "armor_cooldown_ms": 20000, "window_ms": 2000, "shuffle_after_ms": 10000,
        "squares_min": {"x": 110, "y": 110, "floor": -13}, "square_size": 4, "squares": 3,
        "mirrors": MIRRORS, "reduction_percent": 99, "lock_ms": 4000,
        "burst_health_percent": 25, "blast_damage": 7500}})
}

/// Arm the chestplate and set the first square's mirrors, `turn` steps off.
fn solve(fight: &mut Fight, now_us: u64, turn: usize) {
    let corners = [(110, 110), (114, 110), (114, 114), (110, 114)];
    for (index, corner) in corners.into_iter().enumerate() {
        fight
            .room
            .mirrors
            .borrow_mut()
            .insert(corner, MIRRORS[(index + turn) % 4]);
    }
    assert!(fight.grave.use_relic(
        fight.party[0],
        Position {
            x: 120,
            y: 101,
            floor: -13
        },
        31482,
        now_us,
        &mut fight.feedback,
    ));
}

#[test]
fn scarlett_takes_full_damage_and_the_burst_only_while_locked() -> Result<(), CarrierError> {
    let mut fight = start(scarlett(), 30_000, &[at(112, 113)], at(112, 112))?;
    fight.hit(1_000, 1)?;
    assert_eq!(health(&fight.runtime, fight.boss), 29_990, "99 % reduced");
    solve(&mut fight, SECOND, 1);
    assert!(fight.tick(2 * SECOND)?);
    assert!(fight.grave.scarlett.locked_until.is_none(), "wrong mirrors");
    solve(&mut fight, 30 * SECOND, 0);
    assert!(fight.tick(31 * SECOND)?);
    assert!(fight.grave.scarlett.locked_until.is_some());
    fight.hit(1_000, 2)?;
    assert_eq!(health(&fight.runtime, fight.boss), 28_990);
    assert!(fight.tick(32 * SECOND)?);
    assert_eq!(
        health(&fight.runtime, fight.boss),
        21_490,
        "a quarter of her health"
    );
    assert_eq!(
        fight.grave.hits.len(),
        2,
        "two blasts on the player beside her"
    );
    fight.hit(1_000, 3)?;
    assert_eq!(health(&fight.runtime, fight.boss), 21_480, "reduced again");
    Ok(())
}

#[test]
fn scarlett_lock_and_chestplate_expire_at_their_deadlines() -> Result<(), CarrierError> {
    let mut fight = start(scarlett(), 30_000, &[at(112, 113)], at(112, 112))?;
    solve(&mut fight, SECOND, 0);
    assert!(fight.tick(SECOND)?);
    assert!(fight.tick(5 * SECOND - 1)?);
    assert_eq!(fight.runtime.encounter_damage_rule(fight.boss), Some(FREE));
    assert!(fight.tick(5 * SECOND)?);
    assert_eq!(
        fight.runtime.encounter_damage_rule(fight.boss),
        Some(EncounterDamageRule::Reduction { percent: 99 })
    );
    solve(&mut fight, 21 * SECOND - 1, 0);
    assert!(fight.tick(21 * SECOND - 1)?);
    assert!(fight.grave.scarlett.locked_until.is_none());
    solve(&mut fight, 21 * SECOND, 0);
    assert!(fight.tick(21 * SECOND)?);
    assert_eq!(fight.grave.scarlett.locked_until, Some(25 * SECOND));
    Ok(())
}

#[test]
fn scarlett_relics_answer_only_participants_and_a_wipe_clears_the_room() -> Result<(), CarrierError>
{
    let mut fight = start(scarlett(), 30_000, &[at(112, 113)], at(112, 112))?;
    let stranger = (fight.boss, fight.party[0].1);
    assert!(!fight.grave.use_relic(
        stranger,
        Position {
            x: 120,
            y: 101,
            floor: -13
        },
        31482,
        SECOND,
        &mut fight.feedback,
    ));
    assert!(fight.grave.use_relic(
        fight.party[0],
        Position {
            x: 114,
            y: 110,
            floor: -13
        },
        MIRRORS[3],
        SECOND,
        &mut fight.feedback,
    ));
    assert!(fight.grave.cues.contains(&Cue::Mirror {
        at: Position {
            x: 114,
            y: 110,
            floor: -13
        },
        ids: MIRRORS,
        appearance: MIRRORS[0],
    }));
    fight.wipe();
    assert!(!fight.tick(2 * SECOND)?);
    assert!(!fight.runtime.contains_live_creature(fight.boss));
    Ok(())
}

/// Each fight inside its special state.
fn in_special_state(kind: usize) -> Result<Fight, CarrierError> {
    let mut fight = match kind {
        0 => start(osam(), 100_000, &[at(110, 110)], at(120, 120))?,
        1 => start(azaram(), 200_000, &[at(110, 110)], at(115, 115))?,
        _ => start(scarlett(), 30_000, &[at(112, 113)], at(112, 112))?,
    };
    match kind {
        0 => fight.hit(20_000, 1)?,
        1 => fight.hit(40_000, 1)?,
        _ => solve(&mut fight, SECOND, 0),
    }
    assert!(fight.tick(2 * SECOND)?);
    assert!(fight.grave.away || fight.grave.scarlett.locked_until.is_some());
    Ok(fight)
}

#[test]
fn every_special_state_is_cleaned_up_on_wipe_timeout_and_win() -> Result<(), CarrierError> {
    for kind in 0..3 {
        let mut wiped = in_special_state(kind)?;
        let mut timed_out = in_special_state(kind)?;
        let mut won = in_special_state(kind)?;
        wiped.wipe();
        for (fight, now) in [(&mut wiped, 3 * SECOND), (&mut timed_out, 1_200 * SECOND)] {
            let adds: Vec<_> = fight.grave.adds.iter().map(|add| add.actor).collect();
            assert!(!fight.tick(now)?);
            assert!(!fight.runtime.contains_live_creature(fight.boss));
            assert!(
                adds.iter()
                    .all(|&add| !fight.runtime.contains_live_creature(add))
            );
        }
        assert_eq!(timed_out.room.ejected.borrow().len(), 1);
        let adds: Vec<_> = won.grave.adds.iter().map(|add| add.actor).collect();
        assert!(won.grave.projected_death(won.boss, 3 * SECOND));
        assert!(won.tick(4 * SECOND)?);
        assert!(
            adds.iter()
                .all(|&add| !won.runtime.contains_live_creature(add))
        );
        assert!(!won.tick(64 * SECOND)?);
        assert_eq!(won.room.ejected.borrow().len(), 1);
    }
    Ok(())
}

#[test]
fn elemental_pulses_hit_only_the_other_form_in_range() {
    let players = [(0, 0, true), (3, 1, false), (1, 1, true), (4, 0, false)];
    let pairs = opposed_pairs(&players, 10);
    assert!(pairs.contains(&(0, 1)) && pairs.contains(&(1, 0)));
    assert!(!pairs.contains(&(0, 2)), "same form");
    assert!(!pairs.contains(&(0, 3)), "out of range");
}

#[test]
fn scarlett_live_armor_window_and_thirty_second_reuse() -> Result<(), CarrierError> {
    use oteryn_gameplay_quests::quest::world_callbacks::{EncounterPhase, load};
    let plan = load()
        .map_err(|_| CarrierError::PlanConflict)?
        .into_iter()
        .find(|row| row.key.ends_with("grave-scarlett-lever"))
        .and_then(|row| row.effects.encounter.clone())
        .and_then(|room| room.phase);
    let Some(EncounterPhase::GraveDanger(plan)) = plan else {
        return Err(CarrierError::PlanConflict);
    };
    let mut config = serde_json::to_value(plan.fight).map_err(|_| CarrierError::PlanConflict)?;
    let live = &mut config["scarlett_etzel"];
    let fixture = scarlett();
    for field in ["armor", "squares_min"] {
        live[field] = fixture["scarlett_etzel"][field].clone();
    }
    assert_eq!(live["window_ms"], 8000);
    let mut fight = start(config, 30_000, &[at(112, 113)], at(112, 112))?;
    solve(&mut fight, SECOND, 0);
    assert!(fight.tick(3 * SECOND)?);
    assert_eq!(fight.grave.scarlett.locked_until, Some(9 * SECOND));
    assert!(fight.tick(9 * SECOND)?);
    solve(&mut fight, 31 * SECOND - 1, 0);
    assert!(fight.tick(31 * SECOND - 1)?);
    assert!(fight.grave.scarlett.locked_until.is_none());
    solve(&mut fight, 31 * SECOND, 0);
    assert!(fight.tick(31 * SECOND)?);
    assert_eq!(fight.grave.scarlett.locked_until, Some(39 * SECOND));
    Ok(())
}
