#[cfg(test)]
use super::*;
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::account_achievement::{AccountAchievementReadError, EarnedAchievement};

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::composed_admission::achievements::read_achievement_page;

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::composed_admission::achievements::notice_facts;

#[tokio::test]
async fn achievement_page_retries_busy_checkout_but_stops_on_authority_rejection() {
    let budget = AdmissionRetryBudget::for_command_with_optional_root(None);
    let mut attempts = 0;
    let result = read_achievement_page(&budget, async || {
        attempts += 1;
        if attempts == 1 {
            return Err(crate::durability::DurabilityError::RootNotReady.into());
        }
        Err(AccountAchievementReadError::AuthorityRejected)
    })
    .await;
    assert!(matches!(
        result,
        Err(AccountAchievementReadError::AuthorityRejected)
    ));
    assert_eq!(attempts, 2);
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

    #[test]
    fn p11_notice_facts_use_catalogue_metadata_without_a_timestamp_cursor()
    -> Result<(), Box<dyn std::error::Error>> {
        let catalogue = crate::achievement_catalogue::AchievementCatalogue::embedded()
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
