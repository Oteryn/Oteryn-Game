//! Core part of `gameplay_transport::server_modal::rules`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::actor_is_current;
use crate::durability::bed_sleep::BedAccessEvidence;
use crate::durability::bed_sleep::BedUsePlacement;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::RuntimeScopeRefV1;
use crate::gameplay_transport::AdmissionOwners;
use crate::gameplay_transport::connection::AdmittedSession;
use crate::gameplay_transport::item_view::ItemKey;
use crate::map::overlay::TilePos;
use crate::map::view::placement_of;
use oteryn_protocol_oteryn::server_modal::CAPABILITY_SERVER_MODAL_V1;
use oteryn_protocol_oteryn::server_modal::Dialog;
use oteryn_protocol_oteryn::world_object::UseDisposition;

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

/// Crystal 201189f game.cpp:261-272,10912-10990: native bed skill choice.
pub fn bed_dialog() -> Dialog {
    Dialog {
        id: 1,
        title: "Choose a Skill".into(),
        message: "Please choose a skill for offline training:".into(),
        choices: [
            (4, "Axe"),
            (2, "Club"),
            (5, "Distance"),
            (1, "Fist"),
            (6, "Magic Level"),
            (3, "Sword"),
        ]
        .into_iter()
        .map(|(skill, name)| {
            (
                skill,
                if skill == 6 {
                    format!("{name} and Shielding")
                } else {
                    format!("{name} Fighting and Shielding")
                },
            )
        })
        .collect(),
        buttons: vec![(1, "Okay".into()), (2, "Cancel".into())],
        default_button: Some(1),
        cancel_button: Some(2),
        image: None,
    }
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn offer_vacant_bed(
        &self,
        admitted: AdmittedSession,
        target: ItemKey,
        placement: BedUsePlacement,
        fence: CurrentCharacterItemFence,
        access: BedAccessEvidence,
    ) -> UseDisposition {
        if !admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_SERVER_MODAL_V1)
        {
            return UseDisposition::Rejected;
        }
        let runtime = self.runtime.lock().await;
        let Some(root) = self.states.server_messages.connection_root(
            admitted.game_session_id,
            admitted.continuity.connection_generation,
        ) else {
            return UseDisposition::Rejected;
        };
        let Some(actor) = admitted.runtime_actor else {
            return UseDisposition::Rejected;
        };
        let selection = BedSelection {
            target,
            placement,
            fence,
            actor,
            access,
        };
        self.states
            .server_modals
            .release_unreachable_beds(&runtime, fence.runtime_scope);
        if actor_is_current(&runtime, admitted)
            && selection.reachable(&runtime)
            && self.states.server_modals.accepts_terminal_reply(root)
            && self
                .states
                .server_modals
                .offer_rule(root, bed_dialog(), Selection::Bed(selection))
                .is_some()
        {
            UseDisposition::BedChooseSkill
        } else {
            UseDisposition::Rejected
        }
    }
}
