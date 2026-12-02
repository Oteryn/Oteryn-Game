use super::quest_dialogue::{Choice, Topic};
use crate::durability::DurabilityError;
use oteryn_gameplay_quests::quest::hive_access::{BUY, FAVOUR};
use std::collections::BTreeMap;

pub(super) fn offer_keyword(text: &str) -> bool {
    matches!(
        text,
        "reward" | "rewards" | "pheromone" | "pheromones" | "pheronome" | "permit"
    )
}

pub(super) fn select(
    text: &str,
    topic: &Topic,
    tracks: &BTreeMap<String, i64>,
    hive_open: Result<bool, DurabilityError>,
) -> Result<Option<Choice>, DurabilityError> {
    let offered = topic.value.as_deref() == Some(BUY);
    let (transition, next_topic, reply) = match text {
        "yes" if offered => (
            Some(BUY.into()),
            Topic::default(),
            "Your scent will last seven days. You can always leave the inner rooms.",
        ),
        "no" if offered => (None, Topic::default(), "Very well."),
        _ if offer_keyword(text) => {
            if tracks.get(FAVOUR).copied().unwrap_or(0) < 50 {
                (
                    None,
                    Topic::default(),
                    "Complete missions to earn fifty Favour Points before buying the seven-day scent.",
                )
            } else if !hive_open? {
                (
                    None,
                    Topic::default(),
                    "I can only treat your scent once the Hive starts opening.",
                )
            } else {
                (
                    None,
                    Topic {
                        value: Some(BUY.into()),
                        ..Topic::default()
                    },
                    "For fifty Favour Points, your scent will let you pass the open Hive gates for seven days. Do you want the treatment?",
                )
            }
        }
        _ => return Ok(None),
    };
    Ok(Some(Choice {
        transition,
        next_topic: Some(next_topic),
        reply: vec![reply.into()],
    }))
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

    #[test]
    fn hive_scent_requires_an_offer_and_confirmation() -> Result<(), Box<dyn std::error::Error>> {
        let tracks = BTreeMap::from([(FAVOUR.into(), 50)]);
        let idle = Topic::default();
        assert!(select("yes", &idle, &tracks, Ok(true))?.is_none());
        for keyword in [
            "reward",
            "rewards",
            "pheromone",
            "pheromones",
            "pheronome",
            "permit",
        ] {
            let offer =
                select(keyword, &idle, &tracks, Ok(true))?.ok_or("missing Hive scent offer")?;
            assert_eq!(offer.transition, None);
            let pending = offer.next_topic.ok_or("missing confirmation topic")?;
            let decline = select("no", &pending, &tracks, Ok(true))?.ok_or("missing decline")?;
            assert_eq!(decline.transition, None);
            assert_eq!(decline.next_topic, Some(idle.clone()));
            let confirm =
                select("yes", &pending, &tracks, Ok(true))?.ok_or("missing confirmation")?;
            assert_eq!(confirm.transition.as_deref(), Some(BUY));
            assert_eq!(confirm.next_topic, Some(idle.clone()));
        }
        for stage in [Ok(true), Err(DurabilityError::RootUnavailable)] {
            let insufficient =
                select("reward", &idle, &BTreeMap::new(), stage)?.ok_or("missing refusal")?;
            assert_eq!(insufficient.transition, None);
            assert_eq!(insufficient.next_topic, Some(idle.clone()));
        }
        let closed =
            select("reward", &idle, &tracks, Ok(false))?.ok_or("missing closed-Hive reply")?;
        assert_eq!(closed.transition, None);
        assert_eq!(closed.next_topic, Some(idle));
        assert_eq!(
            closed.reply,
            ["I can only treat your scent once the Hive starts opening."]
        );
        Ok(())
    }
}
