use crate::quest::{loader::load_embedded_quest_state, reward_callbacks, world_callbacks};

#[test]
fn nomads_land_entrance_requires_referral_and_allows_existing_task_stages() -> Result<(), String> {
    let loaded =
        load_embedded_quest_state("nomads-entrance").map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let callbacks = world_callbacks::load()?;
    let entrance = callbacks
        .iter()
        .find(|row| row.key == "oteryn:quest-callback/nomads-land-entrance")
        .ok_or("entrance callback")?;
    let stage = entrance
        .storage
        .iter()
        .find(|row| row.preserve)
        .ok_or("stage guard")?;
    let transition = catalogue
        .transition(&entrance.key)
        .ok_or("entrance transition")?;
    assert!(
        catalogue
            .evaluate(transition, &Default::default(), 0)
            .is_err()
    );
    for value in stage.minimum..=stage.maximum {
        let tracks = [(stage.track.clone(), value)].into();
        assert!(catalogue.evaluate(transition, &tracks, 0).is_ok());
    }
    assert_eq!(entrance.effects.pour_fluid, Some(1));
    let mut invalid = entrance.clone();
    invalid.effects.pour_fluid = Some(0);
    let document = serde_json::json!({"schema":1,"callbacks":[invalid]});
    assert!(world_callbacks::parse(&document.to_string()).is_err());

    let rewards = reward_callbacks::offered_for(catalogue)?;
    let referral = rewards
        .iter()
        .find(|row| row.key == "oteryn:quest-reward/nomads-land-arito-referral")
        .ok_or("referral reward callback")?;
    assert_eq!(referral.storage[0].set, stage.minimum);
    let acquitted = rewards
        .iter()
        .find(|row| row.key == "oteryn:quest-reward/nomads-land-arito-acquitted")
        .ok_or("peace payout callback")?;
    let reward = acquitted.give.as_ref().ok_or("peace payout")?;
    // Fandom Arito's Task Quest/Spoiler outranks Crystal's 100 (arito.lua:105).
    assert_eq!(
        (&*reward.item, reward.count),
        ("oteryn:item.tibia.i3035", 50)
    );
    for (keyword, topic) in [("yes", 1), ("acquitted", 2)] {
        let offered = rewards
            .iter()
            .filter(|row| {
                row.npc == "oteryn:npc.arito"
                    && row.topic == topic
                    && row.keywords.iter().any(|k| k == keyword)
            })
            .count();
        assert_eq!(offered, 1, "Arito offers {keyword} once");
    }
    Ok(())
}
