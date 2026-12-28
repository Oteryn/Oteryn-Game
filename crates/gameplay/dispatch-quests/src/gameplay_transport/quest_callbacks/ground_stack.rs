//! Read the same Channel overlay used by native movement and pickup.

use crate::content::item_ref::ItemDefinitionIndex;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::boot::BundleMap;
use crate::map::overlay::ChannelOverlay;
#[cfg(any(test, feature = "test-support"))]
use crate::map::overlay::TilePos;
use crate::map::overlay::quest_ground::snapshot;
use crate::map::view::MapFacts;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::tile;
use oteryn_gameplay_quests::quest::ground_stack::{
    GroundStackRequirement, GroundStackSnapshot, StackItemRequirement, match_readset,
};
use oteryn_gameplay_quests::quest::world_callbacks::ground::GroundStackObserved;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position, WorldRequirement};

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Advice for a fresh ambiguous USE, never a replacement for either durable
    /// Ground participant. All candidates see one immutable, currently pinned read.
    pub async fn retain_ground_candidates(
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
                oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index(
                    &runtime,
                    self.active_generation,
                )
            else {
                return false;
            };
            index
        };
        // Only the lane is retained across the bounded owner read, not a runtime
        // or spell-state guard. The caller keeps that lane through final admission.
        let Some(ground) = self.host.loop_ground(map.overlay.base(), Some(index)).await else {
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
            oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index(
                &runtime,
                self.active_generation,
            )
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

    pub fn ground_requirements_match(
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
            oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index(
                runtime,
                self.active_generation,
            )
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

pub fn requirements_match(
    overlay: &ChannelOverlay,
    facts: &impl MapFacts,
    requirements: &[WorldRequirement],
    index: &ItemDefinitionIndex,
    ordinal: &impl Fn(&[u8; 16]) -> Option<u64>,
) -> bool {
    ordered_requirements_match(requirements, index, &|position, count| {
        snapshot(overlay, facts, tile(position), count, ordinal)
    })
}

pub fn ordered_requirements_match(
    requirements: &[WorldRequirement],
    index: &ItemDefinitionIndex,
    observe: &impl Fn(Position, usize) -> Option<GroundStackSnapshot>,
) -> bool {
    let mut required = Vec::new();
    let mut observed = Vec::new();
    for requirement in requirements {
        let Some(stack) = &requirement.ground_stack else {
            continue;
        };
        let Some(snapshot) = observe(requirement.position, stack.len()) else {
            return false;
        };
        let mut items = Vec::with_capacity(stack.len());
        for item in stack {
            let Some(revision) = index.revision(&item.item) else {
                return false;
            };
            items.push(StackItemRequirement {
                item: item.item.clone(),
                revision: revision.into(),
                quantity: item.count,
            });
        }
        required.push(GroundStackRequirement {
            position: requirement.position,
            items,
        });
        observed.push(snapshot);
    }
    required.is_empty() || matches!(match_readset(&required, &observed), Ok(Some(_)))
}

pub fn advisory_requirements_match(
    requirements: &[WorldRequirement],
    index: &ItemDefinitionIndex,
    observe: &impl Fn(Position, usize) -> Option<GroundStackSnapshot>,
) -> bool {
    ordered_requirements_match(requirements, index, observe)
        && requirements.iter().all(|requirement| {
            let Some(required) = &requirement.ground else {
                return true;
            };
            let Some(observed) = observe(requirement.position, required.stacks.len()) else {
                return false;
            };
            if observed.position != requirement.position {
                return false;
            }
            let observed: Vec<_> = observed
                .entries
                .iter()
                .map(|entry| GroundStackObserved {
                    instance: entry.instance,
                    item: &entry.item,
                    revision: &entry.revision,
                    quantity: u64::from(entry.quantity),
                    ordinal: Some(entry.ordinal),
                })
                .collect();
            required.matches(&observed)
        })
}

#[cfg(any(test, feature = "test-support"))]
pub fn matches(
    overlay: &ChannelOverlay,
    facts: &impl MapFacts,
    pos: TilePos,
    required: &[oteryn_gameplay_quests::quest::world_callbacks::GroundStackEntry],
) -> bool {
    let mut records: Vec<_> = required
        .iter()
        .map(|item| [&*item.item, "definition-r1"])
        .collect();
    records.sort_unstable();
    records.dedup();
    let Ok(index) = ItemDefinitionIndex::decode(
        &serde_json::to_vec(&serde_json::json!({
            "schema": "OTERYN_NATIVE_ITEM_KEYS/v1", "records": records,
        }))
        .unwrap_or_default(),
    ) else {
        return false;
    };
    requirements_match(
        overlay,
        facts,
        &[WorldRequirement {
            hidden: false,
            ground: None,
            position: Position {
                x: pos.x,
                y: pos.y,
                floor: pos.floor,
            },
            appearance: 100,
            ground_stack: Some(required.to_vec()),
        }],
        &index,
        &|id| Some(u64::from(id[0])),
    )
}
