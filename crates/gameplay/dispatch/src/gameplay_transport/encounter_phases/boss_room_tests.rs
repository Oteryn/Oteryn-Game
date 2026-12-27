//! The general boss lever fight, driven through the real tick.
use super::super::stage::fixture::{Room, arena, at, damage, health, is, spawn, walk};
use super::*;
use serde_json::{Value, json};

#[path = "boss_room_gap_tests.rs"]
mod gaps;
#[path = "boss_room_link_tests.rs"]
mod links;

const BOSS: &str = "oteryn:creature.boss";
const FORM: &str = "oteryn:creature.other_form";
const ADD: &str = "oteryn:creature.add";
const SECOND: u64 = 1_000_000;

struct Fight {
    runtime: ChannelRuntimeV1,
    party: Vec<(ExactActorRef, GameSessionId)>,
    boss: ExactActorRef,
    fight: RoomFight,
    room: Room,
    feedback: Feedback,
}

fn spot(x: u16, y: u16) -> Value {
    json!({"x": x, "y": y, "floor": -13})
}

/// A room of 100..=130 with the boss on (115, 115) and two players.
fn start(rules: Value, extra: Value) -> Result<Fight, CarrierError> {
    let broken = |_| CarrierError::PlanConflict;
    let mut plan = json!({"exit": spot(90, 90), "limit_ms": 1_200_000, "after_kill_ms": 60_000,
        "cooldown_s": 72_000, "fight": {"boss_key": "oteryn:boss.boss", "boss": BOSS,
        "win": [{"creature": BOSS}], "rules": rules}});
    if let (Some(plan), Some(extra)) = (plan.as_object_mut(), extra.as_object()) {
        for (key, value) in extra {
            match (
                plan.get_mut(key).and_then(Value::as_object_mut),
                value.as_object(),
            ) {
                (Some(inner), Some(more)) => {
                    inner.extend(more.iter().map(|(k, v)| (k.clone(), v.clone())));
                }
                _ => {
                    plan.insert(key.clone(), value.clone());
                }
            }
        }
    }
    let encounter: Encounter = serde_json::from_value(json!({"minimum_level": 0, "players": [],
        "monsters": [{"creature": BOSS, "position": spot(115, 115)}],
        "room_min": spot(100, 100), "room_max": spot(130, 130),
        "phase": {"boss_room": plan}}))
    .map_err(broken)?;
    let Some(EncounterPhase::BossRoom(plan)) = &encounter.phase else {
        return Err(CarrierError::PlanConflict);
    };
    let (mut runtime, party) = arena(
        &[(BOSS, 100_000), (FORM, 50_000), (ADD, 1_000)],
        &[at(110, 110), at(120, 120)],
    )?;
    let boss = spawn(&mut runtime, BOSS, at(115, 115))?;
    let fight = RoomFight::bind(&mut runtime, &encounter, plan, (&[boss], &party), 0)?;
    Ok(Fight {
        runtime,
        party,
        boss,
        fight,
        room: Room::default(),
        feedback: Vec::new(),
    })
}

impl Fight {
    fn tick(&mut self, now_us: u64) -> Result<bool, CarrierError> {
        self.room.run(|stage| {
            self.fight
                .advance(&mut self.runtime, stage, now_us, &mut self.feedback)
        })
    }

    fn count(&self, creature: &str) -> usize {
        self.fight.actors(creature).len()
    }

    fn kill(&mut self, creature: &str, now_us: u64) -> bool {
        let Some(actor) = self.fight.actors(creature).first().copied() else {
            return false;
        };
        let at = self
            .runtime
            .companion_snapshot(actor)
            .map_or(at(115, 115), |snapshot| snapshot.position);
        let _ = self.runtime.remove_encounter_actor(actor);
        self.fight.projected_death(actor, at, now_us)
    }
}

fn wave(creature: &str, count: u16) -> Value {
    json!({"spawn": {"creature": creature, "count": count,
        "at": {"area": {"min": spot(101, 101), "max": spot(108, 108)}}}})
}

