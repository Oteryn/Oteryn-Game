//! The consent check is bound to the original accepted request.
use oteryn_protocol_oteryn::{
    ClientCommandView, character_info, cyclopedia_character as wire,
    item_look::{ItemLookSelection, ItemLookTarget, decode_item_look_intent_for},
    item_view::ItemHandle,
};

use super::{AdmittedSession, ExactActorRef, SelectedCapabilities};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::ConnectionGeneration;
use crate::gameplay_transport::capabilities::CAPABILITY_ITEM_LOOK_V1;
use oteryn_protocol_oteryn::capability_tables::COMMAND_TYPE_ITEM_LOOK_INTENT;

#[derive(Clone, Copy)]
pub(in crate::gameplay_transport) struct RetainedCommand {
    pub command_type: u32,
    pub target: Option<[u8; 16]>,
    pub receipt_capability: Option<u32>,
    pub item_look: Option<ItemHandle>,
    foreign_badges: bool,
    selected: SelectedCapabilities,
    actor: Option<ExactActorRef>,
    fence: Option<CurrentCharacterItemFence>,
    account: Option<[u8; 16]>,
}

impl RetainedCommand {
    pub(super) fn new(command: ClientCommandView<'_>, admitted: &AdmittedSession) -> Self {
        let selected = admitted.continuity.selected_capabilities;
        let viewer = admitted
            .item_fence
            .map(|fence| *fence.character_id.as_bytes());
        let target = if selected.command_selected(command.command_type) {
            original_target(command, viewer)
        } else {
            None
        };
        let foreign_badges = target.is_some()
            && target != viewer
            && (command.command_type == wire::COMMAND_TYPE_CYCLOPEDIA_BADGES
                || (command.command_type == wire::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB
                    && command.payload.first() == Some(&wire::profile::SELECTOR)));
        use oteryn_protocol_oteryn::{npc_shop, server_modal, weapon_proficiency_receipt};
        let receipt_capability = match command.command_type {
            npc_shop::COMMAND_TYPE_NPC_SHOP
                if super::super::npc_shop::receipt_query_selected(selected, command.payload) =>
            {
                Some(npc_shop::CAPABILITY_NPC_SHOP_RECEIPT_V1)
            }
            server_modal::COMMAND_TYPE_SERVER_MODAL_QUERY
                if selected.contains(server_modal::CAPABILITY_BED_RECEIPT_V1)
                    && server_modal::decode_bed_receipt_query(command.payload).is_some() =>
            {
                Some(server_modal::CAPABILITY_BED_RECEIPT_V1)
            }
            weapon_proficiency_receipt::COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT => {
                Some(weapon_proficiency_receipt::CAPABILITY_WEAPON_PROFICIENCY_RECEIPT_V1)
            }
            _ => None,
        };
        let item_look = if command.command_type == COMMAND_TYPE_ITEM_LOOK_INTENT
            && selected.command_selected(command.command_type)
            && let Ok(intent) = decode_item_look_intent_for(
                command.payload,
                ItemLookSelection {
                    extended: selected.contains(CAPABILITY_ITEM_LOOK_V1),
                },
            )
            && let ItemLookTarget::Item(handle) = intent.target
        {
            Some(handle)
        } else {
            None
        };
        Self {
            command_type: command.command_type,
            target,
            receipt_capability,
            item_look,
            foreign_badges,
            selected,
            actor: admitted.runtime_actor,
            fence: admitted.item_fence,
            account: admitted.controller.map(|controller| controller.account_id),
        }
    }

    pub(in crate::gameplay_transport) fn matches(&self, admitted: &AdmittedSession) -> bool {
        let selected = admitted.continuity.selected_capabilities;
        selected.command_selected(self.command_type)
            && self.selected.resumable_with(selected.as_slice())
            && self.actor == admitted.runtime_actor
            && self.fence == admitted.item_fence
            && self.account == admitted.controller.map(|controller| controller.account_id)
    }

    pub(in crate::gameplay_transport) fn badges_in_reply(
        &self,
        frame: &[u8],
    ) -> Option<Vec<wire::Badge>> {
        if !self.foreign_badges || self.target.is_none() {
            return Some(Vec::new());
        }
        let envelope = oteryn_protocol_oteryn::decode_wire_envelope(frame).ok()?;
        let reply = oteryn_protocol_oteryn::decode_command_result(envelope.payload()).ok()?;
        if reply.payload.is_empty() {
            return Some(Vec::new());
        }
        if self.command_type == wire::COMMAND_TYPE_CYCLOPEDIA_BADGES {
            Some(
                wire::badge_visibility::Reply::decode(reply.payload)
                    .ok()?
                    .earned,
            )
        } else {
            let profile = wire::profile::Profile::decode(reply.payload).ok()?;
            (self.target == Some(profile.character)).then_some(profile.badges)
        }
    }

