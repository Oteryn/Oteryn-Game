use super::{CyclopediaCharacterPanel, Intent, apply_result, request};
use crate::vip::{self, VipPanel, VipResponse};
use oteryn_client_runtime::{CommandStatus, raw_feature::GatedCommandResult};
use std::path::Path;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn exchange(root: &Path, step: &str) -> TestResult<(Vec<u8>, GatedCommandResult)> {
    let (request, command_id, status, server_sequence, payload) =
        serde_json::from_slice::<(Vec<u8>, u64, u32, u64, Vec<u8>)>(&std::fs::read(
            root.join(format!("g27-{step}.json")),
        )?)?;
    let status = match status {
        1 => CommandStatus::Accepted,
        2 => CommandStatus::Rejected,
        _ => return Err(format!("{step}: unexpected status {status}").into()),
    };
    assert_ne!(command_id, 0, "{step}");
    assert_ne!(server_sequence, 0, "{step}");
    Ok((
        request,
        GatedCommandResult {
            command_id,
            status,
            server_sequence,
            payload,
        },
    ))
}

#[test]
#[ignore = "requires capture from a fresh live G27 run"]
fn g27_live_social_replay() -> TestResult {
    let root =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("missing live G27 capture directory")?;
    let root = Path::new(&root);
    let mut social = VipPanel {
        selected: true,
        ..Default::default()
    };
    let mut owner = CyclopediaCharacterPanel {
        selected: true,
        ..Default::default()
    };
    let mut peer = CyclopediaCharacterPanel {
        selected: true,
        ..Default::default()
    };
    let badge = oteryn_client_runtime::cyclopedia_character::Badge::FledgelingHero.id();
    let mut target_name = None;
    let mut inviter = None;
    for (step, operation, expected) in [
        ("invite", vip::vip::Operation::FriendInvite, 1),
        ("incoming-after-relog", vip::vip::Operation::FriendsQuery, 1),
        ("self-accept", vip::vip::Operation::FriendAccept, 10),
        ("accept", vip::vip::Operation::FriendAccept, 1),
        (
            "accepted-view-invitee",
            vip::vip::Operation::FriendsQuery,
            1,
        ),
        ("vip-exclusion", vip::vip::Operation::Query, 1),
        ("revoke", vip::vip::Operation::FriendRevoke, 1),
        (
            "revoked-after-relog-invitee",
            vip::vip::Operation::FriendsQuery,
            1,
        ),
    ] {
        let (bytes, reply) = exchange(root, step)?;
        let kind = match operation {
            vip::vip::Operation::FriendAccept => vip::vip::COMMAND_TYPE_VIP_CONSENT,
            vip::vip::Operation::FriendsQuery | vip::vip::Operation::Query => {
                vip::vip::COMMAND_TYPE_VIP_QUERY
            }
            _ => vip::vip::COMMAND_TYPE_VIP_LIST,
        };
        let decoded = vip::vip::decode_request(kind, &bytes)
            .map_err(|error| format!("{step} request: {error:?}"))?;
        let intent = match operation {
            vip::vip::Operation::FriendInvite => {
                target_name = Some(decoded.text.clone());
                vip::Intent::FriendInvite(decoded.text)
            }
            vip::vip::Operation::FriendAccept => vip::Intent::FriendAccept(decoded.number),
            vip::vip::Operation::FriendRevoke => vip::Intent::FriendRevoke(decoded.number),
            vip::vip::Operation::FriendsQuery => vip::Intent::FriendsQuery(decoded.number),
            vip::vip::Operation::Query => vip::Intent::Query(decoded.number),
            _ => return Err("unexpected VIP replay operation".into()),
        };
        let command = vip::request(&mut social, intent).ok_or("VIP panel request refused")?;
        assert_eq!(command.payload, bytes, "{step}");
        assert_eq!(reply.status, CommandStatus::Accepted, "{step}");
        let result = vip::vip::decode_result(&reply.payload)
            .map_err(|error| format!("{step} reply: {error:?}"))?;
        assert_eq!(result.code, expected, "{step}");
        vip::apply_result(
            &mut social,
            &VipResponse {
                status: reply.status,
                result,
            },
        );
        assert!(!social.pending, "{step}");
        assert_eq!(social.feedback.is_some(), expected != 1, "{step}");
        if operation == vip::vip::Operation::FriendsQuery {
            let view: serde_json::Value = serde_json::from_str(
                social
                    .account_view
                    .as_deref()
                    .ok_or("VIP panel has no account view")?,
            )?;
            assert_eq!(
                view["main_character"].as_str(),
                target_name.as_deref(),
                "{step}"
            );
            assert_eq!(view["next_friend"], 0, "{step}");
            let entries = view["account_friends"]
                .as_array()
                .ok_or("missing friends")?;
            match step {
                "incoming-after-relog" => {
                    assert_eq!(entries.len(), 1);
                    assert_eq!(entries[0]["state"], "incoming");
                    assert!(entries[0]["main_character"].is_null());
                    inviter = entries[0]["name"].as_str().map(str::to_owned);
                    assert!(inviter.is_some());
                }
                "accepted-view-invitee" => {
                    assert_eq!(entries.len(), 1);
                    assert_eq!(entries[0]["state"], "friend");
                    assert_eq!(entries[0]["name"].as_str(), inviter.as_deref());
                    assert_eq!(entries[0]["main_character"].as_str(), inviter.as_deref());
                }
                _ => assert!(entries.is_empty(), "{step}"),
            }
        } else if operation == vip::vip::Operation::Query {
            let view: serde_json::Value = serde_json::from_str(
                social
                    .view
                    .as_deref()
                    .ok_or("VIP panel has no character view")?,
            )?;
            assert_eq!(view["next_entry"], 0);
            assert!(
                view["entries"]
                    .as_array()
                    .ok_or("missing VIP entries")?
                    .iter()
                    .all(|entry| entry["name"]
                        .as_str()
                        .is_some_and(|name| Some(name) != inviter.as_deref()))
            );
        }
    }
    for (step, intent, hidden) in [
        ("badge-initial", Intent::Badges, false),
        (
            "badge-set-private",
            Intent::SetBadgeVisibility {
                badge,
                public: false,
            },
            true,
        ),
        ("badge-hide-after-relog", Intent::Badges, true),
        (
            "badge-set-public",
            Intent::SetBadgeVisibility {
                badge,
                public: true,
            },
            false,
        ),
        ("badge-restore-after-relog", Intent::Badges, false),
    ] {
        let (bytes, reply) = exchange(root, step)?;
        if step.ends_with("after-relog") {
            owner = CyclopediaCharacterPanel {
                selected: true,
                ..Default::default()
            };
        }
        let command = request(&mut owner, intent).ok_or("badge panel request refused")?;
        assert_eq!(command.payload, bytes, "{step}");
        assert_eq!(reply.status, CommandStatus::Accepted, "{step}");
        assert!(apply_result(&mut owner, &reply), "{step}");
        assert!(owner.badge_visibility_known, "{step}");
        assert!(
            owner
                .badges
                .as_ref()
                .is_some_and(|badges| badges.contains(&badge)),
            "{step}"
        );
        assert_eq!(
            owner
                .server_hidden_badges
                .iter()
                .copied()
                .collect::<Vec<_>>(),
            if hidden { vec![badge] } else { vec![] },
            "{step}"
        );
    }
    for (step, public) in [
        ("pending-peer-profile-after-relog", None),
        ("peer-public", Some(true)),
        ("peer-hidden", Some(false)),
        ("peer-restored", Some(true)),
        ("revoked-peer-profile", None),
        ("revoked-peer-profile-after-relog", None),
    ] {
        let (bytes, reply) = exchange(root, step)?;
        let target = oteryn_client_runtime::cyclopedia_character::profile::decode_request(&bytes)
            .map_err(|error| format!("{step} request: {error:?}"))?
            .ok_or("missing peer target")?;
        if let Some(previous) = peer.target {
            assert_eq!(previous, target, "{step}");
        }
        peer.target = Some(target);
        let command =
            request(&mut peer, Intent::ProfileBadges).ok_or("profile panel request refused")?;
        assert_eq!(command.payload, bytes, "{step}");
        match public {
            Some(public) => {
                assert_eq!(reply.status, CommandStatus::Accepted, "{step}");
                assert!(apply_result(&mut peer, &reply), "{step}");
                let profile = peer.profile.as_ref().ok_or("panel has no peer profile")?;
                assert_eq!(profile.character, target, "{step}");
                assert_eq!(Some(profile.name.as_str()), inviter.as_deref(), "{step}");
                assert_eq!(
                    profile.badges.iter().any(|badge_id| badge_id.id() == badge),
                    public,
                    "{step}"
                );
            }
            None => {
                assert_eq!(reply.status, CommandStatus::Rejected, "{step}");
                assert_eq!(reply.payload, [1], "{step}");
                assert!(!apply_result(&mut peer, &reply), "{step}");
                assert!(peer.profile.is_none(), "{step}");
            }
        }
    }
    Ok(())
}