#[test]
fn waves_come_on_time_and_end_with_the_fight() -> Result<(), CarrierError> {
    // Two waves of three every 20 seconds, never more than four alive.
    let mut spawn = wave(ADD, 3);
    spawn["spawn"]["at_most"] = json!(4);
    let mut fight = start(
        json!([{"when": "start", "delay_ms": 20_000, "every_ms": 20_000, "times": 2,
            "actions": [spawn]}]),
        json!({}),
    )?;
    assert!(fight.tick(SECOND)?);
    assert_eq!(fight.count(ADD), 0);
    assert!(fight.tick(21 * SECOND)?);
    assert_eq!(fight.count(ADD), 3);
    assert!(fight.tick(41 * SECOND)?);
    assert_eq!(fight.count(ADD), 4);
    assert!(!fight.kill(ADD, 42 * SECOND), "an add wins nothing");
    assert!(fight.tick(80 * SECOND)?);
    assert_eq!(fight.count(ADD), 3, "only two waves");
    Ok(())
}

#[test]
fn a_form_keeps_resets_or_returns_its_health() -> Result<(), CarrierError> {
    let mut fight = start(
        json!([
            {"when": {"below": {"creature": BOSS, "percent": 60}},
                "actions": [{"become": {"from": BOSS, "to": FORM}}]},
            {"when": {"below": {"creature": FORM, "percent": 50}},
                "actions": [{"become": {"from": FORM, "to": BOSS, "health": "saved"}}]},
            {"when": {"below": {"creature": BOSS, "percent": 30}},
                "actions": [{"become": {"from": BOSS, "to": FORM, "health": "keep"}}]}
        ]),
        json!({}),
    )?;
    let boss = fight.boss;
    assert!(fight.tick(SECOND)?);
    assert!(is(&fight.runtime, boss, BOSS));
    damage(&mut fight.runtime, boss, 45_000, 1)?;
    assert!(fight.tick(2 * SECOND)?);
    assert!(is(&fight.runtime, boss, FORM));
    assert_eq!(
        health(&fight.runtime, boss),
        50_000,
        "the new form is fresh"
    );
    damage(&mut fight.runtime, boss, 30_000, 2)?;
    assert!(fight.tick(3 * SECOND)?);
    assert!(is(&fight.runtime, boss, BOSS));
    assert_eq!(health(&fight.runtime, boss), 55_000);
    damage(&mut fight.runtime, boss, 30_000, 3)?;
    assert!(fight.tick(4 * SECOND)?);
    assert!(is(&fight.runtime, boss, FORM));
    assert_eq!(health(&fight.runtime, boss), 25_000);
    Ok(())
}

#[test]
fn lost_health_counts_steps_and_a_guard_returns_after_a_heal() -> Result<(), CarrierError> {
    let mut fight = start(
        json!([{"when": {"lost": {"creature": BOSS, "percent": 15}}, "actions": [
            {"guard": {"creature": BOSS, "percent": 100}}, wave(ADD, 1)]},
            {"when": {"death": {"creature": ADD}}, "actions": [
                {"lower": {"creature": BOSS, "amount": [7000, 7000]}}]}]),
        json!({}),
    )?;
    let boss = fight.boss;
    assert!(fight.tick(SECOND)?);
    damage(&mut fight.runtime, boss, 14_000, 1)?;
    assert!(fight.tick(2 * SECOND)?);
    assert_eq!(fight.count(ADD), 0);
    damage(&mut fight.runtime, boss, 1_000, 2)?;
    assert!(fight.tick(3 * SECOND)?);
    assert_eq!(fight.count(ADD), 1);
    damage(&mut fight.runtime, boss, 10_000, 3)?;
    assert_eq!(health(&fight.runtime, boss), 85_000, "he is immune");
    fight.kill(ADD, 4 * SECOND);
    assert!(fight.tick(5 * SECOND)?);
    assert_eq!(health(&fight.runtime, boss), 78_000, "the fight's own cut");
    damage(&mut fight.runtime, boss, 10_000, 4)?;
    assert_eq!(health(&fight.runtime, boss), 78_000, "still immune");
    Ok(())
}

