use oteryn_gameplay_dispatch_core::authority::AchievementNoticeObservation;
use oteryn_gameplay_dispatch_core::connection::{AccountAchievementsReply, AdmittedSession};
use oteryn_gameplay_durability::durability::{
    self, DurabilityRoot, character_authority::ReconciledCharacterAuthority,
};
use oteryn_gameplay_social::achievement_catalogue::{self, AccountAchievementsRequest};
use oteryn_protocol_oteryn::FoundationProtocolError;

pub async fn observe_current_achievement_facts(
    root: &DurabilityRoot,
    character: &ReconciledCharacterAuthority<'_, '_>,
    achievements: &achievement_catalogue::AchievementCatalogue,
    admitted: AdmittedSession,
    session_current: impl AsyncFn(AdmittedSession) -> bool,
) -> Option<AchievementNoticeObservation> {
    let controller = admitted.controller?;
    if !session_current(admitted).await {
        return None;
    }
    let current_character = root
        .read_current_character(character, admitted.item_fence?.character_id)
        .await
        .ok()?;
    if current_character.account_id.as_bytes() != &controller.account_id
        || current_character.world_id.as_bytes() != admitted.world_id.as_bytes()
    {
        return None;
    }
    let facts = root
        .read_account_achievements(
            character,
            controller.account_id,
            achievements.len().saturating_add(1),
        )
        .await
        .ok()?;
    let observation = notice_facts(achievements, &facts)?;
    // An account read is intentionally read-only. Recheck the exact controller after
    // that await so a replaced connection never publishes its successor's observations.
    session_current(admitted).await.then_some(observation)
}

pub async fn observe_account_achievement_notices(
    root: &DurabilityRoot,
    character: &ReconciledCharacterAuthority<'_, '_>,
    achievements: &achievement_catalogue::AchievementCatalogue,
    account_id: [u8; 16],
) -> Option<oteryn_protocol_oteryn::achievement_notices::AchievementWatermark> {
    let limit = achievements.len().saturating_add(1);
    let facts = root
        .read_account_achievements(character, account_id, limit)
        .await
        .ok()?;
    achievement_watermark(achievements, &facts)
}

pub async fn query_account_achievements(
    root: &DurabilityRoot,
    character: &ReconciledCharacterAuthority<'_, '_>,
    achievements: &achievement_catalogue::AchievementCatalogue,
    request: AccountAchievementsRequest,
    mut log: impl FnMut(&str),
) -> AccountAchievementsReply {
    let limit = achievements.len().saturating_add(1);
    match root
        .read_account_achievements(character, request.account_id, limit)
        .await
    {
        Ok(facts) => account_achievements_reply(achievements, &facts, &request, &mut log),
        Err(_) => AccountAchievementsReply::Rejected,
    }
}

/// Display contract §3.3, §4: the page of `facts`, encoded. A fact under a key the catalogue
/// lacks is an integrity fault: one operator event through `log` and `ACCOUNT_DATA_INTEGRITY`
/// (owner decision 2026-09-30). A malformed row or an overflow is a server fault (`REJECTED`, no
/// rows, no code); a row over its byte bounds fails closed with `PAYLOAD_LIMIT_EXCEEDED`. Nothing
/// is truncated.
pub fn account_achievements_reply(
    catalogue: &achievement_catalogue::AchievementCatalogue,
    facts: &[durability::account_achievement::EarnedAchievement],
    request: &AccountAchievementsRequest,
    log: &mut dyn FnMut(&str),
) -> AccountAchievementsReply {
    use oteryn_protocol_oteryn::account_achievements::{
        AccountAchievementsError, encode_account_achievements_result,
    };
    let result = match catalogue.answer_account_achievements(facts, request, log) {
        Ok(result) => result,
        Err(error) => {
            return error.protocol_error().map_or(
                AccountAchievementsReply::Rejected,
                AccountAchievementsReply::Terminal,
            );
        }
    };
    match encode_account_achievements_result(&result) {
        Ok(payload) => AccountAchievementsReply::Page(payload),
        Err(AccountAchievementsError::LimitExceeded) => {
            AccountAchievementsReply::Terminal(FoundationProtocolError::PayloadLimitExceeded)
        }
        Err(AccountAchievementsError::Malformed) => AccountAchievementsReply::Rejected,
    }
}

