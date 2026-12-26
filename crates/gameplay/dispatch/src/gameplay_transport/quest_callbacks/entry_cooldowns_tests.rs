use super::*;

#[test]
fn a_refused_party_reads_the_words_of_the_donor() {
    let (own, about) = wait_words("Lokathmor", 72_000);
    assert_eq!(own, "You have to wait 20 hours to face Lokathmor again!");
    assert_eq!(
        about,
        "A member in your team has to wait 20 hours to face Lokathmor again!"
    );
}

#[test]
fn the_lever_charges_the_whole_party_of_the_row() -> Result<(), Box<dyn std::error::Error>> {
    let callback = world_callbacks::load()?
        .into_iter()
        .find(|callback| callback.key == "oteryn:quest-callback/secret-library/oberon")
        .ok_or("lever")?;
    let row = source::EntryCooldown {
        callback: "oteryn:quest-callback/secret-library/oberon",
        boss: "oteryn:creature.grand_master_oberon",
        boss_key: "oteryn:boss.grand_master_oberon",
        name: "Grand Master Oberon",
        cooldown_s: 72_000,
        sources: vec!["fixture".into()],
    };
    let Some(SourceBossLever::Room(room)) = lever_of(&row, &callback) else {
        return Err("lever without a room".into());
    };
    assert_eq!(room.boss, row.boss_key);
    assert_eq!((room.cooldown_s, room.max_party), (72_000, 5));
    assert!(!room.replaces && !room.at_kill && room.gate.is_none());
    Ok(())
}
