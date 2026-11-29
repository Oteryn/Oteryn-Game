use super::{CyclopediaCharacterPanel, Intent, apply_result, request};
use crate::vip::{self, VipPanel, VipResponse};
use oteryn_client_runtime::{CommandStatus, raw_feature::GatedCommandResult};
use std::path::Path;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn require_provenance(run: &str, expected: &str, session: [u8; 16]) -> TestResult {
    if expected.len() != 64
        || !expected.bytes().all(|byte| byte.is_ascii_hexdigit())
        || run != expected
        || session == [0; 16]
    {
        return Err("G27 capture does not belong to the active run and session".into());
    }
    Ok(())
}

#[test]
fn g27_rejects_stale_or_unbound_capture() -> TestResult {
    let current = "ab".repeat(32);
    require_provenance(&current, &current, [1; 16])?;
    assert!(require_provenance(&"cd".repeat(32), &current, [1; 16]).is_err());
    assert!(require_provenance(&current, &current, [0; 16]).is_err());
    Ok(())
}

fn exchange(root: &Path, step: &str) -> TestResult<([u8; 16], Vec<u8>, GatedCommandResult)> {
    let (run, session, request, command_id, status, server_sequence, payload) =
        serde_json::from_slice::<(String, [u8; 16], Vec<u8>, u64, u32, u64, Vec<u8>)>(
            &std::fs::read(root.join(format!("g27-{step}.json")))?,
        )?;
    require_provenance(&run, &std::env::var("G27_CAPTURE_RUN")?, session)?;
    let status = match status {
        1 => CommandStatus::Accepted,
        2 => CommandStatus::Rejected,
        _ => return Err(format!("{step}: unexpected status {status}").into()),
    };
    assert_ne!(command_id, 0, "{step}");
    assert_ne!(server_sequence, 0, "{step}");
    Ok((
        session,
        request,
        GatedCommandResult {
            command_id,
            status,
            server_sequence,
            payload,
        },
    ))
}

fn assert_social_reply(operation: vip::vip::Operation, response: &VipResponse) -> TestResult {
    if !operation.is_query() && !response.result.view.is_empty() {
        return Err("unexpected Social write view".into());
    }
    Ok(())
}

#[test]
fn g27_rejects_view_on_refused_self_accept() -> TestResult {
    let response = VipResponse {
        status: CommandStatus::Accepted,
        result: vip::vip::ResultView {
            code: 10,
            revision: 0,
            number: 0,
            wait: 0,
            view: "{\"account_friends\":[]}".into(),
        },
    };
    assert!(assert_social_reply(vip::vip::Operation::FriendAccept, &response).is_err());
    Ok(())
}

#[test]
#[ignore = "requires capture from a fresh live G27 run"]
fn g27_live_social_replay() -> TestResult {
    oteryn_client_runtime::ClientRuntime::new()?.block_on(replay())?
}

