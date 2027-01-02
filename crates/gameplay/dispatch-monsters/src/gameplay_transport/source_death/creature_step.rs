//! The real movement cohort keeps its place among retained native callbacks.

use std::sync::Arc;

pub enum SelectedStep {
    Movement(u64),
    Profile(Arc<oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::retained::PendingProfilePass>),
}
