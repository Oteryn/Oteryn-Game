//! Read the same Channel overlay used by native movement and pickup.
use super::*;
use crate::map::overlay::quest_ground::snapshot;
use oteryn_gameplay_dispatch_questcb::ground_stack::{
    advisory_requirements_match, requirements_match,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Advice for a fresh ambiguous USE, never a replacement for either durable
    /// Ground participant. All candidates see one immutable, currently pinned read.
    pub(super) async fn retain_ground_candidates(
        &self,
        permit: &SpellLanePermit,
        map: &BundleMap,
        candidates: &mut Vec<&Callback>,
    ) -> bool {
        let index = {
            let runtime = self.runtime.lock().await;
            if permit
                .check_scope(runtime.binding().runtime_scope())
                .is_err()
            {
                return false;
            }
            let Some(index) =
                super::super::item_ref_admission::pinned_index(&runtime, self.active_generation)
            else {
                return false;
            };
            index
        };
        // Only the lane is retained across the bounded owner read, not a runtime
        // or spell-state guard. The caller keeps that lane through final admission.
        let Some(ground) =
            super::super::loop_move::loop_ground(self, map.overlay.base(), Some(index)).await
        else {
            return false;
        };
        let runtime = self.runtime.lock().await;
        if permit
            .check_scope(runtime.binding().runtime_scope())
            .is_err()
            || !self
                .states
                .loop_ground
                .current_for(&runtime, map.overlay.base())
                .is_some_and(|current| std::sync::Arc::ptr_eq(&current, &ground))
        {
            return false;
        }
        let Some(index) =
            super::super::item_ref_admission::pinned_index(&runtime, self.active_generation)
        else {
            return false;
        };
        candidates.retain(|callback| {
            advisory_requirements_match(&callback.world_requirements, index, &|position, count| {
                snapshot(ground.overlay(), &map.facts, tile(position), count, &|id| {
                    ground.ground_ordinal(id)
                })
            })
        });
        true
    }

    pub(super) fn ground_requirements_match(
        &self,
        runtime: &ChannelRuntimeV1,
        map: &BundleMap,
        callback: &Callback,
    ) -> bool {
        if !callback
            .world_requirements
            .iter()
            .any(|r| r.ground_stack.is_some())
        {
            return true;
        }
        let Some(ground) = self
            .states
            .loop_ground
            .current_for(runtime, map.overlay.base())
        else {
            return false;
        };
        let Some(index) =
            super::super::item_ref_admission::pinned_index(runtime, self.active_generation)
        else {
            return false;
        };
        requirements_match(
            ground.overlay(),
            &map.facts,
            &callback.world_requirements,
            index,
            &|id| ground.ground_ordinal(id),
        )
    }
}