async fn replay() -> TestResult {
    let root =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("missing live G27 capture directory")?;
    let root = Path::new(&root);
    exchange(root, "main-a")?;
    // A completed or in-flight attempt cannot qualify this capture directory again.
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(root.join("g27-replay.claim"))?;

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
    let mut main_a = None;
    let mut main_b = None;
    let mut initial_sessions = [[0; 16]; 2];
    let mut pending_b_session = [0; 16];
    let mut accepted_b_session = [0; 16];
    let mut inviter = None;
    for (step, operation, expected) in [
        ("main-a", vip::vip::Operation::MainCharacter, 1),
        ("main-b", vip::vip::Operation::MainCharacter, 1),
        ("invite", vip::vip::Operation::FriendInvite, 1),
        ("incoming-after-relog", vip::vip::Operation::FriendsQuery, 1),
        ("self-accept", vip::vip::Operation::FriendAccept, 10),
        ("accept", vip::vip::Operation::FriendAccept, 1),
        (
            "accepted-view-invitee",
            vip::vip::Operation::FriendsQuery,
            1,
        ),
        (
            "accepted-after-relog-invitee",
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
        let (session, bytes, reply) = exchange(root, step)?;
        let kind = match operation {
            vip::vip::Operation::FriendAccept => vip::vip::COMMAND_TYPE_VIP_CONSENT,
            vip::vip::Operation::FriendsQuery | vip::vip::Operation::Query => {
                vip::vip::COMMAND_TYPE_VIP_QUERY
            }
            _ => vip::vip::COMMAND_TYPE_VIP_LIST,
        };
        let decoded = vip::vip::decode_request(kind, &bytes)
            .map_err(|error| format!("{step} request: {error:?}"))?;
        assert_eq!(decoded.operation, operation, "{step}");
        let intent = match operation {
            vip::vip::Operation::MainCharacter => vip::Intent::MainCharacter,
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
        let action = VipResponse {
            status: reply.status,
            result,
        };
        assert_social_reply(operation, &action)?;
        let mut state = (0, root, step, &command, &action, session, &reply);
        let (_, displayed) = oteryn_client_runtime::vip::send_with_refresh(
            &mut state,
            &command,
            |state, request| {
                Box::pin(async move {
                    let (calls, root, step, command, action, session, reply) = state;
                    *calls += 1;
                    if *calls == 1 {
                        assert_eq!(request, *command);
                        return Ok::<_, Box<dyn std::error::Error>>(action.clone());
                    }
                    let (refresh_session, captured, refresh) =
                        exchange(root, &format!("{step}-refresh"))?;
                    assert_eq!(refresh_session, *session, "{step}: refresh session");
                    assert_eq!(
                        refresh.command_id,
                        reply.command_id + 1,
                        "{step}: refresh command"
                    );
                    assert!(
                        refresh.server_sequence > reply.server_sequence,
                        "{step}: refresh sequence"
                    );
                    assert_eq!(request.kind, vip::vip::COMMAND_TYPE_VIP_QUERY);
                    assert_eq!(request.payload, captured);
                    let request = vip::vip::decode_request(request.kind, &request.payload)
                        .map_err(|error| format!("{step}: {error:?}"))?;
                    assert_eq!(request.operation, vip::vip::Operation::FriendsQuery);
                    assert_eq!(request.number, 0);
                    assert_eq!(refresh.status, CommandStatus::Accepted);
                    let result = vip::vip::decode_result(&refresh.payload)
                        .map_err(|error| format!("{step}: {error:?}"))?;
                    assert_eq!(result.code, 1);
                    Ok(VipResponse {
                        status: refresh.status,
                        result,
                    })
                })
            },
        )
        .await?;
        let should_refresh = !operation.is_query() && expected == 1;
        // The action result has no view. Only the shipped exchange can supply the refresh.
        if should_refresh {
            assert!(
                !displayed.result.view.is_empty(),
                "{step}: missing shipped refresh"
            );
        } else {
            assert_eq!(displayed, action, "{step}: unexpected shipped refresh");
        }
        vip::apply_result(&mut social, &displayed);
        if should_refresh {
            let view: serde_json::Value = serde_json::from_str(
                social
                    .account_view
                    .as_deref()
                    .ok_or("missing refreshed account view")?,
            )?;
            assert_eq!(view["next_friend"], 0);
            let name = view["main_character"]
                .as_str()
                .filter(|name| !name.is_empty())
                .ok_or("missing selected main")?;
            let entries = view["account_friends"]
                .as_array()
                .ok_or("missing refreshed friends")?;
            match step {
                "main-a" => {
                    main_a = Some(name.to_owned());
                    initial_sessions[0] = session;
                    assert!(entries.is_empty());
                }
                "main-b" => {
                    main_b = Some(name.to_owned());
                    initial_sessions[1] = session;
                    assert_ne!(session, initial_sessions[0]);
                    assert!(entries.is_empty());
                }
                "invite" => {
                    assert_eq!(session, initial_sessions[0]);
                    assert_eq!(Some(name), main_a.as_deref());
                    assert_eq!(entries.len(), 1);
                    assert_eq!(entries[0]["state"], "outgoing");
                    assert_eq!(entries[0]["name"].as_str(), main_b.as_deref());
                    assert!(entries[0]["main_character"].is_null());
                }
                "accept" => {
                    assert_eq!(session, pending_b_session);
                    assert_eq!(Some(name), main_b.as_deref());
                    assert_eq!(entries.len(), 1);
                    assert_eq!(entries[0]["state"], "friend");
                    assert_eq!(entries[0]["main_character"].as_str(), main_a.as_deref());
                }
                "revoke" => {
                    assert_eq!(Some(name), main_a.as_deref());
                    assert!(entries.is_empty());
                }
                _ => return Err("unexpected Social refresh".into()),
            }
        }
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
                    assert_ne!(session, initial_sessions[1]);
                    pending_b_session = session;
                    assert_eq!(target_name, main_b);
                    inviter = entries[0]["name"].as_str().map(str::to_owned);
                    assert_eq!(inviter, main_a);
                    assert!(inviter.is_some());
                }
                "accepted-view-invitee" | "accepted-after-relog-invitee" => {
                    if step == "accepted-view-invitee" {
                        assert_eq!(session, pending_b_session);
                    } else {
                        assert_ne!(session, pending_b_session);
                        assert_ne!(session, initial_sessions[1]);
                        accepted_b_session = session;
                    }
                    assert_eq!(entries.len(), 1);
                    assert_eq!(entries[0]["state"], "friend");
                    assert_eq!(entries[0]["name"].as_str(), inviter.as_deref());
                    assert_eq!(entries[0]["main_character"].as_str(), inviter.as_deref());
                }
                _ => {
                    assert_ne!(session, accepted_b_session);
                    assert_ne!(session, pending_b_session);
                    assert_ne!(session, initial_sessions[1]);
                    assert!(entries.is_empty(), "{step}");
                }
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
        let (_, bytes, reply) = exchange(root, step)?;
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
        let (_, bytes, reply) = exchange(root, step)?;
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
