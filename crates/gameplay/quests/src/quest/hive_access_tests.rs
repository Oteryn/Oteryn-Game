use super::*;

const COSTUME_CLAIMS: &str = "oteryn:quest-progress/hive/insectoid-claims";

#[test]
fn hive_costume_room_claims_have_cumulative_thresholds_and_once_only_rewards() -> Result<(), String>
{
    let callbacks = super::super::world_callbacks::load()?;
    let catalogue = super::super::loader::load_embedded_quest_state("hive-outfits")
        .map_err(|error| format!("{error:?}"))?;
    let claims: Vec<_> = callbacks
        .iter()
        .filter(|callback| callback.quest == INSECTOID_QUEST)
        .collect();
    assert_eq!(claims.len(), 3);
    for (index, (claim, threshold)) in claims.into_iter().zip([300, 500, 1000]).enumerate() {
        assert_eq!(costume_claim_requirement(&claim.key), Some(threshold));
        assert!(claim.requires_world_admission && claim.requires_live_premium());
        assert_eq!(claim.storage[0].track, COSTUME_CLAIMS);
        assert_eq!(claim.storage[0].minimum, index as i64);
        assert_eq!(claim.storage[0].maximum, index as i64);
        assert_eq!(claim.storage[0].set, index as i64 + 1);
        assert_eq!(claim.completes, index == 2);
        assert_eq!(claim.achievements.len(), usize::from(index == 2));
        assert_eq!(
            claim
                .effects
                .outfit_reward
                .as_ref()
                .ok_or("outfit reward")?
                .addons,
            index as u8
        );
        let state = catalogue.catalogue();
        let transition = state.transition(&claim.key).ok_or("lowered claim")?;
        let before = std::collections::BTreeMap::from([(COSTUME_CLAIMS.into(), index as i64)]);
        let changes = state
            .evaluate(transition, &before, 0)
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(changes[0].after, index as i64 + 1);
        let after = std::collections::BTreeMap::from([(COSTUME_CLAIMS.into(), changes[0].after)]);
        assert_eq!(
            state.evaluate(transition, &after, 0),
            Err(super::super::QuestRefusal::StageMismatch)
        );
    }
    let log = super::super::log::loader::load_embedded_quest_log(&catalogue)?;
    assert!(
        log.content
            .active()
            .quests()
            .iter()
            .any(|quest| quest.key == INSECTOID_QUEST)
    );
    let sources: Vec<_> = war_experience_sources().map(|(_, points)| points).collect();
    assert_eq!(sources, [1, 1, 1, 1, 2, 2]);
    assert_eq!(costume_claim_requirement(&gate_key(0)), None);
    assert!(!permit_valid(100, 100 + DURATION_SECONDS));
    Ok(())
}
