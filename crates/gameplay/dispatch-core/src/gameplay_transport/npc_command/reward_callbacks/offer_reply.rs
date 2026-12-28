//! The counters and waiting times a question row says from the saved quest copy.

use super::Offer;
use oteryn_gameplay_quests::quest::{QuestStateCatalogue, npc_rules::remaining_time};
use std::collections::BTreeMap;

impl Offer {
    /// `lines` with this row's saved counter and waiting time filled in.
    pub fn said(
        &self,
        lines: &[String],
        catalogue: &QuestStateCatalogue,
        tracks: &BTreeMap<String, i64>,
        now: Option<i64>,
    ) -> Vec<String> {
        let saved = |key: &str| {
            tracks
                .get(key)
                .copied()
                .or_else(|| catalogue.track(key).map(|track| track.initial))
                .unwrap_or_default()
        };
        let mut lines = lines.to_vec();
        if let Some(count) = &self.reply_count {
            let value = saved(&count.track);
            let missing = count.target.map_or(0, |target| (target - value).max(0));
            for line in &mut lines {
                *line = line
                    .replace("$count", &value.to_string())
                    .replace("$missing", &missing.to_string());
            }
        }
        if let Some(wait) = &self.reply_remaining {
            // Without a clock the whole wait is named, never a finished one.
            let gone = now.map_or(0, |now| now.saturating_sub(saved(&wait.track)).max(0));
            let left = i64::from(wait.seconds).saturating_sub(gone);
            let left = remaining_time(u64::try_from(left).unwrap_or_default());
            for line in &mut lines {
                *line = line.replace("$remaining", &left);
            }
        }
        lines
    }

    /// Every token of a line has the track that fills it.
    pub fn valid_reply_tokens(&self) -> bool {
        let count = self.reply_count.as_ref();
        self.reply.iter().chain(&self.failure_reply).all(|line| {
            (!line.contains("$count") || count.is_some())
                && (!line.contains("$missing") || count.is_some_and(|count| count.target.is_some()))
                && (!line.contains("$remaining") || self.reply_remaining.is_some())
        }) && count.is_none_or(|count| {
            !count.track.is_empty() && count.target.is_none_or(|target| target > 0)
        }) && self
            .reply_remaining
            .as_ref()
            .is_none_or(|wait| !wait.track.is_empty() && wait.seconds > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer(extra: &str, reply: &str) -> Result<Offer, serde_json::Error> {
        serde_json::from_str(&format!(
            r#"{{"npc":"oteryn:npc.fixture","keywords":["mission"],"topic":0,"next_topic":1,
                "storage":[],"reply":["{reply}"]{extra}}}"#
        ))
    }

    #[test]
    fn a_question_row_says_its_saved_counter_and_waiting_time() -> Result<(), String> {
        let loaded = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let said = |offer: &Offer, value: i64, now: Option<i64>| {
            let tracks = BTreeMap::from([("fixture/counter".to_owned(), value)]);
            offer.said(&offer.reply, loaded.catalogue(), &tracks, now)
        };
        let count = offer(
            r#","reply_count":{"track":"fixture/counter","target":7}"#,
            "You killed $count, $missing are left.",
        )
        .map_err(|error| error.to_string())?;
        assert!(count.valid_reply_tokens());
        assert_eq!(said(&count, 5, None), ["You killed 5, 2 are left."]);
        assert_eq!(said(&count, 9, None), ["You killed 9, 0 are left."]);

        let wait = offer(
            r#","reply_remaining":{"track":"fixture/counter","seconds":300}"#,
            "Come back in $remaining.",
        )
        .map_err(|error| error.to_string())?;
        assert!(wait.valid_reply_tokens());
        assert_eq!(said(&wait, 1_000, Some(1_060)), ["Come back in 4 minutes."]);
        assert_eq!(said(&wait, 1_000, None), ["Come back in 5 minutes."]);
        assert_eq!(said(&wait, 1_000, Some(9_000)), ["Come back in 0 seconds."]);
        Ok(())
    }

    #[test]
    fn a_token_without_its_track_is_refused() -> Result<(), serde_json::Error> {
        assert!(!offer("", "You killed $count.")?.valid_reply_tokens());
        assert!(!offer("", "Come back in $remaining.")?.valid_reply_tokens());
        assert!(
            !offer(
                r#","reply_count":{"track":"fixture/counter"}"#,
                "$missing are left."
            )?
            .valid_reply_tokens()
        );
        assert!(offer("", "It costs 5$.")?.valid_reply_tokens());
        Ok(())
    }
}