#[test]
fn a_heal_of_the_fight_to_full_health_counts_as_back_at_full_health() -> Result<(), CarrierError> {
    let mut fight = start(
        json!([{"when": {"full": {"creature": BOSS}}, "actions": [wave(FORM, 1)]},
            {"when": {"death": {"creature": ADD}}, "actions": [
                {"heal": {"creature": BOSS, "amount": [6000, 6000]}}, wave(ADD, 1)]},
            {"when": {"lost": {"creature": BOSS, "percent": 10}}, "actions": [wave(ADD, 1)]}]),
        json!({}),
    )?;
    let boss = fight.boss;
    assert!(fight.tick(SECOND)?);
    damage(&mut fight.runtime, boss, 10_000, 1)?;
    assert!(fight.tick(2 * SECOND)?);
    assert_eq!(fight.count(ADD), 1);
    fight.kill(ADD, 3 * SECOND);
    assert!(fight.tick(3 * SECOND)?);
    assert!(fight.tick(4 * SECOND)?);
    assert_eq!(health(&fight.runtime, boss), 96_000);
    assert_eq!(fight.count(FORM), 0, "not full yet");
    fight.kill(ADD, 5 * SECOND);
    assert!(fight.tick(5 * SECOND)?);
    assert!(fight.tick(6 * SECOND)?);
    assert_eq!(health(&fight.runtime, boss), 100_000);
    assert_eq!(fight.count(FORM), 1);
    assert!(fight.tick(7 * SECOND)?);
    assert_eq!(fight.count(FORM), 1, "once for one heal");
    Ok(())
}

#[test]
fn a_linked_death_opens_the_next_form_and_only_the_last_one_wins() -> Result<(), CarrierError> {
    let mut fight = start(
        json!([{"when": {"death": {"creature": BOSS}}, "delay_ms": 1000, "actions": [
            {"spawn": {"creature": FORM, "at": "here"}}]}]),
        json!({"fight": {"win": [{"creature": FORM}],
            "portal": {"at": spot(112, 112), "to": spot(120, 101), "item": 1949}}}),
    )?;
    assert!(fight.tick(SECOND)?);
    assert!(!fight.kill(BOSS, 2 * SECOND));
    assert!(fight.tick(2 * SECOND)?);
    assert_eq!(fight.count(FORM), 0);
    assert!(fight.tick(3 * SECOND)?);
    assert_eq!(fight.count(FORM), 1);
    let form = fight.fight.actors(FORM)[0];
    assert!(fight.fight.is_terminal(form));
    assert!(fight.fight.victors(&fight.runtime)?.is_none());
    assert!(fight.kill(FORM, 4 * SECOND));
    assert!(fight.fight.is_terminal(form), "the kill still settles");
    assert_eq!(
        fight.fight.victors(&fight.runtime)?.map(<[_]>::len),
        Some(2)
    );
    assert!(fight.tick(5 * SECOND)?);
    assert!(fight.fight.cues.contains(&Cue::Item {
        at: at(112, 112),
        appearance: 1949,
        remove: false
    }));
    let first = fight.party[0].0;
    super::super::stage::fixture::walk_player(&mut fight.runtime, first, at(112, 112))?;
    assert!(fight.tick(6 * SECOND)?);
    assert_eq!(*fight.room.ejected.borrow(), vec![(first, at(120, 101))]);
    // Sixty seconds after the kill the rest leaves too.
    assert!(!fight.tick(64 * SECOND)?);
    assert!(
        fight
            .room
            .ejected
            .borrow()
            .contains(&(fight.party[1].0, at(90, 90)))
    );
    assert!(matches!(
        fight.fight.cues.last(),
        Some(Cue::Item { remove: true, .. })
    ));
    Ok(())
}

