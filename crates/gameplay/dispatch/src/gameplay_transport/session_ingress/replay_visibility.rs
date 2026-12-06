//! The consent check is bound to the original accepted request.
use oteryn_protocol_oteryn::{ClientCommandView, character_info, cyclopedia_character as wire};

use super::{AdmittedSession, ExactActorRef, SelectedCapabilities};
use crate::durability::item_transfer::CurrentCharacterItemFence;

#[derive(Clone, Copy)]
pub(in crate::gameplay_transport) struct RetainedCommand {
    pub command_type: u32,
    pub target: Option<[u8; 16]>,
    selected: SelectedCapabilities,
    actor: Option<ExactActorRef>,
    fence: Option<CurrentCharacterItemFence>,
    account: Option<[u8; 16]>,
}

impl RetainedCommand {
    pub(super) fn new(command: ClientCommandView<'_>, admitted: &AdmittedSession) -> Self {
        let selected = admitted.continuity.selected_capabilities;
        let target = if selected.command_selected(command.command_type) {
            original_target(
                command,
                admitted
                    .item_fence
                    .map(|fence| *fence.character_id.as_bytes()),
            )
        } else {
            None
        };
        Self {
            command_type: command.command_type,
            target,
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

    #[cfg(test)]
    pub(super) fn fixture(selected: SelectedCapabilities) -> Self {
        Self {
            command_type: 0,
            target: None,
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
