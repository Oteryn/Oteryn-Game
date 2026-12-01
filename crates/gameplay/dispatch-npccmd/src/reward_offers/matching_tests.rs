use super::*;

#[test]
fn donor_mission_and_root_keywords_match_in_speech() -> Result<(), String> {
    let callbacks = reward_callbacks::load()?;
    for (suffix, speech, unrelated) in [
        ("/native-roots-start", "i brought food", "seafood"),
        ("/native-roots-report-food", "yes please", "eyes"),
        ("/l2-cael-tome-1", "yes please", "eyes"),
        ("/l2-cael-tome-13", "yes please", "eyes"),
        ("/l12-cave-explorer-base", "yes please", "eyes"),
        ("/l2-alliance-start", "my mission", "permission"),
        ("/l2-zalamon-symbols", "yes please", "eyes"),
        ("/l2-zalamon-poison-report", "my mission", "wrath mission"),
    ] {
        let row = callbacks
            .iter()
            .find(|row| row.key.ends_with(suffix))
            .ok_or(suffix)?;
        assert!(matches_reward_keyword(row, speech), "{suffix}");
        assert!(!matches_reward_keyword(row, unrelated), "{suffix}");
    }
    let offers = offers::embedded().ok_or("source offers")?;
    for (npc, topic, next, speech, unrelated) in [
        ("oteryn:npc.zalamon", 0, 1, "my mission", "wrath mission"),
        ("oteryn:npc.zalamon", 1, 2, "yes please", "eyes"),
        ("oteryn:npc.cael", 0, 1, "i found a tome", "customer"),
        ("oteryn:npc.gnommander", 20, 22, "first addon", "headfirst"),
    ] {
        let offer = offers
            .offers
            .iter()
            .find(|o| o.npc == npc && o.topic == topic && o.next_topic == next)
            .ok_or(npc)?;
        assert!(offer.matches_keyword(speech));
        assert!(!offer.matches_keyword(unrelated));
    }
    Ok(())
}

#[test]
fn fifth_outpost_accepts_a_delivery_sentence() -> Result<(), String> {
    let callbacks = reward_callbacks::load()?;
    let outpost = callbacks
        .iter()
        .find(|c| c.key.ends_with("l12-spike-parcel-32157-32521-15"))
        .ok_or("fifth outpost")?;
    assert!(matches_reward_keyword(
        outpost,
        "i have something to deliver"
    ));
    assert!(!matches_reward_keyword(outpost, "handsomething"));
    Ok(())
}

#[test]
fn jorge_matches_souvenir_and_all_replica_names_in_messages() -> Result<(), String> {
    let callbacks = reward_callbacks::load()?;
    let jorge = callbacks.iter().filter(|callback| callback.npc == JORGE);
    let menu = jorge
        .clone()
        .find(|callback| callback.key.ends_with("/questpc7-tokens-replica-rewards"))
        .ok_or("Jorge's initial menu")?;
    let repeat_menu = offers::embedded()
        .and_then(|document| document.offers.iter().find(|offer| offer.npc == JORGE))
        .ok_or("Jorge's repeat menu")?;
    let menu_message = "What souvenirs do you have?";
    assert!(matches_reward_keyword(menu, menu_message));
    assert!(repeat_menu.matches_keyword(menu_message));
    assert!(!matches_reward_keyword(menu, "xSouvenir souvenir"));
    assert!(!repeat_menu.matches_keyword("xSouvenir souvenir"));

    let exchanges = jorge.filter(|callback| callback.give.is_some());
    assert_eq!(
        exchanges
            .clone()
            .filter(|callback| callback.topic == 1)
            .count(),
        78
    );
    assert_eq!(
        exchanges
            .clone()
            .filter(|callback| callback.topic == 101)
            .count(),
        39
    );
    assert_eq!(exchanges.clone().count(), 117);
    for callback in exchanges {
        for word in &callback.keywords {
            assert!(
                matches_reward_keyword(
                    callback,
                    &format!("I'd like {}, please", word.to_ascii_uppercase())
                ),
                "{} must accept {word} in a message",
                callback.key
            );
            assert!(!matches_reward_keyword(callback, &format!("x{word}")));
            assert!(!matches_reward_keyword(
                callback,
                &format!("souvenir {word}")
            ));
        }
    }
    Ok(())
}

#[test]
fn sterling_marker_offer_and_refusal_follow_the_source_topics() -> Result<(), serde_json::Error> {
    let offers: Offers = serde_json::from_str(include_str!(
        "../../../../../content/quests/npc-offers/m16-targuna-marker.json"
    ))?;
    assert_eq!(offers.offers.len(), 2);
    let offer = &offers.offers[0];
    assert_eq!(offer.npc, "oteryn:npc.sterling");
    assert_eq!((offer.topic, offer.next_topic), (0, 2));
    assert!(
        offer.requires.is_empty(),
        "the mission question precedes the Morla check"
    );
    let refusal = &offers.offers[1];
    assert_eq!(refusal.npc, offer.npc);
    assert_eq!((refusal.topic, refusal.next_topic), (2, 0));
    assert!(
        refusal
            .storage
            .iter()
            .any(|r| r.track.ends_with("/morla_done")
                && r.minimum == 0
                && r.maximum == 0
                && r.preserve)
    );
    Ok(())
}