#[test]
fn every_end_frees_the_room() -> Result<(), CarrierError> {
    let rules = json!([{"when": "start", "actions": [
        wave(ADD, 2), {"swap": {"at": [spot(105, 105)], "from": 8911, "to": 8912}}]}]);
    // The time limit.
    let mut late = start(rules.clone(), json!({}))?;
    late.room.mirrors.borrow_mut().insert((105, 105), 8911);
    assert!(late.tick(SECOND)?);
    assert_eq!(late.count(ADD), 2);
    let adds = late.fight.actors(ADD);
    assert!(!late.tick(1_200 * SECOND)?);
    assert_eq!(late.room.ejected.borrow().len(), 2);
    assert!(!late.runtime.contains_live_creature(late.boss));
    assert!(
        adds.iter()
            .all(|add| !late.runtime.contains_live_creature(*add))
    );
    assert_eq!(
        late.fight.cues.last(),
        Some(&Cue::Mirror {
            at: super::super::stage::fixture::spot(105, 105),
            ids: [8912; 4],
            appearance: 8911
        }),
        "the object turns back"
    );
    // Everybody dead, logged out or gone.
    let mut wiped = start(rules.clone(), json!({}))?;
    assert!(wiped.tick(SECOND)?);
    *wiped.room.dead.borrow_mut() = wiped.party.iter().map(|player| player.0).collect();
    assert!(!wiped.tick(2 * SECOND)?);
    assert!(!wiped.runtime.contains_live_creature(wiped.boss));
    // One of two left: the fight goes on.
    let mut half = start(rules, json!({}))?;
    half.room.dead.borrow_mut().push(half.party[0].0);
    assert!(half.tick(SECOND)?);
    // The boss vanished without a kill and nothing is left to come.
    let mut lost = start(
        json!([]),
        json!({"fight": {"win": [{"creature": BOSS, "deaths": 2}]}}),
    )?;
    lost.runtime.remove_encounter_actor(lost.boss)?;
    assert!(lost.tick(SECOND)?);
    assert!(lost.tick(2 * SECOND)?);
    assert!(!lost.tick(40 * SECOND)?);
    Ok(())
}

#[test]
fn used_levers_answer_once_and_the_last_one_moves_the_boss() -> Result<(), CarrierError> {
    // creaturescripts/actions of the Shatterer: four levers, then the boss is free.
    let levers = [
        spot(101, 101),
        spot(102, 101),
        spot(103, 101),
        spot(104, 101),
    ];
    let mut fight = start(
        json!([{"when": {"used": {"positions": levers, "item": 8911}},
            "actions": [{"relocate": {"creature": BOSS, "to": spot(109, 115)}}]}]),
        json!({}),
    )?;
    let player = fight.party[0];
    let lever = |x| Position {
        x,
        y: 101,
        floor: -13,
    };
    assert!(!fight.fight.use_object(player, lever(101), 1));
    for x in 101..=103 {
        assert!(fight.fight.use_object(player, lever(x), 8911));
    }
    assert!(
        !fight.fight.use_object(player, lever(101), 8911),
        "already used"
    );
    assert!(fight.tick(SECOND)?);
    assert_eq!(fight.fight.members[0].at, at(115, 115));
    assert!(fight.fight.use_object(player, lever(104), 8911));
    assert!(fight.tick(2 * SECOND)?);
    assert_eq!(fight.fight.members[0].at, at(109, 115));
    Ok(())
}

#[test]
fn a_strike_hits_the_players_beside_the_place_only() -> Result<(), CarrierError> {
    let mut fight = start(
        json!([{"when": "start", "actions": [{"strike": {"at": {"spots": [spot(111, 111)]},
            "radius": 1, "kind": "energy", "amount": [200, 600]}}]}]),
        json!({}),
    )?;
    assert!(fight.tick(SECOND)?);
    let [hit] = fight.fight.hits.as_slice() else {
        return Err(CarrierError::PlanConflict);
    };
    assert_eq!(hit.actor, fight.party[0].0);
    assert!((200..=600).contains(&hit.amount));
    Ok(())
}

