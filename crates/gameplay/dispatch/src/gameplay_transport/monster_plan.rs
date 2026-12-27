//! Runs [`CreaturePlanner`] on the Tokio worker pool, beside the Channel owner.
//!
//! A turn leaves at most one set of questions behind and goes on. A bounded number of tasks
//! answers it in batches of neighbours. A later turn takes the answers when all are there; until
//! then it runs without them, and it never waits. A set that takes too long is given up: its
//! unread batches are dropped and the next turn asks afresh. Tasks hold copies and shared
//! immutable content, no guard and no connection.

pub use oteryn_gameplay_dispatch_core::gameplay_transport::monster_plan::MonsterPlanning;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_plan::MonsterPlans;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_plan::planning_in_force;
pub use oteryn_gameplay_dispatch_monsters::gameplay_transport::monster_plan::set_monster_planning;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setting_is_kept_within_its_bounds() {
        let planning = |batch, tasks| MonsterPlanning { batch, tasks };
        assert_eq!(planning(0, 0).bounded(), planning(1, 1));
        assert_eq!(planning(40, 3).bounded(), planning(40, 3));
        assert_eq!(
            planning(8, 1_000).bounded(),
            planning(8, MonsterPlanning::MOST_TASKS)
        );
        let default = MonsterPlanning::default();
        assert_eq!(default.bounded(), default);
    }

    #[test]
    fn a_channel_nobody_drives_plans_nothing_beside_itself() {
        let mut plans = MonsterPlans::default();
        assert!(!plans.live && plans.idle());
        assert!(plans.take().is_none());
        plans.go_live();
        assert!(plans.live);
    }
}