    pub(super) fn rebind_after_resume(
        &mut self,
        predecessor: u64,
        successor: ConnectionGeneration,
    ) {
        if let Some(fence) = self.fence.as_mut()
            && fence.connection_generation.get() == predecessor
        {
            fence.connection_generation = successor;
        }
    }

    #[cfg(test)]
    pub(super) fn fixture(selected: SelectedCapabilities) -> Self {
        Self {
            command_type: 0,
            target: None,
            receipt_capability: None,
            item_look: None,
            foreign_badges: false,
            selected,
            actor: None,
            fence: None,
            account: None,
        }
    }
}

pub(super) fn original_target(
    command: ClientCommandView<'_>,
    viewer: Option<[u8; 16]>,
) -> Option<[u8; 16]> {
    let payload = command.payload;
    let target = match command.command_type {
        wire::achievements::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER => {
            wire::achievements::FilteredRequest::decode(payload)
                .ok()?
                .target
        }
        wire::COMMAND_TYPE_CYCLOPEDIA_BADGES => {
            if payload.is_empty() {
                None
            } else {
                match wire::badge_visibility::Request::decode(payload).ok()? {
                    wire::badge_visibility::Request::Query(target) => target,
                    wire::badge_visibility::Request::Set { .. } => return None,
                }
            }
        }
        wire::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB => match *payload.first()? {
            wire::achievements::SELECTOR => {
                wire::achievements::decode_request(payload).ok()?.target
            }
            wire::profile::SELECTOR => wire::profile::decode_request(payload).ok()?,
            wire::offence::SELECTOR => wire::offence::Query::decode(payload).ok()?.target,
            _ => wire::decode_tab_request(payload).ok()?.target,
        },
        character_info::COMMAND_TYPE_CHARACTER_INFO => {
            match super::super::character_info::decode(payload).ok()? {
                character_info::CharacterInfoOperation::QueryVisible { character, .. }
                | character_info::CharacterInfoOperation::LookVisible { character } => {
                    Some(character)
                }
                character_info::CharacterInfoOperation::QuerySelf(_) => None,
                _ => return None,
            }
        }
        _ => return None,
    };
    target.or(viewer)
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

    #[test]
    fn every_targeted_character_request_binds_the_retained_target() -> Result<(), String> {
        let target = [9; 16];
        let tab = wire::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB;
        let info = character_info::COMMAND_TYPE_CHARACTER_INFO;
        let with_target = |mut payload: Vec<u8>| {
            payload.extend_from_slice(&target);
            payload
        };
        let mut query_visible = with_target(vec![1]);
        query_visible.extend_from_slice(&[0, 0, 1]);
        for (command_type, payload) in [
            (
                tab,
                with_target(vec![wire::CharacterTab::GeneralStats as u8, 0, 0, 1]),
            ),
            (tab, wire::profile::request(Some(target))),
            (
                tab,
                wire::offence::Query {
                    target: Some(target),
                    ..Default::default()
                }
                .encode()
                .map_err(|error| format!("{error:?}"))?,
            ),
            (
                tab,
                wire::achievements::AchievementRequest {
                    target: Some(target),
                    page: 0,
                }
                .encode(),
            ),
            (
                wire::achievements::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER,
                with_target(vec![2, 0]),
            ),
            (
                wire::COMMAND_TYPE_CYCLOPEDIA_BADGES,
                wire::badge_visibility::Request::Query(Some(target)).encode(),
            ),
            (info, query_visible),
            (info, with_target(vec![4])),
        ] {
            let visibility = original_target(
                ClientCommandView {
                    command_id: 1,
                    command_type,
                    payload: &payload,
                },
                None,
            )
            .ok_or("targeted request must bind retention")?;
            assert_eq!(visibility, target);
        }
        let self_profile = wire::profile::request(None);
        let request = ClientCommandView {
            command_id: 1,
            command_type: tab,
            payload: &self_profile,
        };
        assert!(original_target(request, None).is_none());
        assert_eq!(original_target(request, Some(target)), Some(target));
        Ok(())
    }
}