#[test]
fn a_kill_charge_names_the_damagers_of_the_last_boss_only() -> Result<(), CarrierError> {
    let mut fight = start(json!([]), json!({"charge": "kill", "cooldown_s": 158_400}))?;
    let session = fight.party[1].1;
    let share = RewardDamageShare {
        character: crate::foundation::CharacterId::decode(&[
            1, 1, 1, 1, 1, 1, 0x70, 1, 0x80, 1, 1, 1, 1, 1, 1, 1,
        ])
        .map_err(|_| CarrierError::PlanConflict)?,
        total: 10,
        summon: 0,
        lease_generation: None,
        session: Some(session),
        last_damage_at_ms: None,
    };
    let boss = fight.boss;
    assert!(
        fight
            .fight
            .kill_charges(boss, std::slice::from_ref(&share), &[])
            .is_empty(),
        "he lives"
    );
    assert!(fight.kill(BOSS, SECOND));
    let owed = fight.fight.kill_charges(boss, &[share], &[]);
    let registry = Registry::default();
    for charge in owed {
        assert_eq!(
            (charge.boss, charge.cooldown_s),
            ("oteryn:boss.boss", 158_400)
        );
        registry.keep_kill_charge(charge);
    }
    assert!(registry.kill_charges_of(fight.party[0].1).is_empty());
    let owed = registry.kill_charges_of(session);
    assert_eq!(owed.len(), 1);
    assert_eq!(
        registry.kill_charges_of(session),
        owed,
        "a settlement that is cancelled leaves the charge"
    );
    assert_eq!(registry.kill_debtors(16), [session]);
    assert_eq!(registry.open_debts(), 1);
    let death = boss.actor_local_generation();
    assert_eq!(registry.kill_charges_of_death(death), owed);
    assert!(registry.kill_charges_of_death(death + 1).is_empty());
    registry.settle_kill_charge(&owed[0]);
    assert!(registry.kill_charges_of(session).is_empty(), "exactly once");
    assert!(registry.kill_debtors(16).is_empty());
    Ok(())
}

#[test]
fn a_condition_follows_the_place_and_the_deaths() -> Result<(), CarrierError> {
    let mut fight = start(
        json!([{"when": "start", "every_ms": 1000, "only_if": [
            {"within": {"creature": BOSS, "min": spot(100, 100), "max": spot(112, 130)}},
            {"deaths": {"creature": ADD, "min": 0, "max": 0}}], "actions": [wave(ADD, 1)]}]),
        json!({}),
    )?;
    assert!(fight.tick(SECOND)?);
    assert_eq!(fight.count(ADD), 0, "he stands in the other half");
    let boss = fight.boss;
    walk(&mut fight.runtime, boss, at(112, 115))?;
    assert!(fight.tick(3 * SECOND)?);
    assert_eq!(fight.count(ADD), 1);
    fight.kill(ADD, 4 * SECOND);
    assert!(fight.tick(5 * SECOND)?);
    assert_eq!(fight.count(ADD), 0);
    Ok(())
}

#[test]
fn a_cleared_brood_and_a_points_mark_each_answer_in_time() -> Result<(), CarrierError> {
    let mut fight = start(
        json!([
            {"when": {"below_points": {"creature": BOSS, "health": 25_000}}, "actions": [
                wave(ADD, 2), {"place": {"at": [spot(103, 103)], "item": 5542}}]},
            {"when": {"cleared": {"creatures": [ADD]}}, "actions": [
                {"take": {"at": [spot(103, 103)], "item": 5542}},
                {"tell": {"text": "The brood retreats."}}]}]),
        json!({}),
    )?;
    let boss = fight.boss;
    damage(&mut fight.runtime, boss, 74_999, 1)?;
    assert!(fight.tick(SECOND)?);
    assert_eq!(fight.count(ADD), 0);
    damage(&mut fight.runtime, boss, 1, 2)?;
    assert!(fight.tick(2 * SECOND)?);
    assert_eq!(fight.count(ADD), 2);
    fight.kill(ADD, 3 * SECOND);
    assert!(fight.tick(3 * SECOND)?);
    assert!(fight.tick(4 * SECOND)?);
    assert!(fight.feedback.is_empty(), "one is left");
    fight.kill(ADD, 5 * SECOND);
    assert!(fight.tick(5 * SECOND)?);
    assert!(fight.tick(6 * SECOND)?);
    assert_eq!(fight.feedback.len(), 2, "both players read it once");
    assert!(fight.fight.placed.is_empty());
    Ok(())
}

