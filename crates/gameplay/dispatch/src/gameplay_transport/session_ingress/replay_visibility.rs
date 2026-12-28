//! The consent check is bound to the original accepted request.
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::{ClientCommandView, character_info, cyclopedia_character as wire};

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::replay_visibility::original_target;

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
