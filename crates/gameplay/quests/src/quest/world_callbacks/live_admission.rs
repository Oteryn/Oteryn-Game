//! One transaction-bound Premium owner admits both historical and structured guards.
use super::Callback;
use crate::quest::QuestStateCatalogue;

impl Callback {
    pub fn requires_live_premium(&self) -> bool {
        self.requires_premium
            || self.premium_required
            || self.admission.as_ref().is_some_and(|guard| guard.premium)
    }

    /// Whether the quest writer reads Premium for this callback, from its own guards, its
    /// reward or its quest's admission. The caller then settles Premium delivery first: the
    /// writer never activates it inside its transaction and refuses on an empty latch.
    pub fn writer_reads_premium(&self, catalogue: Option<&QuestStateCatalogue>) -> bool {
        self.requires_live_premium()
            || self
                .item_reward()
                .as_ref()
                .is_some_and(|reward| reward.premium)
            || catalogue
                .and_then(QuestStateCatalogue::authored_bindings)
                .and_then(|bindings| bindings.quests.iter().find(|row| row.quest == self.quest))
                .and_then(|row| row.admission.as_ref())
                .is_some_and(|admission| {
                    admission.premium
                        && admission
                            .premium_at
                            .as_deref()
                            .is_none_or(|key| key == self.key)
                })
    }
}

#[cfg(test)]
#[path = "live_admission_tests.rs"]
mod tests;
