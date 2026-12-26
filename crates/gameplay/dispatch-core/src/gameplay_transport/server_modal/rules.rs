//! Core part of `gameplay_transport::server_modal::rules`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::bed_sleep::BedAccessEvidence;
use crate::durability::bed_sleep::BedUsePlacement;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::RuntimeScopeRefV1;
use crate::gameplay_transport::item_view::ItemKey;
use crate::map::overlay::TilePos;
use crate::map::view::placement_of;

#[derive(Clone, PartialEq, Eq)]
pub enum Selection {
    HirelingStore(super::store::Selection),
    HirelingRenameName(super::store::RenamePrompt),
    Bed(BedSelection),
    StaffWarning(String),
}

impl Selection {
    pub(super) fn same_request(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::HirelingStore(left), Self::HirelingStore(right)) => left.same_request(right),
            (Self::HirelingRenameName(left), Self::HirelingRenameName(right)) => {
                left.same_request(right)
            }
            _ => self == other,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct BedSelection {
    pub target: ItemKey,
    pub placement: BedUsePlacement,
    pub fence: CurrentCharacterItemFence,
    pub actor: ExactActorRef,
    pub access: BedAccessEvidence,
}

impl BedSelection {
    pub fn key(&self) -> Option<(RuntimeScopeRefV1, TilePos)> {
        let (head, _) = placement_of(self.placement.head.placement_key)?;
        Some((self.fence.runtime_scope, head))
    }

    pub fn reachable(&self, runtime: &ChannelRuntimeV1) -> bool {
        bed_target_reachable(runtime, self.actor, self.fence, self.target)
    }
}

pub fn bed_target_reachable(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    fence: CurrentCharacterItemFence,
    target: ItemKey,
) -> bool {
    let session = fence.game_session_id;
    let ItemKey::MapBase { placement_key, .. } = target else {
        return false;
    };
    let Some((part, _)) = placement_of(placement_key) else {
        return false;
    };
    super::super::house_transfer::current_house_actor(runtime, actor, session, fence)
        && runtime
            .house_actor_state(actor, session)
            .is_ok_and(|state| {
                super::super::bed_sleep_production::bed_part_reachable(state.position, part)
            })
}
