//! Each cast rule observes its own interval between two distinct casts.
use super::{Member, RuleState};

impl RuleState {
    pub(super) fn all_hit(&mut self, members: &[Member], watched: &[String]) -> bool {
        let mut all = true;
        let mut current = Vec::new();
        for member in members {
            if member.health <= 0 || !watched.iter().any(|name| name == member.creature) {
                continue;
            }
            let prior = self
                .cast_hits
                .iter()
                .find(|(actor, _)| *actor == member.actor)
                .map_or(0, |(_, hits)| *hits);
            all &= member.hits > prior;
            current.push((member.actor, member.hits));
        }
        self.cast_hits = current;
        all && !self.cast_hits.is_empty()
    }
}
