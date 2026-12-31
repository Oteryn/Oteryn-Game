//! Shared civic election rules. Character debits and election credit join one durable receipt.
use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Deserialize)]
pub struct Ballot {
    pub transition: String,
    pub topic: String,
    pub choice: String,
    pub amount: i64,
}

#[derive(Deserialize)]
pub struct Route {
    pub transition: String,
    pub topic: String,
    pub choice: String,
}

#[derive(Deserialize)]
pub struct Topic {
    pub key: String,
    pub rank: i64,
    pub choices: Vec<String>,
}

#[derive(Deserialize)]
pub struct Rank {
    pub title: String,
    pub threshold: i64,
    pub transition: String,
}

#[derive(Deserialize)]
pub struct Election {
    pub key: String,
    period_seconds: i64,
    pub quest: String,
    pub npc: String,
    pub rights: String,
    pub rank_track: String,
    pub spent_track: String,
    pub journal_track: String,
    pub journal_transition: String,
    pub ballots: Vec<Ballot>,
    pub routes: Vec<Route>,
    pub topics: Vec<Topic>,
    pub ranks: Vec<Rank>,
}

pub fn rathleton() -> Option<&'static Election> {
    static ELECTION: OnceLock<Option<Election>> = OnceLock::new();
    ELECTION
        .get_or_init(|| {
            serde_json::from_str(include_str!(
                "../../../../../content/encounters/world-changes/rathleton-civic.json"
            ))
            .ok()
        })
        .as_ref()
}

impl Election {
    pub fn ballot(&self, transition: &str) -> Option<&Ballot> {
        self.ballots
            .iter()
            .find(|ballot| ballot.transition == transition)
    }

    pub fn route(&self, transition: &str) -> Option<&Route> {
        self.routes
            .iter()
            .find(|route| route.transition == transition)
    }

    pub fn promotion(&self, rank: i64, spent: i64) -> Option<&Rank> {
        self.ranks
            .get(usize::try_from(rank).ok()?)
            .filter(|next| spent >= next.threshold)
    }

    pub fn period(&self, unix_seconds: i64) -> Option<i64> {
        (self.period_seconds > 0 && unix_seconds >= 0).then(|| unix_seconds / self.period_seconds)
    }

    pub fn winner<'a>(
        &'a self,
        topic: &str,
        totals: &[(String, String, i64)],
        fallback: Option<&'a str>,
    ) -> Option<&'a str> {
        let topic = self.topics.iter().find(|entry| entry.key == topic)?;
        let mut choices = topic.choices.iter().map(|choice| {
            let total = totals
                .iter()
                .find(|(key, option, _)| key == &topic.key && option == choice)
                .map_or(0, |(_, _, value)| *value);
            (choice.as_str(), total)
        });
        let (mut winner, mut highest) = choices.next()?;
        for (choice, total) in choices {
            if total > highest {
                (winner, highest) = (choice, total);
            }
        }
        if highest > 0 { Some(winner) } else { fallback }
    }
}

/// The pinned donors rotate the dungeon while there is no elected result.
pub fn rathleton_dungeon_fallback(unix_seconds: i64) -> &'static str {
    match unix_seconds.div_euclid(86400).rem_euclid(7) {
        2 | 4 => "minotaur", // Saturday and Monday
        6 => "golem",        // Wednesday
        _ => "wrath",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civic_election_uses_previous_period_and_deterministic_ties() -> Result<(), String> {
        let election = rathleton().ok_or("Rathleton election")?;
        assert_eq!(election.period(14 * 86400 - 1), Some(0));
        assert_eq!(election.period(14 * 86400), Some(1));
        assert_eq!(election.period(-1), None);
        let mut totals = vec![
            ("shortcut".into(), "minotaur".into(), 2),
            ("shortcut".into(), "fungi".into(), 2),
            ("dungeon".into(), "minotaur".into(), 500),
        ];
        assert_eq!(election.winner("shortcut", &totals, None), Some("minotaur"));
        assert_eq!(
            election.winner("shortcut", &totals, Some("fungi")),
            Some("minotaur")
        );
        totals[1].2 += 1;
        assert_eq!(election.winner("shortcut", &totals, None), Some("fungi"));
        assert_eq!(election.winner("boss", &totals, None), None);
        assert_eq!(rathleton_dungeon_fallback(6 * 86400), "golem");
        Ok(())
    }

    #[test]
    fn civic_election_promotes_one_rank_at_a_time_from_spent_votes() -> Result<(), String> {
        let election = rathleton().ok_or("Rathleton election")?;
        for (rank, next) in (0..).zip(&election.ranks) {
            assert!(election.promotion(rank, next.threshold - 1).is_none());
            assert_eq!(
                election.promotion(rank, 500).map(|r| r.title.as_str()),
                Some(next.title.as_str())
            );
        }
        assert!(election.promotion(4, 500).is_none());
        Ok(())
    }
}