#[test]
fn cwdoor_key_dialogue_follows_native_offer_topics()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let offers = offers::embedded().ok_or("embedded quest reward offers")?;
    let state = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let tracks = std::collections::BTreeMap::new();
    for (npc, routes) in [
        (
            "oteryn:npc.a_prisoner",
            &[
                (0, "key", 0),
                (4, "riddle", 1),
                (1, "pd-d-ks-p-pd", 2),
                (3, "yes", 4),
                (4, "yes", 5),
            ][..],
        ),
        ("oteryn:npc.shirith", &[(1, "key", 1), (1, "a key", 1)]),
        (
            "oteryn:npc.skjaar",
            &[
                (6, "key", 1),
                (1, "yes", 2),
                (3, "redips", 4),
                (4, "7", 5),
                (4, "7 fingers", 5),
                (5, "black", 6),
                (0, "i need a key", 1),
                (1, "yes please", 2),
                (3, "his name was redips", 4),
                (4, "he had 7 fingers", 5),
                (5, "black demons", 6),
            ],
        ),
    ] {
        for &(topic, text, next) in routes {
            let choice = offers
                .offers
                .iter()
                .find(|offer| offer.admits(npc, topic, text, state.catalogue(), &tracks, None));
            assert_eq!(
                choice.map(|offer| offer.next_topic),
                Some(next),
                "{npc} {text}"
            );
        }
    }
    let callbacks = reward_callbacks::load()?;
    for key in [
        "oteryn:quest-reward/shirith-key-3033",
        "oteryn:quest-reward/skjaar-quiz-donation",
        "oteryn:quest-reward/skjaar-key-3142",
        "oteryn:quest-reward/l6-mad-mage-prisoner-apples",
        "oteryn:quest-reward/l6-mad-mage-prisoner-key",
    ] {
        let callback = callbacks.iter().find(|row| row.key == key).ok_or(key)?;
        assert!(matches_reward_keyword(callback, "yes please"), "{key}");
        assert!(!matches_reward_keyword(callback, "eyes"), "{key}");
    }
    let npc = "oteryn:npc.a_prisoner";
    let mut tracks = std::collections::BTreeMap::from([(
        "oteryn:quest-progress/l6/mad-mage/prisoner/payments".to_owned(),
        1,
    )]);
    for text in ["key", "riddle"] {
        let offer = offers
            .offers
            .iter()
            .find(|offer| offer.admits(npc, 0, text, state.catalogue(), &tracks, None));
        assert_eq!(offer.map(|offer| offer.next_topic), Some(3), "{text}");
    }
    tracks.insert("oteryn:quest-progress/l6/mad-mage/prisoner".to_owned(), 1);
    for text in ["key", "riddle"] {
        assert!(offers.offers.iter().all(|offer| {
            offer.next_topic == 0 || !offer.admits(npc, 0, text, state.catalogue(), &tracks, None)
        }));
    }
    let callbacks = reward_callbacks::load()?;
    for topic in [2, 6] {
        let callback = callbacks
            .iter()
            .find(|callback| callback.npc == "oteryn:npc.skjaar" && callback.topic == topic)
            .ok_or("Skjaar confirmation")?;
        assert!(matches_reward_keyword(callback, "oh yes please"));
        assert!(!matches_reward_keyword(callback, "eyes"));
        assert!(!matches_reward_keyword(callback, "yes i need a key"));
    }
    Ok(())
}

#[test]
fn regional_hunt_dialogue_earlier_offers_admit_mixed_keywords() -> Result<(), String> {
    let loaded = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("hunt-offers")
        .map_err(|error| format!("{error:?}"))?;
    let offers: Offers = serde_json::from_str(include_str!(
        "../../../../../content/quests/shared-reward-offers.json"
    ))
    .map_err(|error| error.to_string())?;
    let mut missed = Vec::new();
    for npc in ["oteryn:npc.lugri", "oteryn:npc.gabel", "oteryn:npc.malor"] {
        let mut matching = offers
            .offers
            .iter()
            .filter(|offer| offer.npc == npc && offer.topic == 0)
            .peekable();
        assert!(matching.peek().is_some(), "missing offers for {npc}");
        for offer in matching {
            let tracks = offer
                .storage
                .iter()
                .map(|s| (s.track.clone(), s.minimum))
                .chain(offer.requires.iter().map(|r| (r.track.clone(), r.minimum)))
                .collect();
            for keyword in &offer.keywords {
                let message = format!("{keyword} task");
                if !offer.admits(npc, 0, &message, loaded.catalogue(), &tracks, None) {
                    missed.push((npc, message));
                }
            }
        }
    }
    assert!(missed.is_empty(), "earlier offers missed: {missed:?}");
    Ok(())
}

#[test]
fn supplies_offers_require_premium_and_wait_for_the_daily_reset() -> Result<(), String> {
    let loaded =
        oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("supplies-offers")
            .map_err(|error| format!("{error:?}"))?;
    let offers = offers::embedded().ok_or("embedded offers")?;
    let now = 1_000_000;
    let last_report = "oteryn:quest-progress/wrath-city/last-report";
    for npc in ["oteryn:npc.zalamon", "oteryn:npc.chartan"] {
        for topic in [41, 42, 43, 44] {
            let offer = offers
                .offers
                .iter()
                .find(|offer| offer.npc == npc && offer.next_topic == topic)
                .ok_or_else(|| format!("missing supplies topic {topic} for {npc}"))?;
            assert_eq!(offer.requires_premium, Some(true));
            if topic == 44 {
                let mut tracks = offer
                    .requires
                    .iter()
                    .map(|r| (r.track.clone(), r.minimum))
                    .collect::<std::collections::BTreeMap<_, _>>();
                tracks.insert(last_report.into(), now);
                assert!(!offer.admits(npc, 0, "supplies", loaded.catalogue(), &tracks, Some(now)));
                tracks.insert(last_report.into(), now - 86_399);
                assert!(!offer.admits(npc, 0, "supplies", loaded.catalogue(), &tracks, Some(now)));
                tracks.insert(last_report.into(), now - 86_400);
                assert!(offer.admits(npc, 0, "supplies", loaded.catalogue(), &tracks, Some(now)));
            }
        }
    }
    Ok(())
}
