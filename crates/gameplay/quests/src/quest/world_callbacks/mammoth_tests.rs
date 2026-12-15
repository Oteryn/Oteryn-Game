use crate::quest::barbarian_mead;

#[test]
fn barbarian_loader_binds_bare_use_on_the_awake_bear() -> Result<(), String> {
    let callbacks = super::load()?;
    let awake = callbacks
        .iter()
        .find(|callback| {
            callback.trigger == super::Trigger::Use
                && callback.selector.position
                    == Some(super::Position {
                        x: 32253,
                        y: 31049,
                        floor: -5,
                    })
                && callback.selector.appearance == Some(7174)
                && callback.item_on_target.is_none()
        })
        .ok_or("awake bear has no bare USE callback")?;
    assert!(awake.storage.is_empty());
    Ok(())
}

#[test]
fn qm48_mammoth_binds_live_drunk_action_and_source_storage() -> Result<(), String> {
    let callbacks = super::load()?;
    let callback = callbacks
        .iter()
        .find(|c| c.key == "oteryn:quest-callback/qm48/mammoth")
        .ok_or("missing live drunk mammoth action")?;
    assert!(callback.requires_live_drunk());
    assert_eq!(callback.quest, barbarian_mead::QUEST);
    assert_eq!(callback.selector.appearance, Some(7176));
    assert_eq!(callback.effects.transform, Some(7177));
    assert_eq!(callback.effects.reset_after_ms, Some(5_000));
    assert_eq!(callback.effects.magic_repeat_after_ms, Some(60_000));
    let stun = callbacks
        .iter()
        .find(|c| c.key == "oteryn:quest-callback/barbarian-test/stun-bear")
        .ok_or("missing bear stun action")?;
    for horn in [
        stun,
        callbacks
            .iter()
            .find(|row| row.key.ends_with("/fill-horn"))
            .ok_or("fill horn")?,
    ] {
        assert_eq!(horn.storage.len(), 1);
        let guard = &horn.storage[0];
        assert_eq!(
            (
                &*guard.track,
                guard.minimum,
                guard.maximum,
                guard.at_least,
                guard.set
            ),
            (barbarian_mead::TRACKS[0], -1, 8, true, -1)
        );
    }
    assert_eq!(stun.effects.reset_after_ms, Some(5_000));
    assert_eq!(callback.storage[0].track, barbarian_mead::TRACKS[0]);
    assert_eq!(
        (
            callback.storage[0].minimum,
            callback.storage[0].maximum,
            callback.storage[0].set
        ),
        (6, 6, 7)
    );
    assert_eq!(
        callback.storage[1].track,
        "oteryn:quest-progress/quest/u8_0/barbarian_test/mission03"
    );
    assert_eq!(callback.storage[1].set, 2);
    Ok(())
}

#[test]
fn barbarian_horn_loader_binds_donor_effects_at_the_targets() -> Result<(), String> {
    let callbacks = super::load()?;
    for (key, effect) in [
        ("qm48/mammoth", 33),
        ("barbarian-test/fill-horn", 13),
        ("barbarian-test/stun-bear", 32),
        ("barbarian-test/hug-bear", 33),
    ] {
        let key = format!("oteryn:quest-callback/{key}");
        let callback = callbacks.iter().find(|row| row.key == key).ok_or(&key)?;
        if callback.item_on_target.is_some() {
            let transition = super::primary_transition(callback)?;
            let loaded = crate::quest::loader::load_embedded_quest_state("horn")
                .map_err(|e| format!("{e:?}"))?;
            for stage in -1..=8 {
                let tracks = std::collections::BTreeMap::from([(
                    barbarian_mead::TRACKS[0].to_owned(),
                    stage,
                )]);
                let changes = loaded
                    .catalogue()
                    .evaluate(&transition, &tracks, 0)
                    .map_err(|e| format!("{key}: {e:?}"))?;
                assert!(changes.iter().all(|change| change.before == change.after));
            }
        }
        let magic = callback.effects.magic.as_ref().ok_or(&key)?;
        assert_eq!(magic.position, callback.selector.position, "{key}");
        assert_eq!(magic.effect, effect, "{key}");
    }
    Ok(())
}