/// ACHIEVEMENT-0 §5: the watermark of the account's facts (the display contract's `fact_count`
/// and `total_points`); `None` for a key the catalogue lacks.
pub fn achievement_watermark(
    catalogue: &achievement_catalogue::AchievementCatalogue,
    facts: &[durability::account_achievement::EarnedAchievement],
) -> Option<oteryn_protocol_oteryn::achievement_notices::AchievementWatermark> {
    let page = catalogue.account_achievements_page(facts, 0).ok()?;
    Some(
        oteryn_protocol_oteryn::achievement_notices::AchievementWatermark {
            fact_count: page.fact_count,
            total_points: page.total_points,
        },
    )
}

/// Names and the complete watermark come from the same bounded fact read. Timestamps are
/// deliberately not cursors: two grants may share a millisecond or commit out of time order.
fn notice_facts(
    catalogue: &achievement_catalogue::AchievementCatalogue,
    facts: &[durability::account_achievement::EarnedAchievement],
) -> Option<AchievementNoticeObservation> {
    if facts.len() > catalogue.len() {
        return None;
    }
    let watermark = achievement_watermark(catalogue, facts)?;
    let mut keys = std::collections::BTreeSet::new();
    let mut notices = Vec::with_capacity(facts.len());
    for fact in facts {
        if !keys.insert(&fact.achievement_key) {
            return None;
        }
        let row = catalogue
            .account_achievements_page(std::slice::from_ref(fact), 0)
            .ok()?
            .rows
            .into_iter()
            .next()?;
        notices.push(
            oteryn_protocol_oteryn::achievement_notices::AchievementEarned {
                key: row.key,
                name: row.name,
                watermark,
            },
        );
    }
    Some(AchievementNoticeObservation {
        watermark,
        facts: Some(notices),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use durability::account_achievement::EarnedAchievement;

    #[test]
    fn p11_notice_facts_use_catalogue_metadata_without_a_timestamp_cursor()
    -> Result<(), Box<dyn std::error::Error>> {
        let catalogue = achievement_catalogue::AchievementCatalogue::embedded()
            .map_err(|error| format!("{error:?}"))?;
        let mut facts = [
            EarnedAchievement {
                achievement_key: "oteryn:achievement/here_fishy_fishy".into(),
                earned_at_unix_ms: 1_234,
            },
            EarnedAchievement {
                achievement_key: "oteryn:achievement/skin_deep".into(),
                earned_at_unix_ms: 1_234,
            },
        ];
        let same_time = notice_facts(&catalogue, &facts).ok_or("same-time facts")?;
        assert_eq!(same_time.watermark.fact_count, 2);
        assert_eq!(same_time.watermark.total_points, 5);
        let names: Vec<_> = same_time
            .facts
            .as_ref()
            .ok_or("complete facts")?
            .iter()
            .map(|fact| fact.name.as_str())
            .collect();
        assert_eq!(names, ["Here, Fishy Fishy!", "Skin-Deep"]);
        facts[1].earned_at_unix_ms = 1;
        assert_eq!(
            notice_facts(&catalogue, &facts),
            Some(same_time),
            "a later observation can contain an older timestamp"
        );
        assert!(notice_facts(&catalogue, &[facts[0].clone(), facts[0].clone()]).is_none());
        facts[1].achievement_key = "oteryn:achievement/not_in_the_catalogue".into();
        assert!(
            notice_facts(&catalogue, &facts).is_none(),
            "an unknown key cannot silently understate the watermark"
        );
        Ok(())
    }
}
