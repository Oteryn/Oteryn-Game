//! Read the original combat occurrence time for consumers such as Prey activity.
use super::{DamageSpellOwner, ExactActorRef, ScheduleList, SemanticTimeMicros};

impl DamageSpellOwner {
    /// Call only after the corresponding execution returned its successful receipt.
    /// A replay retains the first occurrence's time, so it cannot refresh activity.
    pub fn retained_activity_time(
        &self,
        issuer: ExactActorRef,
        list: ScheduleList,
        entry: usize,
    ) -> Option<SemanticTimeMicros> {
        self.casts
            .iter()
            .find(|memo| {
                memo.issuer == issuer
                    && memo.list == list
                    && memo.entry == entry
                    && memo.result.is_ok()
            })
            .map(|memo| memo.at)
    }

    #[cfg(feature = "test-support")]
    pub fn retained_attack_outcome_for_test(
        &self,
        issuer: ExactActorRef,
        entry: usize,
    ) -> Option<&super::SpellOutcome> {
        let Some(memo) = self.casts.iter().find(|memo| {
            memo.issuer == issuer && memo.list == ScheduleList::Attack && memo.entry == entry
        }) else {
            eprintln!("diag attack_cast entry={entry} memo=absent (never due or not retained)");
            return None;
        };
        if let Err(error) = &memo.result {
            eprintln!("diag attack_cast entry={entry} error={error:?}");
        }
        memo.result.as_ref().ok()
    }
}
