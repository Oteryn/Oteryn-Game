use super::*;
use crate::gameplay_transport::actor_spell::tests::runtime_with_player;
use serde_json::json;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const HERE: Position = Position {
    x: 1000,
    y: 1000,
    floor: -7,
};

#[test]
fn every_band_of_one_trigger_reads_the_same_roll() -> TestResult {
    let (runtime, actor, session) = runtime_with_player(0x75);
    let mut seen = std::collections::BTreeSet::new();
    let mut pairs = std::collections::BTreeSet::new();
    for command in 1..=200 {
        let id = CommandId::new(command).map_err(|error| format!("{error:?}"))?;
        let turn = Turn::of_player(actor, CommandRef::new(session, id), HERE);
        let drawn = roll(&runtime, &turn, (0, 4)).ok_or("roll")?;
        assert_eq!(roll(&runtime, &turn, (0, 4)), Some(drawn));
        assert!((1..=4).contains(&drawn));
        seen.insert(drawn);
        pairs.insert((drawn, roll(&runtime, &turn, (1, 4))));
    }
    assert_eq!(seen.len(), 4, "every number comes up");
    assert!(
        pairs.len() > 4,
        "two dice of one trigger do not follow each other"
    );
    Ok(())
}

#[test]
fn a_part_of_the_creatures_is_chosen_one_by_one() -> TestResult {
    let (runtime, actor, session) = runtime_with_player(0x75);
    let mut taken = 0;
    for command in 1..=400 {
        let id = CommandId::new(command).map_err(|error| format!("{error:?}"))?;
        let turn = Turn::of_player(actor, CommandRef::new(session, id), HERE);
        let wide = chosen(&runtime, &turn, actor, 60);
        let narrow = chosen(&runtime, &turn, actor, 40);
        assert_eq!(narrow, chosen(&runtime, &turn, actor, 40));
        assert!(wide || !narrow, "one roll, two bounds");
        taken += u32::from(narrow);
    }
    assert!((100..=220).contains(&taken), "{taken} of 400");
    Ok(())
}

#[test]
fn an_event_of_a_creature_has_its_own_number() {
    let (_, actor, _) = runtime_with_player(0x75);
    let id = |kind: &[u8], number| creature_event(actor, kind, number);
    assert!(id(b"step", 1).is_some());
    assert_eq!(id(b"step", 1), id(b"step", 1));
    assert_ne!(id(b"step", 1), id(b"step", 2));
    assert_ne!(id(b"step", 1), id(b"death", 1));
}

#[test]
fn a_retry_time_is_told_in_words_and_never_guessed() -> TestResult {
    let condition: Condition = serde_json::from_value(json!({
        "check": {"boss_ready": {"boss": "oteryn:boss.fixture"}},
        "message": "Come back in {time}."
    }))?;
    let waits = BossWaits::from([("oteryn:boss.fixture", 7_200)]);
    let words = refusal_words(&condition, &waits).ok_or("words")?;
    assert_eq!(
        words,
        format!("Come back in {}.", court_warlock::time_in_words(7_200))
    );
    assert_eq!(refusal_words(&condition, &BossWaits::new()), None);
    Ok(())
}
