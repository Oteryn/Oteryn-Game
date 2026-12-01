//! M39: source NPC offers may resume a conversation from any current topic.
use super::*;

#[test]
fn m39_any_topic_offer_is_accepted_by_the_production_parser()
-> Result<(), Box<dyn std::error::Error>> {
    let offer: Offer = serde_json::from_value(serde_json::json!({
        "npc": "oteryn:npc.cael",
        "keywords": ["tome"],
        "topic": 0,
        "next_topic": 1,
        "storage": [],
        "reply": ["May I have that tome?"],
        "any_topic": true
    }))?;
    assert_eq!(offer.next_topic, 1);
    for topic in [0, 1, 99, u16::MAX] {
        assert!(offer.matches_topic(topic));
    }
    Ok(())
}

#[test]
fn m39_legacy_offers_keep_exact_topic_matching() -> Result<(), Box<dyn std::error::Error>> {
    for any_topic in [None, Some(false)] {
        let mut value = serde_json::json!({
            "npc": "oteryn:npc.cael", "keywords": ["tome"],
            "topic": 7, "next_topic": 8, "storage": [], "reply": ["A tome?"]
        });
        if let Some(enabled) = any_topic {
            value["any_topic"] = enabled.into();
        }
        let offer: Offer = serde_json::from_value(value)?;
        assert!(offer.matches_topic(7));
        for topic in [0, 6, 8, u16::MAX] {
            assert!(!offer.matches_topic(topic));
        }
    }
    Ok(())
}

#[test]
fn djinn_mission_repeats_the_lamp_prompt_at_confirmation() -> Result<(), String> {
    let offers = offers::embedded().ok_or("registered offers")?;
    let callbacks = reward_callbacks::load()?;
    let phrase = "yes, tell me about the mission";
    for (npc, faction) in [
        ("oteryn:npc.malor", "efreet"),
        ("oteryn:npc.gabel", "marid"),
    ] {
        for (topic, action) in [(1, "lamp-mission"), (2, "finish")] {
            let key = format!("oteryn:quest-reward/l2-{faction}-{action}");
            let callback = callbacks.iter().find(|row| row.key == key).ok_or(key)?;
            assert!(!matches_reward_keyword(callback, phrase));
            assert!(matches_reward_keyword(callback, "yes please"));
            assert!(offers.offers.iter().any(|offer| {
                offer.npc == npc
                    && offer.next_topic == topic
                    && offer.matches_topic(topic)
                    && offer.matches_keyword(phrase)
            }));
        }
    }
    Ok(())
}

#[test]
fn quest_transcripts_match_the_published_offer_and_settlement_topics() -> Result<(), String> {
    let offers = offers::embedded().ok_or("quest offers")?;
    let callbacks = reward_callbacks::load()?;
    for (npc, word, next_topic) in [
        ("gnomilly", "report", 1),
        ("gnombold", "report", 1),
        ("a_sweaty_cyclops", "bast skirt", 4),
        ("cael", "tomes of knowledge", 1),
        ("sven", "barbarians", 1),
    ] {
        let name = format!("oteryn:npc.{npc}");
        assert!(
            offers.offers.iter().any(|offer| offer.npc == name
                && offer.matches_topic(0)
                && offer.matches_keyword(word)
                && offer.next_topic == next_topic),
            "{npc} {word}"
        );
    }
    for (npc, topic, word) in [
        ("gnomilly", 1, "killing"),
        ("gnomilly", 1, "tracking"),
        ("gnomilly", 1, "release"),
        ("gnomargery", 1, "delivery"),
        ("gnombold", 1, "killing"),
        ("dedoras", 3, "epaulette"),
        ("vanys", 8, "pomegranate"),
        ("undal", 8, "shield"),
    ] {
        let name = format!("oteryn:npc.{npc}");
        assert!(
            callbacks.iter().any(|row| row.npc == name
                && row.topic == topic
                && matches_reward_keyword(row, word)),
            "{npc} {word}"
        );
    }
    for (npc, request) in [
        ("gnomilly", "kill"),
        ("gnomilly", "track"),
        ("gnomilly", "releasing"),
        ("gnomargery", "deliver"),
        ("gnombold", "kill"),
    ] {
        let name = format!("oteryn:npc.{npc}");
        assert!(
            !callbacks.iter().any(|row| row.npc == name
                && row.topic == 1
                && matches_reward_keyword(row, request))
        );
    }
    Ok(())
}
