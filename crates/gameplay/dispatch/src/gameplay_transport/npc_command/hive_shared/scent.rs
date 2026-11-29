use super::quest_dialogue::{Choice, Topic};
use oteryn_gameplay_quests::quest::hive_access::{BUY, FAVOUR};
use std::collections::BTreeMap;

pub(super) fn select(text: &str, topic: &Topic, tracks: &BTreeMap<String, i64>) -> Option<Choice> {
    let offered = topic.value.as_deref() == Some(BUY);
    let (transition, next_topic, reply) = match text {
        "yes" if offered => (
            Some(BUY.into()),
            Topic::default(),
            "Your scent will last seven days. You can always leave the inner rooms.",
        ),
        "no" if offered => (None, Topic::default(), "Very well."),
        "reward" | "rewards" | "pheromone" | "pheromones" | "pheronome" | "permit" => {
            if tracks.get(FAVOUR).copied().unwrap_or(0) < 50 {
                (
                    None,
                    Topic::default(),
                    "Complete missions to earn fifty Favour Points before buying the seven-day scent.",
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
        _ => return None,
    };
    Some(Choice {
        transition,
        next_topic: Some(next_topic),
        reply: vec![reply.into()],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hive_scent_requires_an_offer_and_confirmation() -> Result<(), &'static str> {
        let tracks = BTreeMap::from([(FAVOUR.into(), 50)]);
        let idle = Topic::default();
        assert!(select("yes", &idle, &tracks).is_none());
        for keyword in ["reward", "pheromone", "pheromones", "pheronome", "permit"] {
            let offer = select(keyword, &idle, &tracks).ok_or("missing Hive scent offer")?;
            assert_eq!(offer.transition, None);
            let pending = offer.next_topic.ok_or("missing confirmation topic")?;
            let decline = select("no", &pending, &tracks).ok_or("missing decline")?;
            assert_eq!(decline.transition, None);
            assert_eq!(decline.next_topic, Some(idle.clone()));
            let confirm = select("yes", &pending, &tracks).ok_or("missing confirmation")?;
            assert_eq!(confirm.transition.as_deref(), Some(BUY));
            assert_eq!(confirm.next_topic, Some(idle.clone()));
        }
        let insufficient = select("reward", &idle, &BTreeMap::new()).ok_or("missing refusal")?;
        assert_eq!(insufficient.transition, None);
        assert_eq!(insufficient.next_topic, Some(idle));
        Ok(())
    }
}
