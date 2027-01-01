use super::*;

#[test]
fn event_minigame_scoring_caps_awards_and_enforces_cooldown() {
    let mut score = Scorecard::default();
    let play = Action::Score {
        activity: 1,
        hits: 2,
        points: 5,
        max_awards: 1,
        cooldown_seconds: 15,
        currency: Currency::Reward,
    };
    let channel = [1; 16];
    assert!(!score.apply(play, channel, 100));
    assert!(score.apply(Action::Join {}, channel, 100));
    assert!(score.apply(play, channel, 100));
    assert!(!score.apply(play, channel, 114));
    assert_eq!(score.festive_points, 0);
    assert!(score.apply(play, channel, 115));
    assert!(!score.apply(play, channel, 130));
    assert_eq!(score.festive_points, 5);
}

#[test]
fn event_minigame_feast_spends_entry_and_settles_once_in_its_channel()
-> Result<(), serde_json::Error> {
    let mut score = Scorecard::default();
    let channel = [1; 16];
    let enter = Action::EnterFeast {
        cost: 10,
        duration_seconds: 7200,
    };
    let settle = Action::Settle {
        phase: 1,
        points: 100,
    };
    assert!(score.apply(Action::Join {}, channel, 100));
    assert!(!score.apply(enter, channel, 100));
    assert!(score.apply(
        Action::Score {
            activity: 1,
            hits: 1,
            points: 10,
            max_awards: 1,
            cooldown_seconds: 0,
            currency: Currency::Entry,
        },
        channel,
        100,
    ));
    assert!(score.apply(enter, channel, 100));
    assert_eq!(score.entry_points, 0);
    assert!(!score.apply(settle, channel, 101));
    let step = Action::FeastStep { phase: 0, hits: 2 };
    assert!(!score.apply(step, [2; 16], 102));
    assert!(!score.apply(step, channel, 7300));
    assert!(score.apply(step, channel, 103));
    assert!(!score.apply(settle, channel, 103));
    assert!(score.apply(step, channel, 104));
    // A fresh owner can read the same stored state after a restart.
    let mut reloaded: Scorecard = serde_json::from_slice(&serde_json::to_vec(&score)?)?;
    assert!(reloaded.apply(settle, channel, 105));
    assert!(!reloaded.apply(settle, channel, 105));
    assert_eq!(reloaded.festive_points, 100);
    Ok(())
}

#[test]
fn event_minigame_occurrence_stays_stable_across_server_saves() {
    let policy = Policy {
        event: "orcsoberfest".into(),
        quest: "oteryn:quest.authored.orcsoberfest".into(),
        months: vec![3, 10],
        weekday: 5,
        week: 2,
        action: Action::Join {},
    };
    // 2026-10-09 through 2026-10-15; 16 October starts a new off-season save.
    assert_eq!(occurrence_day(&policy, 10, 8, 4), None);
    assert_eq!(occurrence_day(&policy, 10, 9, 5), Some(9));
    assert_eq!(occurrence_day(&policy, 10, 15, 4), Some(9));
    assert_eq!(occurrence_day(&policy, 10, 16, 5), None);
    assert_eq!(occurrence_day(&policy, 3, 13, 5), Some(13));
    assert_eq!(occurrence_day(&policy, 9, 11, 5), None);
}

#[test]
fn event_minigame_selected_feast_policy_requires_every_phase() -> Result<(), String> {
    use oteryn_gameplay_quests::quest::world_callbacks;

    const PREFIX: &str = "oteryn:quest-callback/orcsoberfest/";
    let mut callback = world_callbacks::load()?
        .into_iter()
        .find(|callback| callback.key == format!("{PREFIX}ferry"))
        .ok_or("ferry binding")?;
    let mut action = |name| {
        callback.key = format!("{PREFIX}{name}");
        policy(&callback)?
            .map(|rule| rule.action)
            .ok_or_else(|| format!("missing {name}"))
    };
    let channel = [1; 16];
    let now = 1_000;
    let mut score = Scorecard::default();
    assert!(score.apply(action("ferry")?, channel, now));
    let enter = action("feeding-grounds")?;
    let Action::EnterFeast { cost, .. } = enter else {
        return Err("entry policy".into());
    };
    let grinder = action("schnitzel-grinder")?;
    for _ in 0..cost {
        assert!(!score.apply(enter, channel, now));
        assert!(score.apply(grinder, channel, now));
    }
    assert!(score.apply(enter, channel, now));
    let reward = action("feast-treasure")?;
    for name in ["feast-ingredients", "feast-elementals", "feast-calming"] {
        let step = action(name)?;
        let Action::FeastStep { hits, .. } = step else {
            return Err("feast phase policy".into());
        };
        for _ in 0..hits {
            assert!(!score.apply(reward, channel, now));
            assert!(score.apply(step, channel, now));
        }
    }
    assert!(score.apply(reward, channel, now));
    assert!(!score.apply(reward, channel, now));
    assert_eq!(score.festive_points, 100);
    assert_eq!(score.entry_points, 0);
    Ok(())
}