#[test]
fn a_creature_of_the_server_scripts_joins_only_when_the_row_expects_it() -> Result<(), CarrierError>
{
    // heart_of_destruction: the Anomaly leaves for its charged form without dying.
    let mut fight = start(json!([]), json!({"fight": {"native": [FORM]}}))?;
    assert!(fight.tick(SECOND)?);
    let boss = fight.boss;
    fight.runtime.remove_encounter_actor(boss)?;
    let form = spawn(&mut fight.runtime, FORM, at(114, 114))?;
    let other = spawn(&mut fight.runtime, ADD, at(113, 113))?;
    fight
        .fight
        .adopt(&fight.runtime, |_| true, Some(boss), &[form, other]);
    assert!(fight.tick(2 * SECOND)?);
    assert_eq!((fight.count(FORM), fight.count(ADD)), (1, 0));
    assert!(fight.fight.victors(&fight.runtime)?.is_none(), "no death");
    assert!(!fight.tick(1_200 * SECOND)?);
    assert!(!fight.runtime.contains_live_creature(form));
    Ok(())
}

#[test]
fn a_form_that_fits_the_half_of_the_room_follows_its_boss() -> Result<(), CarrierError> {
    // creaturescripts_izcandar.lua: the side of the room names the next form, and the
    // health points stay.
    let mut fight = start(
        json!([{"when": {"appears": {"creatures": [BOSS]}}, "delay_ms": 10_000,
            "every_ms": 2_000, "only_if": [
            {"within": {"creature": BOSS, "min": spot(100, 100), "max": spot(116, 130)}}],
            "actions": [{"become": {"from": BOSS, "to": FORM, "health": "keep"}}]},
            {"when": "start", "every_ms": 2_000, "only_if": [
            {"within": {"creature": FORM, "min": spot(117, 100), "max": spot(130, 130)}}],
            "actions": [{"become": {"from": FORM, "to": BOSS, "health": "keep"}}]}]),
        json!({"fight": {"win": [{"creature": BOSS, "forms": [FORM]}]}}),
    )?;
    let boss = fight.boss;
    assert!(fight.tick(SECOND)?);
    damage(&mut fight.runtime, boss, 60_000, 1)?;
    assert!(fight.tick(2 * SECOND)?);
    assert!(is(&fight.runtime, boss, BOSS), "not before ten seconds");
    assert!(fight.tick(13 * SECOND)?);
    assert!(is(&fight.runtime, boss, FORM));
    assert_eq!(health(&fight.runtime, boss), 40_000);
    walk(&mut fight.runtime, boss, at(116, 115))?;
    assert!(fight.tick(16 * SECOND)?);
    assert!(is(&fight.runtime, boss, FORM), "still his half");
    assert!(fight.fight.is_terminal(boss));
    assert!(fight.kill(FORM, 17 * SECOND), "either form may fall");
    Ok(())
}

