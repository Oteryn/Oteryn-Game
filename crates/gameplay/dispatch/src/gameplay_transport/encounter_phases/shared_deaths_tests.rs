use super::*;

const REQUIRED: u16 = 5;

fn character(tag: u8) -> Result<CharacterId, CarrierError> {
    let mut bytes = [tag; 16];
    (bytes[6], bytes[8]) = (0x70, 0x80);
    CharacterId::decode(&bytes).map_err(|_| CarrierError::WrongScope)
}

fn counters(character: CharacterId, kills: [u16; 2]) -> [Counter; 2] {
    kills.map(|count| {
        let mut counter = Counter::default();
        counter.credited.insert(character, count);
        counter
    })
}

#[test]
fn a_returning_player_enters_with_the_stored_kills() -> Result<(), CarrierError> {
    let returning = character(1)?;
    let nobody: [Counter; 2] = Default::default();
    let share = |counters: &[Counter; 2], stored| has_share(counters, REQUIRED, returning, stored);
    assert!(share(&nobody, [true, true]), "all kills are of another day");
    assert!(!share(&nobody, [true, false]) && !share(&nobody, [false, true]));
    // The kills of this window still count while their save is on its way.
    let today = counters(returning, [REQUIRED, 2]);
    assert!(share(&today, [false, true]));
    assert!(!share(&today, [false, false]));
    assert!(share(
        &counters(returning, [REQUIRED, REQUIRED]),
        [false, false]
    ));
    // The kills of another player open nothing.
    let other = counters(character(2)?, [REQUIRED, REQUIRED]);
    assert!(!share(&other, [false, false]));
    Ok(())
}
