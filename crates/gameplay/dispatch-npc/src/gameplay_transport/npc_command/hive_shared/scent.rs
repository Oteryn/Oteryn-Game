use super::quest_dialogue::{Choice, Topic};
use crate::durability::DurabilityError;
use crate::gameplay_transport::npc_command::dialogue::events::TEXT as LINES;
use oteryn_gameplay_quests::quest::hive_access::{BUY, FAVOUR};
use oteryn_gameplay_quests::quest::shared_world_progress::ACCESS_COST;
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
        "yes" if offered => (Some(BUY.into()), Topic::default(), LINES.scent_treated),
        "no" if offered => (None, Topic::default(), LINES.decline),
        _ if offer_keyword(text) => {
            if tracks.get(FAVOUR).copied().unwrap_or(0) < ACCESS_COST {
                (None, Topic::default(), LINES.scent_points)
            } else if !hive_open? {
                (None, Topic::default(), LINES.scent_closed)
            } else {
                (
                    None,
                    Topic {
                        value: Some(BUY.into()),
                        ..Topic::default()
                    },
                    LINES.scent_offer,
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

#[cfg(test)]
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
        for stage in [Ok(true), Err(DurabilityError::RootNotReady)] {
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