#[test]
fn a_tile_object_starts_a_rule_and_a_mark_ends_in_time() -> Result<(), CarrierError> {
    // movements_corrupted_nature.lua, item 28951.
    let mut fight = start(
        json!([{"when": {"step": {"creature": BOSS, "item": 28951}}, "actions": [
                {"mark": {"mark": "fed", "for_ms": 5_000}}]},
            {"when": "start", "every_ms": 1_000,
                "only_if": [{"marked": {"mark": "fed", "on": true}}],
                "actions": [{"tell": {"text": "fed"}}]},
            {"when": "start", "delay_ms": 1, "actions": [
                {"carry": {"moves": [{"min": spot(100, 100), "max": spot(130, 130),
                    "to": spot(125, 125), "item": 23728}]}}]}]),
        json!({}),
    )?;
    fight.room.mirrors.borrow_mut().insert((114, 115), 28951);
    fight.room.mirrors.borrow_mut().insert((110, 110), 23728);
    let boss = fight.boss;
    assert!(fight.tick(SECOND)?);
    assert!(fight.feedback.is_empty());
    walk(&mut fight.runtime, boss, at(114, 115))?;
    assert!(fight.tick(2 * SECOND)?);
    assert_eq!(
        *fight.room.ejected.borrow(),
        vec![(fight.party[0].0, at(125, 125))],
        "only the player on the vortex"
    );
    assert!(fight.tick(3 * SECOND)?);
    assert_eq!(fight.feedback.len(), 2);
    assert!(fight.tick(8 * SECOND)?);
    assert_eq!(fight.feedback.len(), 2, "the mark is over");
    Ok(())
}

#[test]
fn a_brother_who_falls_behind_is_seen() -> Result<(), CarrierError> {
    // creaturescripts_sirs.lua: more than 15 points between the two health bars.
    let mut fight = start(
        json!([{"when": "start", "actions": [{"spawn": {"creature": FORM,
                "at": {"spots": [spot(105, 105)]}}}]},
            {"when": "start", "delay_ms": 2_000, "every_ms": 1_000, "times": 2, "only_if": [
                {"behind": {"creature": BOSS, "other": FORM, "points": 15}}],
                "actions": [{"heal": {"creature": BOSS, "amount": [18_000, 18_000]}}]},
            {"when": {"full": {"creature": BOSS}}, "actions": [
                {"match": {"creature": BOSS, "other": FORM}}]}]),
        json!({}),
    )?;
    let boss = fight.boss;
    assert!(fight.tick(SECOND)?);
    damage(&mut fight.runtime, boss, 15_000, 1)?;
    assert!(fight.tick(3 * SECOND)?);
    assert_eq!(
        health(&fight.runtime, boss),
        85_000,
        "15 points are not more than 15"
    );
    damage(&mut fight.runtime, boss, 1_000, 2)?;
    assert!(fight.tick(4 * SECOND)?);
    assert_eq!(health(&fight.runtime, boss), 100_000);
    assert!(fight.tick(5 * SECOND)?);
    Ok(())
}

#[test]
fn a_health_band_and_a_placed_object_are_conditions() -> Result<(), CarrierError> {
    // creaturescripts_melting_death.lua style bands, and the geyser of the Souldespoiler.
    let mut fight = start(
        json!([
            {"when": {"hurt": {"creature": BOSS}}, "only_if": [
                {"health": {"creature": BOSS, "min": 60_000, "max": 65_000}}],
                "actions": [{"spawn": {"creature": ADD, "at": {"spots": [spot(105, 105)]}}}]},
            {"when": "start", "actions": [{"place": {"at": [spot(114, 115)], "item": 25510}}]},
            {"when": {"step": {"creature": BOSS, "item": 25510}}, "actions": [
                {"take": {"at": [spot(114, 115)], "item": 25510}},
                {"become": {"from": BOSS, "to": FORM, "health": "keep"}}]}]),
        json!({}),
    )?;
    let boss = fight.boss;
    damage(&mut fight.runtime, boss, 30_000, 1)?;
    assert!(fight.tick(SECOND)?);
    assert_eq!(fight.count(ADD), 0, "above the band");
    damage(&mut fight.runtime, boss, 7_000, 2)?;
    assert!(fight.tick(2 * SECOND)?);
    assert_eq!(fight.count(ADD), 1);
    damage(&mut fight.runtime, boss, 13_500, 3)?;
    assert!(fight.tick(3 * SECOND)?);
    assert_eq!(fight.count(ADD), 1, "below the band");
    walk(&mut fight.runtime, boss, at(114, 115))?;
    assert!(fight.tick(4 * SECOND)?);
    assert!(is(&fight.runtime, boss, FORM));
    assert_eq!(health(&fight.runtime, boss), 49_500);
    assert!(fight.fight.placed.is_empty());
    Ok(())
}