#[test]
fn bear_hug_sets_mission_two_from_every_supported_value() -> Result<(), String> {
    let loaded = crate::quest::loader::load_embedded_quest_state("bear-hug")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let transition = catalogue
        .transition("oteryn:quest-callback/barbarian-test/hug-bear")
        .ok_or("missing bear hug")?;
    let mission = "oteryn:quest-progress/quest/u8_0/barbarian_test/mission02";
    for previous in [None, Some(-1), Some(0), Some(1), Some(2)] {
        let mut tracks = std::collections::BTreeMap::from([(barbarian_mead::TRACKS[0].into(), 4)]);
        if let Some(value) = previous {
            tracks.insert(mission.into(), value);
        }
        let changes = catalogue
            .evaluate(transition, &tracks, 0)
            .map_err(|e| format!("{e:?}"))?;
        assert!(changes.iter().any(|c| c.track == mission && c.after == 2));
        assert!(
            changes
                .iter()
                .any(|c| c.track == barbarian_mead::TRACKS[0] && c.after == 5)
        );
    }
    Ok(())
}

#[test]
fn sven_links_debits_bear_and_mammoth_to_barbarian_completion() -> Result<(), String> {
    use crate::quest::{loader, reward_callbacks};
    let loaded =
        loader::load_embedded_quest_state("barbarian-test").map_err(|err| format!("{err:?}"))?;
    let rewards = reward_callbacks::offered_for(loaded.catalogue())?;
    let sven = |suffix: &str| {
        rewards
            .iter()
            .find(|r| r.npc == "oteryn:npc.sven" && r.key.ends_with(suffix))
            .ok_or_else(|| format!("missing Sven {suffix} callback"))
    };
    let refill = sven("/sven-honeycomb")?;
    assert_eq!(refill.take[0].item, "oteryn:item.tibia.i5902");
    assert!(
        refill
            .storage
            .iter()
            .any(|change| change.track == barbarian_mead::TRACKS[3] && change.set == 0)
    );
    assert!(
        refill
            .storage
            .iter()
            .all(|change| change.track != barbarian_mead::TRACKS[2]),
        "Sven refills the barrel without resetting the saved streak"
    );
    assert_eq!(
        sven("/sven-mead-report")?
            .give
            .as_ref()
            .map(|gift| gift.item.as_str()),
        Some("oteryn:item.tibia.i7140")
    );
    assert!(sven("/sven-bear-report")?.storage.iter().any(|s| s.track
        == barbarian_mead::TRACKS[0]
        && (s.minimum, s.maximum, s.set) == (5, 5, 6)));
    let done = sven("/sven-mammoth-report")?;
    assert!(done.completes);
    assert_eq!(
        done.achievement.as_deref(),
        Some("oteryn:achievement/honorary_barbarian")
    );
    assert!(
        done.participants
            .iter()
            .flat_map(|p| &p.storage)
            .any(|s| s.track == barbarian_mead::TRACKS[0]
                && (s.minimum, s.maximum, s.set) == (7, 7, 8))
    );
    for suffix in ["fill-horn", "stun-bear", "hug-bear"] {
        let key = format!("oteryn:quest-callback/barbarian-test/{suffix}");
        assert!(
            super::load_for(loaded.catalogue())?
                .iter()
                .any(|c| c.key == key),
            "{key}"
        );
    }
    Ok(())
}

#[test]
fn sven_refill_preserves_published_ice_islands_saves() -> Result<(), String> {
    use crate::quest::{loader, npc_rules, published_quest_pins::hash};
    let loaded =
        loader::load_embedded_quest_state("barbarian-test").map_err(|err| format!("{err:?}"))?;
    for saved in [
        b"026ddacf9e11904f68123efbfaf0f8b19337ad6fd717809e2bf18e426d30a0ae",
        b"299b92c459921a7f30b4128518dc869fc7e7f6de3d50dbcf3be09ee05dcb44c0",
        b"2eb05dabef70f2009581381cb23fa2bd3c4cbd966b59dcc8fe36358587b0f9c0",
        b"825a74759b817bb6d3bf39bfb339748ef62a5e30d96d5d0e2b93022734a71a6f",
        b"8795c038873f036667b9c75335f73a80544b12e25fb72e7da15f90531c4e388d",
        b"b31bab1af5526262b5b0590cf13b3b99947d18fe0d40ff1fbbbf24189199fdea",
        b"fdaedce30df4cf940d0022e341e5c0e9be4025a17564ae8f0fed960e350cfe4e",
    ] {
        assert!(
            npc_rules::legacy_defaults(loaded.catalogue(), barbarian_mead::QUEST, &hash(saved))
                .is_some(),
            "preserve the saved Ice Islands definition {}",
            String::from_utf8_lossy(saved),
        );
    }
    Ok(())
}
