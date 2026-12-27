//! The open rooms: Warzones 1 to 3 (bigfoot_burden) and 4 to 6 (dangerous_depth).
use super::super::super::stage::fixture::walk_player;
use super::*;

const GEODE: u16 = 27510;
const TELEPORT: u16 = 1949;

impl Fight {
    fn seed(&mut self, item: u16, tiles: &[Position]) {
        self.objects.extend(tiles.iter().map(|at| (*at, item)));
    }

    fn has(&self, at: Position, item: u16) -> bool {
        self.objects.contains(&(at, item))
    }

    fn step(&mut self, player: usize, to: Position) -> Result<(), CarrierError> {
        walk_player(&mut self.runtime, self.party[player].0, local(to))
    }

    /// The calls at the doors since the last look.
    fn calls(&mut self) -> Vec<DoorCall> {
        self.fight.take_calls(7)
    }

    fn answer(
        &mut self,
        call: &DoorCall,
        admitted: bool,
    ) -> Result<Option<Option<&'static str>>, CarrierError> {
        self.on_stage(|fight, runtime, stage, _| fight.answer_door(runtime, stage, call, admitted))
    }

    fn waits(&mut self, call: &DoorCall, second: u64) -> Result<bool, CarrierError> {
        self.on_stage(|fight, runtime, stage, _| {
            fight.waits_at_door(runtime, stage, (call, second * SECOND))
        })
    }

    /// The thirty crystals that a geode takes; the next one is too many.
    fn fill(&mut self, at: Position) -> Result<(), CarrierError> {
        const FULL: &str = "The crystal geode can't carry any more crystals.";
        let aim = Aim::Object(at, GEODE);
        self.seed(GEODE, &[at]);
        assert_eq!(self.offer_at((0, 99), 3031, aim, 1)?, None);
        for crystal in 1..=30 {
            let claimed = Some(ItemAnswer::Claimed);
            assert_eq!(self.offer_at((0, crystal), 27509, aim, 1)?, claimed);
        }
        // Thirty uses wait for their items, so nobody may start another one.
        let full = Some(ItemAnswer::Refused(Some(FULL)));
        assert_eq!(self.offer_at((1, 31), 27509, aim, 1)?, full);
        for crystal in 1..=29 {
            let command = self.command(0, crystal)?;
            assert!(self.fight.settle_item(command, true));
        }
        assert!(self.tick(1)?);
        assert!(!self.told("This crystal geode is shaking from a battle nearby."));
        let last = self.command(0, 30)?;
        assert!(self.fight.settle_item(last, true));
        assert!(self.tick(2)?);
        assert!(self.told("This crystal geode is shaking from a battle nearby."));
        assert_eq!(self.offer_at((1, 32), 27509, aim, 2)?, full);
        Ok(())
    }
}

#[test]
fn deathstrike_waits_behind_the_charged_crystals() -> Result<(), CarrierError> {
    // actions_warzone1_crystal.lua.
    let mut fight = enter(
        "warzone-deathstrike",
        &[
            ("deathstrike", 200_000),
            ("humongous_fungus", 3_400),
            ("hideous_fungus", 4_600),
        ],
    )?;
    let door = tile(33104, 31908, 10);
    fight.seed(15467, &[door]);
    assert!(fight.tick(0)?);
    assert!(fight.cried(tile(33101, 31908, 10), "The crystals are charging!"));
    for wave in 1..=10 {
        fight.run(wave * 20 - 19..=wave * 20)?;
        let fungi = ["humongous_fungus", "hideous_fungus"];
        assert_eq!(
            fungi
                .map(|name| fight.actors(name).len())
                .iter()
                .sum::<usize>(),
            6
        );
        for name in fungi {
            assert!(!fight.kill(name, wave * 20));
        }
    }
    assert!(fight.has(door, TELEPORT), "open after 200 seconds");
    fight.step(0, door)?;
    assert!(fight.tick(201)?);
    let calls = fight.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(
        (calls[0].boss, calls[0].cooldown_s),
        ("oteryn:boss.deathstrike", 0)
    );
    assert!(fight.tick(202)?);
    assert!(fight.calls().is_empty(), "one step asks once");
    assert!(fight.waits(&calls[0], 202)?);
    assert!(!fight.waits(&calls[0], 100_000)?, "the fight is over");
    fight.objects.remove(&(door, TELEPORT));
    assert!(!fight.waits(&calls[0], 202)?, "the door closed again");
    fight.objects.insert((door, TELEPORT));
    let mut other = calls[0].clone();
    other.session = fight.party[1].1;
    assert!(
        !fight.waits(&other, 202)?,
        "another session never stood here"
    );
    fight.step(0, tile(33103, 31908, 10))?;
    assert!(!fight.waits(&calls[0], 202)?, "he left the door");
    fight.step(0, door)?;
    assert!(fight.waits(&calls[0], 202)?);
    assert!(!fight.waits(&calls[0], 100_000)?, "the fight is over");
    let mut other = calls[0].clone();
    other.session = fight.party[1].1;
    assert!(
        !fight.waits(&other, 202)?,
        "another session never stood here"
    );
    assert_eq!(fight.answer(&calls[0], false)?, None);
    assert_eq!(
        fight.moved.borrow().last().map(|to| to.1),
        Some(local(tile(33103, 31908, 10)))
    );
    assert!(fight.tick(203)?);
    let calls = fight.calls();
    let welcome = fight.answer(&calls[0], true)?.flatten();
    assert!(welcome.is_some_and(|words| words.contains("heroically defeat the Deathstrike")));
    assert_eq!(
        fight.moved.borrow().last().map(|to| to.1),
        Some(local(tile(33096, 31955, 10)))
    );
    fight.run(204..=260)?;
    assert!(fight.has(door, 15467), "closed after a minute");
    fight.run(261..=279)?;
    assert!(fight.actors("deathstrike").is_empty());
    assert!(fight.tick(280)?);
    assert_eq!(fight.at("deathstrike"), Some(local(tile(33102, 31956, 10))));
    let boss = fight.actors("deathstrike")[0];
    assert!(fight.kill("deathstrike", 281));
    // Whoever stands in the room pays, with or without damage.
    let owed = fight.fight.kill_charges(boss, &[], &fight.party[..1]);
    assert_eq!(owed.len(), 1);
    assert_eq!(owed[0].cooldown_s, 72_000);
    // A full Channel in the room pays in full.
    let crowd = (0..500_u16)
        .map(|index| {
            let [high, low] = index.to_be_bytes();
            GameSessionId::decode(&[1, 1, 1, 1, 1, 1, 0x70, 1, 0x80, 1, 1, 1, 1, 1, high, low])
                .map(|session| (fight.party[0].0, session))
                .map_err(|_| CarrierError::PlanConflict)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let charged: BTreeSet<_> = fight
        .fight
        .kill_charges(boss, &[], &crowd)
        .into_iter()
        .map(|charge| charge.session)
        .collect();
    assert_eq!(charged.len(), crowd.len());
    assert!(fight.tick(282)?);
    assert!(!fight.told("You have one minute to loot the boss and leave the room."));
    assert!(fight.tick(1_799)?, "the half hour goes on");
    assert!(!fight.tick(1_800)?);
    Ok(())
}

#[test]
fn a_dismissed_room_leaves_with_the_words_of_the_gnomes() -> Result<(), CarrierError> {
    const LOOT: &str = "You have one minute to loot the boss and leave the room.";
    const GNOMES: &str = "You were teleported out by the gnomish emergency device.";
    let mut fight = enter(
        "warzone-deathstrike",
        &[
            ("deathstrike", 200_000),
            ("humongous_fungus", 3_400),
            ("hideous_fungus", 4_600),
        ],
    )?;
    // One of the two players is behind the door.
    fight.step(0, tile(33100, 31956, 10))?;
    assert!(fight.tick(0)?);
    assert!(fight.tick(280)?);
    assert!(fight.kill("deathstrike", 280));
    assert!(fight.tick(281)?);
    let loot: Vec<_> = fight.feedback.iter().filter(|row| row.1 == LOOT).collect();
    assert_eq!(loot, [&(fight.party[0].1, LOOT)]);
    assert!(fight.tick(340)?);
    assert!(!fight.told(GNOMES));
    assert!(fight.tick(341)?);
    assert!(fight.told(GNOMES));
    assert_eq!(
        *fight.moved.borrow(),
        [(fight.party[0].0, local(tile(33001, 31900, 9)))]
    );
    Ok(())
}

#[test]
fn three_parasites_open_the_way_to_gnomevil() -> Result<(), CarrierError> {
    // creaturescripts_parasite.lua.
    const LATE: &str =
        "It seems that someone has already destroyed the walls in the last 30 minutes.";
    let mut fight = enter(
        "warzone-gnomevil",
        &[("gnomevil", 250_000), ("parasite", 1)],
    )?;
    let walls = [31976, 31977, 31978, 31979].map(|y| tile(33098, y, 11));
    let (hole, door) = (tile(33097, 31978, 11), tile(33100, 31978, 11));
    fight.seed(16169, &walls);
    fight.seed(15320, &[door]);
    fight
        .fight
        .begin_with_death(interned(&key("parasite")), local(hole));
    assert!(fight.tick(0)?);
    assert!(walls.iter().all(|wall| fight.has(*wall, 16170)));
    // A parasite that bursts elsewhere breaks nothing.
    for (second, at) in [(1, tile(33095, 31978, 11)), (3, hole), (5, hole)] {
        spawn(&mut fight.runtime, &key("parasite"), local(at))?;
        assert!(fight.tick(second)?);
        assert!(!fight.kill("parasite", second));
        assert!(fight.tick(second + 1)?);
        let look = [16170, 16171, 0][usize::try_from(second / 2).unwrap_or(0)];
        assert!(
            walls.iter().all(|wall| look == 0 || fight.has(*wall, look)),
            "{look}"
        );
    }
    assert!(
        !fight.objects.iter().any(|(at, _)| walls.contains(at)),
        "the walls are gone"
    );
    fight.step(0, tile(33099, 31978, 11))?;
    assert!(fight.tick(65)?);
    assert!(fight.actors("gnomevil").is_empty());
    assert!(fight.tick(66)?);
    assert!(
        walls.iter().all(|wall| fight.has(*wall, 16169)),
        "the walls grow again"
    );
    assert_eq!(fight.at("gnomevil"), Some(local(tile(33116, 31956, 11))));
    let moved = (fight.party[0].0, local(tile(33097, 31978, 11)));
    assert!(
        fight.moved.borrow().contains(&moved),
        "nobody stays in a wall"
    );
    fight.step(0, door)?;
    assert!(fight.tick(67)?);
    assert!(fight.calls().is_empty());
    assert!(fight.told(
        "Please, wait until the room is cleared. This happens 30 minutes after the last team entered."
    ));
    spawn(&mut fight.runtime, &key("parasite"), local(hole))?;
    assert!(fight.tick(68)?);
    assert!(!fight.kill("parasite", 68));
    assert!(fight.tick(69)?);
    assert!(fight.cried(hole, LATE));
    assert!(fight.tick(1_805)?);
    assert!(!fight.tick(1_806)?, "half an hour after the third parasite");
    Ok(())
}

#[test]
fn versperoth_dives_and_returns_until_he_dies() -> Result<(), CarrierError> {
    // movements_versperoth_spawn.lua and creaturescripts_versperoth_kill.lua.
    let mut fight = enter(
        "warzone-abyssador",
        &[
            ("versperoth", 100_000),
            ("minion_of_versperoth", 1_000),
            ("abyssador", 340_000),
        ],
    )?;
    let hole = tile(33075, 31878, 12);
    fight.seed(16173, &[hole]);
    fight.run(0..=1)?;
    assert!(fight.has(hole, 16172));
    assert_eq!(fight.at("versperoth"), Some(local(hole)));
    fight.hurt("versperoth", 40_000)?;
    fight.run(2..=20)?;
    assert!(fight.actors("versperoth").is_empty());
    assert_eq!(fight.actors("minion_of_versperoth").len(), 10);
    fight.run(21..=30)?;
    let boss = fight.actors("versperoth")[0];
    assert_eq!(health(&fight.runtime, boss), 60_000, "his wounds stay");
    fight.run(31..=40)?;
    assert!(
        fight.actors("minion_of_versperoth").is_empty(),
        "they live 20 seconds"
    );
    assert!(!fight.kill("versperoth", 40));
    assert!(fight.tick(41)?);
    assert!(fight.has(hole, TELEPORT));
    fight.run(42..=100)?;
    assert!(fight.actors("versperoth").is_empty());
    assert!(fight.actors("minion_of_versperoth").is_empty());
    assert!(fight.tick(101)?);
    assert!(fight.has(hole, 16172), "a minute to go in");
    fight.run(102..=120)?;
    assert!(fight.actors("abyssador").is_empty());
    assert!(fight.tick(121)?);
    assert_eq!(fight.at("abyssador"), Some(local(tile(33088, 31910, 12))));
    assert!(fight.kill("abyssador", 122));
    assert!(fight.tick(1_840)?);
    assert!(!fight.tick(1_841)?);
    assert_eq!(fight.fight.cues.last(), Some(&swap(hole, 16172, 16173)));
    Ok(())
}

#[test]
fn the_baron_eats_when_nobody_takes_his_meal() -> Result<(), CarrierError> {
    // actions_using_crystals.lua and creaturescripts_the_baron_from_below.lua.
    let (baron, hungry) = ("the_baron_from_below", "the_hungry_baron_from_below");
    let mut fight = enter(
        "warzone-baron-from-below",
        &[
            (baron, 350_000),
            (hungry, 350_000),
            ("organic_matter", 12_000),
            ("aggressive_matter", 6_000),
            ("aggressive_lava", 5_000),
        ],
    )?;
    let gate = tile(33460, 32267, 15);
    fight.seed(388, &[gate]);
    fight.seed(390, &[tile(33652, 32307, 15)]);
    fight.fill(tile(33459, 32267, 15))?;
    assert!(fight.has(gate, TELEPORT));
    fight.run(3..=11)?;
    assert!(fight.has(gate, 388), "open for eight seconds");
    assert!(fight.actors(baron).is_empty());
    assert!(fight.tick(12)?);
    assert_eq!(fight.at(baron), Some(local(tile(33648, 32303, 15))));
    fight.hurt(baron, 100_000)?;
    fight.run(13..=27)?;
    assert!(fight.has(tile(33652, 32307, 15), 391));
    fight.run(28..=30)?;
    assert!(fight.cried(tile(33652, 32307, 15), "BOOOOM!"));
    assert!(fight.has(tile(33652, 32307, 15), 390));
    fight.run(31..=36)?;
    assert!(fight.actors("aggressive_lava").is_empty());
    assert!(fight.tick(37)?);
    assert_eq!(fight.actors("aggressive_lava").len(), 2);
    fight.run(38..=42)?;
    let boss = fight.actors(hungry)[0];
    assert_eq!(health(&fight.runtime, boss), 250_000);
    assert!(fight.said("Gulp!"));
    fight.run(43..=52)?;
    assert_eq!(fight.actors(baron), [boss]);
    assert!(fight.actors("organic_matter").is_empty());
    assert_eq!(fight.actors("aggressive_matter").len(), 4);
    let healed = health(&fight.runtime, boss) - 250_000;
    assert!((10_000..=30_000).contains(&healed), "{healed}");
    // The second meal is taken from him.
    fight.run(53..=72)?;
    assert!(!fight.kill("organic_matter", 72));
    let before = health(&fight.runtime, boss);
    fight.run(73..=82)?;
    assert_eq!(fight.actors("aggressive_matter").len(), 8);
    assert_eq!(
        (fight.actors(baron).len(), health(&fight.runtime, boss)),
        (1, before)
    );
    // His hungry form dies as well.
    fight.run(83..=102)?;
    fight.seed(TELEPORT, &[tile(33650, 32312, 15)]);
    assert!(fight.kill(hungry, 102));
    fight.run(103..=104)?;
    assert!(
        !fight.has(tile(33650, 32312, 15), TELEPORT),
        "the portal takes its place"
    );
    assert!(fight.fight.cues.contains(&Cue::Item {
        at: local(tile(33650, 32312, 15)),
        appearance: 22761,
        remove: false
    }));
    assert!(fight.tick(1_801)?);
    assert!(!fight.tick(1_802)?);
    Ok(())
}

#[test]
fn the_count_feeds_on_beasts_machines_and_slimes() -> Result<(), CarrierError> {
    let count = "the_count_of_the_core";
    let mut fight = enter(
        "warzone-count-of-the-core",
        &[
            (count, 350_000),
            ("ember_beast", 10_000),
            ("snail_slime", 10_000),
        ],
    )?;
    let rows = [
        (33672, 32331),
        (33676, 32339),
        (33680, 32330),
        (33684, 32339),
        (33688, 32332),
    ];
    for (x, y) in rows {
        fight.seed(31724, &[0, 1, 2, 3].map(|step| tile(x + step, y, 15)));
    }
    fight.seed(388, &[tile(33324, 32109, 15)]);
    fight.fill(tile(33323, 32109, 15))?;
    fight.run(3..=7)?;
    assert_eq!(fight.at(count), Some(local(tile(33681, 32334, 15))));
    fight.run(8..=17)?;
    assert_eq!(fight.actors("ember_beast").len(), 4);
    let turned = |fight: &Fight| {
        fight
            .objects
            .iter()
            .filter(|(_, item)| *item == 31723)
            .count()
    };
    fight.run(18..=22)?;
    assert_eq!(turned(&fight), 0);
    assert!(fight.tick(23)?);
    assert_eq!(turned(&fight), 4, "one row of machines");
    fight.run(24..=26)?;
    assert_eq!(turned(&fight), 0);
    fight.run(27..=37)?;
    assert_eq!(fight.actors("ember_beast").len(), 4, "he is strong enough");
    fight.hurt(count, 160_000)?;
    fight.run(38..=97)?;
    assert_eq!(fight.actors("ember_beast").len(), 3);
    assert!(fight.said("The count absorbs he power of the beast and becomes stronger."));
    assert!(fight.actors("snail_slime").is_empty());
    let boss = fight.actors(count)[0];
    let rest = health(&fight.runtime, boss) - 100_000;
    fight.hurt(count, rest)?;
    fight.run(98..=102)?;
    assert_eq!(
        fight.actors("snail_slime").len(),
        3,
        "never more than three"
    );
    let before = health(&fight.runtime, boss);
    assert!(!fight.kill("snail_slime", 102));
    assert!(fight.tick(103)?);
    assert!(
        health(&fight.runtime, boss) > before,
        "their fire heals him"
    );
    assert!(fight.kill(count, 104));
    Ok(())
}

#[test]
fn five_hearts_empower_the_duke() -> Result<(), CarrierError> {
    // creaturescripts_fiery_heart.lua.
    let (duke, empowered) = ("the_duke_of_the_depths", "the_fire_empowered_duke");
    let mut fight = enter(
        "warzone-duke-of-the-depths",
        &[
            (duke, 350_000),
            (empowered, 350_000),
            ("fiery_heart", 15_000),
            ("fiery_blood", 15_000),
            ("aggressive_lava", 5_000),
        ],
    )?;
    fight.seed(388, &[tile(33275, 32316, 15)]);
    fight.fill(tile(33274, 32316, 15))?;
    fight.run(3..=12)?;
    fight.hurt(duke, 50_000)?;
    fight.run(13..=42)?;
    let boss = fight.actors(empowered)[0];
    assert_eq!(health(&fight.runtime, boss), 300_000);
    assert_eq!(fight.actors("fiery_heart").len(), 5);
    fight.hurt("fiery_heart", 5_000)?;
    fight.run(43..=61)?;
    assert_eq!(fight.actors(empowered), [boss]);
    fight.run(62..=63)?;
    assert!(fight.actors("fiery_heart").is_empty());
    let blood = fight.actors("fiery_blood");
    assert_eq!(blood.len(), 5);
    assert!(
        blood
            .iter()
            .any(|one| health(&fight.runtime, *one) == 10_000)
    );
    assert_eq!(fight.actors(duke), [boss], "without hearts he is himself");
    // Hearts that die in time end his power at once.
    fight.run(64..=82)?;
    assert_eq!(fight.actors(empowered), [boss]);
    assert!(!fight.kill("fiery_heart", 82));
    fight.run(83..=84)?;
    assert_eq!(fight.actors(duke), [boss]);
    assert!(fight.kill(duke, 85));
    Ok(())
}

#[test]
fn a_door_call_that_may_be_paid_stays_until_it_is_answered() -> Result<(), CarrierError> {
    let creatures = [
        ("deathstrike", 200_000),
        ("humongous_fungus", 3_400),
        ("hideous_fungus", 4_600),
    ];
    let player = enter("warzone-deathstrike", &creatures)?.party[0];
    let call = &DoorCall::after_the_fight(player, "oteryn:boss.deathstrike", 72_000);
    let registry = Registry::default();
    registry.queue_door_calls(vec![call.clone()], SECOND);
    let Some((first, Some(payer))) = registry.lease_door_call(call.session) else {
        return Err(CarrierError::PlanConflict);
    };
    assert!(!first.tried);
    assert!(
        matches!(registry.lease_door_call(call.session), Some((_, None))),
        "one settlement at a time"
    );
    assert_eq!(registry.open_debts(), 0, "nothing is paid yet");
    assert!(registry.try_door_call(call));
    assert_eq!(registry.open_debts(), 1);
    assert_eq!(registry.door_callers(), [call.session]);
    // The turn ends without an answer. The call stays, however late the next turn comes.
    drop(payer);
    registry.queue_door_calls(Vec::new(), 900 * SECOND);
    let Some((again, Some(_payer))) = registry.lease_door_call(call.session) else {
        return Err(CarrierError::PlanConflict);
    };
    assert!(again.tried);
    registry.refund_door_call(call);
    assert!(
        !registry.try_door_call(call),
        "what goes back is not paid again"
    );
    registry.close_door_call(call);
    assert_eq!(registry.open_debts(), 0);
    assert!(registry.lease_door_call(call.session).is_none());

    // A call that never tried to pay ends with its time.
    registry.queue_door_calls(vec![call.clone()], SECOND);
    registry.queue_door_calls(Vec::new(), 900 * SECOND);
    assert!(registry.lease_door_call(call.session).is_none());
    Ok(())
}
