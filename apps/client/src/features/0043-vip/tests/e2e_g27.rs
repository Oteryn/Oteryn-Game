use crate::combat_input::{CombatCommand, CombatReport, PlayCommand};
use crate::play::feature_0115_mail::view::form::FeatureForm;
use crate::play::{Stepper, feature_0043_vip::protocol::send_vip, play_channel};
use oteryn_client_runtime::vip::{VipCommand, VipResponse, vip};
use oteryn_client_runtime::{CommandStatus, raw_feature::GatedCommandResult};
use oteryn_client_ui::cyclopedia_character::Intent;
use oteryn_session::{LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome};
use std::{
    collections::{HashMap, VecDeque},
    path::Path,
    time::Duration,
};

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

fn exchange(
    root: &Path,
    log: &str,
    step: &str,
) -> TestResult<([u8; 16], Vec<u8>, GatedCommandResult)> {
    use sha2::{Digest, Sha256};
    let bytes = std::fs::read(root.join(format!("g27-{step}.json")))?;
    let (run, session, request, command_id, status, server_sequence, payload, captured_step) =
        serde_json::from_slice::<(String, [u8; 16], Vec<u8>, u64, u32, u64, Vec<u8>, String)>(
            &bytes,
        )?;
    let prefix = format!("SEAM_EVIDENCE G27_CAPTURE run={run} step={step} sha256=");
    let expected: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let mut digests = log.lines().filter_map(|line| line.strip_prefix(&prefix));
    if digests.next() != Some(expected.as_str()) || digests.next().is_some() {
        return Err(format!("{step}: capture does not match the live row evidence").into());
    }
    require_provenance(&run, &std::env::var("G27_CAPTURE_RUN")?, session)?;
    if captured_step != step {
        return Err(format!("step {step} contains the capture for {captured_step}").into());
    }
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

fn check_frame_order(
    previous: &mut HashMap<[u8; 16], (u64, u64)>,
    session: [u8; 16],
    reply: &GatedCommandResult,
    step: &str,
) -> TestResult {
    if let Some(&(command, sequence)) = previous.get(&session)
        && (reply.command_id <= command || reply.server_sequence <= sequence)
    {
        return Err(format!("{step}: command or server sequence did not advance").into());
    }
    previous.insert(session, (reply.command_id, reply.server_sequence));
    Ok(())
}

struct CapturedVip(VecDeque<(VipCommand, VipResponse)>);

impl Stepper for CapturedVip {
    async fn vip(&mut self, command: &VipCommand) -> Result<VipResponse, SessionError> {
        let (expected, response) = self.0.pop_front().ok_or(SessionError::SessionUnusable)?;
        assert_eq!(
            command, &expected,
            "shipped Social command does not match live capture"
        );
        Ok(response)
    }

    async fn serve(&mut self, _: Duration) -> Result<(), SessionError> {
        Err(SessionError::SessionUnusable)
    }

    fn drain(&mut self) -> Vec<SessionEvent> {
        vec![]
    }

    async fn step(&mut self, _: StepDirection) -> Result<StepOutcome, SessionError> {
        Err(SessionError::SessionUnusable)
    }

    async fn combat(&mut self, _: CombatCommand) -> Result<CombatReport, SessionError> {
        Err(SessionError::SessionUnusable)
    }

    async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
        Err(SessionError::SessionUnusable)
    }
}

fn claim_replay(root: &Path) -> TestResult {
    let ticket = root
        .parent()
        .ok_or("missing live run directory")?
        .join("g27-replay.ready");
    let expected = format!(
        "{}\n{}\n",
        std::env::var("G27_CAPTURE_RUN")?,
        root.display()
    );
    if std::fs::read_to_string(&ticket)? != expected {
        return Err("G27 replay ticket does not match this run and capture directory".into());
    }
    // A second process can read the same ticket, but only one can consume it.
    std::fs::remove_file(ticket)?;
    Ok(())
}

fn assert_social_reply(operation: vip::Operation, response: &VipResponse) -> TestResult {
    if !operation.is_query() && !response.result.view.is_empty() {
        return Err("unexpected Social write view".into());
    }
    Ok(())
}

#[test]
fn g27_rejects_view_on_refused_self_accept() -> TestResult {
    let response = VipResponse {
        status: CommandStatus::Accepted,
        result: vip::ResultView {
            code: 10,
            revision: 0,
            number: 0,
            wait: 0,
            view: "{\"account_friends\":[]}".into(),
        },
    };
    assert!(assert_social_reply(vip::Operation::FriendAccept, &response).is_err());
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
    let root = std::fs::canonicalize(root)?;
    let root = root.as_path();
    let log = std::fs::read_to_string(root.join("../node.log"))?;
    exchange(root, &log, "main-a")?;
    claim_replay(root)?;

    let mut sessions = HashMap::new();
    let mut social_frames = HashMap::new();
    let badge = 1; // Fledgeling Hero in the version-one badge registry.
    let mut target_name = None;
    let mut main_a = None;
    let mut main_b = None;
    let mut initial_sessions = [[0; 16]; 2];
    let mut pending_a_session = [0; 16];
    let mut outgoing_handle = None;
    let mut incoming_handle = None;
    let mut accepted_handle = None;
    let mut pending_b_session = [0; 16];
    let mut revoke_session = [0; 16];
    let mut revoked_b_session = [0; 16];
    let mut accepted_b_session = [0; 16];
    let mut inviter = None;
    for (step, operation, expected) in [
        ("main-a-before", vip::Operation::FriendsQuery, 1),
        ("main-a", vip::Operation::MainCharacter, 1),
        ("main-b-before", vip::Operation::FriendsQuery, 1),
        ("main-b", vip::Operation::MainCharacter, 1),
        ("free-invite", vip::Operation::FriendInvite, 10),
        ("invite", vip::Operation::FriendInvite, 1),
        ("outgoing-after-relog", vip::Operation::FriendsQuery, 1),
        ("incoming-after-relog", vip::Operation::FriendsQuery, 1),
        ("self-accept", vip::Operation::FriendAccept, 10),
        ("accept", vip::Operation::FriendAccept, 1),
        ("accepted-view-invitee", vip::Operation::FriendsQuery, 1),
        ("vip-exclusion", vip::Operation::Query, 1),
        (
            "accepted-after-relog-invitee",
            vip::Operation::FriendsQuery,
            1,
        ),
        ("revoke", vip::Operation::FriendRevoke, 1),
        (
            "revoked-after-relog-invitee",
            vip::Operation::FriendsQuery,
            1,
        ),
    ] {
        let (session, bytes, reply) = exchange(root, &log, step)?;
        check_frame_order(&mut social_frames, session, &reply, step)?;
        let kind = match operation {
            vip::Operation::FriendAccept => vip::COMMAND_TYPE_VIP_CONSENT,
            vip::Operation::FriendsQuery | vip::Operation::Query => vip::COMMAND_TYPE_VIP_QUERY,
            _ => vip::COMMAND_TYPE_VIP_LIST,
        };
        let decoded = vip::decode_request(kind, &bytes)
            .map_err(|error| format!("{step} request: {error:?}"))?;
        assert_eq!(decoded.operation, operation, "{step}");
        match step {
            "free-invite" => {
                assert_eq!(session, initial_sessions[1]);
                assert_eq!(Some(decoded.text.as_str()), main_a.as_deref());
            }
            "invite" => assert_eq!(Some(decoded.text.as_str()), main_b.as_deref()),
            "self-accept" => {
                assert_eq!(session, pending_a_session);
                assert_eq!(Some(decoded.number), outgoing_handle);
            }
            "accept" => {
                assert_eq!(session, pending_b_session);
                assert_eq!(Some(decoded.number), incoming_handle);
            }
            "vip-exclusion" => assert_eq!(session, pending_b_session),
            "revoke" => {
                assert_eq!(session, accepted_b_session);
                assert_eq!(Some(decoded.number), accepted_handle);
            }
            _ => {}
        }
        let (link, commands, outbox) = sessions.entry(session).or_insert_with(|| {
            let (link, commands, outbox) = play_channel();
            outbox.vip_initialize(true);
            (link, commands, outbox)
        });
        let account_form = FeatureForm::all()
            .iter()
            .copied()
            .find(|form| form.title(link) == "Account Friends — Ctrl+Alt+F")
            .ok_or("Account Friends form missing")?;
        let ui_action = match operation {
            vip::Operation::MainCharacter => 1,
            vip::Operation::FriendInvite => {
                target_name = Some(decoded.text.clone());
                2
            }
            vip::Operation::FriendAccept => 3,
            vip::Operation::FriendRevoke => 4,
            vip::Operation::FriendsQuery => 0,
            vip::Operation::Query => {
                link.vip_request(oteryn_client_ui::vip::Intent::Query(decoded.number));
                0
            }
            _ => return Err("unexpected VIP replay operation".into()),
        };
        if operation == vip::Operation::FriendsQuery {
            link.account_friends_open();
        } else if operation != vip::Operation::Query {
            link.feature_form_submit(
                account_form,
                ui_action,
                vec![decoded.text, decoded.number.to_string()],
            );
        }
        let account_before = link.vip_panel().account_view;
        let PlayCommand::Vip(command) = commands.try_recv()? else {
            return Err("Social UI did not enqueue a VIP command".into());
        };
        assert_eq!(
            command,
            VipCommand {
                kind,
                payload: bytes
            },
            "{step}"
        );
        assert_eq!(reply.status, CommandStatus::Accepted, "{step}");
        let result = vip::decode_result(&reply.payload)
            .map_err(|error| format!("{step} reply: {error:?}"))?;
        assert_eq!(result.code, expected, "{step}");
        let action = VipResponse {
            status: reply.status,
            result,
        };
        assert_social_reply(operation, &action)?;
        let mut captured = VecDeque::from([(command.clone(), action)]);
        let should_refresh = !operation.is_query() && expected == 1;
        if should_refresh {
            let (refresh_session, payload, refresh) =
                exchange(root, &log, &format!("{step}-refresh"))?;
            assert_eq!(refresh_session, session, "{step}: refresh session");
            check_frame_order(&mut social_frames, session, &refresh, step)?;
            assert_eq!(
                refresh.command_id,
                reply.command_id + 1,
                "{step}: refresh command"
            );
            assert!(
                refresh.server_sequence > reply.server_sequence,
                "{step}: refresh sequence"
            );
            let kind = vip::COMMAND_TYPE_VIP_QUERY;
            let query = vip::decode_request(kind, &payload)
                .map_err(|error| format!("{step}: {error:?}"))?;
            assert_eq!(query.operation, vip::Operation::FriendsQuery);
            assert_eq!(query.number, 0);
            assert_eq!(refresh.status, CommandStatus::Accepted);
            let result = vip::decode_result(&refresh.payload)
                .map_err(|error| format!("{step}: {error:?}"))?;
            assert_eq!(result.code, 1);
            captured.push_back((
                VipCommand { kind, payload },
                VipResponse {
                    status: refresh.status,
                    result,
                },
            ));
        }
        let expected_view = captured
            .back()
            .ok_or("missing captured reply")?
            .1
            .result
            .view
            .clone();
        let mut peer = CapturedVip(captured);
        send_vip(&mut peer, outbox, &command).await?;
        assert!(peer.0.is_empty(), "{step}: shipped handler omitted refresh");
        let social = link.vip_panel();
        if should_refresh || operation == vip::Operation::FriendsQuery {
            assert_eq!(
                social.account_view.as_deref(),
                Some(expected_view.as_str()),
                "{step}: Social view was not published"
            );
        }
        if should_refresh || operation == vip::Operation::FriendsQuery {
            let view: serde_json::Value = serde_json::from_str(&expected_view)?;
            let form = link.feature_form_view(account_form);
            assert!(
                form.open && !form.pending,
                "{step}: Account Friends form unavailable"
            );
            let mut expected_lines = vec![format!(
                "My main character: {}",
                view["main_character"].as_str().unwrap_or("not selected")
            )];
            for entry in view["account_friends"]
                .as_array()
                .ok_or("missing friends")?
            {
                expected_lines.push(format!(
                    "#{} {} — {} — main: {}",
                    entry["handle"],
                    entry["name"].as_str().ok_or("missing friend name")?,
                    entry["state"].as_str().ok_or("missing friend state")?,
                    entry["main_character"].as_str().unwrap_or("not shared")
                ));
            }
            assert_eq!(
                form.text.lines().skip(2).collect::<Vec<_>>(),
                expected_lines,
                "{step}: Account Friends rendered stale data"
            );
        }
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
                    assert_eq!(initial_sessions[0], session);
                    assert!(entries.is_empty());
                }
                "main-b" => {
                    main_b = Some(name.to_owned());
                    assert_eq!(initial_sessions[1], session);
                    assert_ne!(session, initial_sessions[0]);
                    assert!(entries.is_empty());
                }
                "invite" => {
                    assert_eq!(session, initial_sessions[0]);
                    assert_eq!(Some(name), main_a.as_deref());
                    assert_eq!(entries.len(), 1);
                    assert!(
                        entries[0]["handle"]
                            .as_u64()
                            .is_some_and(|handle| handle > 0),
                        "{step}: unusable friend handle"
                    );
                    assert_eq!(entries[0]["state"], "outgoing");
                    assert_eq!(entries[0]["name"].as_str(), main_b.as_deref());
                    assert!(entries[0]["main_character"].is_null());
                }
                "accept" => {
                    assert_eq!(session, pending_b_session);
                    assert_eq!(Some(name), main_b.as_deref());
                    assert_eq!(entries.len(), 1);
                    assert!(
                        entries[0]["handle"]
                            .as_u64()
                            .is_some_and(|handle| handle > 0),
                        "{step}: unusable friend handle"
                    );
                    assert_eq!(entries[0]["state"], "friend");
                    assert_eq!(entries[0]["name"].as_str(), main_a.as_deref());
                    assert_eq!(entries[0]["main_character"].as_str(), main_a.as_deref());
                }
                "revoke" => {
                    revoke_session = session;
                    assert_eq!(session, accepted_b_session);
                    assert_eq!(Some(name), main_b.as_deref());
                    assert!(entries.is_empty());
                }
                _ => return Err("unexpected Social refresh".into()),
            }
        }
        if expected != 1 {
            assert_eq!(
                social.account_view, account_before,
                "{step}: refusal changed roster"
            );
        }
        assert!(!social.pending, "{step}");
        assert_eq!(social.feedback.is_some(), expected != 1, "{step}");
        if operation == vip::Operation::FriendsQuery {
            let view: serde_json::Value = serde_json::from_str(
                social
                    .account_view
                    .as_deref()
                    .ok_or("VIP panel has no account view")?,
            )?;
            let before = matches!(step, "main-a-before" | "main-b-before");
            if before {
                assert_eq!(
                    view.get("main_character"),
                    Some(&serde_json::Value::Null),
                    "{step}: main character must start unset"
                );
            } else {
                assert_eq!(
                    view["main_character"].as_str(),
                    if step == "outgoing-after-relog" {
                        main_a.as_deref()
                    } else {
                        main_b.as_deref()
                    },
                    "{step}"
                );
            }
            assert_eq!(view["next_friend"], 0, "{step}");
            let entries = view["account_friends"]
                .as_array()
                .ok_or("missing friends")?;
            match step {
                "main-a-before" | "main-b-before" => {
                    initial_sessions[usize::from(step == "main-b-before")] = session;
                    assert!(entries.is_empty(), "{step}");
                }
                "outgoing-after-relog" => {
                    assert_ne!(session, initial_sessions[0]);
                    pending_a_session = session;
                    assert_eq!(entries.len(), 1);
                    assert_eq!(entries[0]["state"], "outgoing");
                    assert_eq!(entries[0]["name"].as_str(), main_b.as_deref());
                    assert!(entries[0]["main_character"].is_null());
                    outgoing_handle = entries[0]["handle"].as_u64().filter(|handle| *handle > 0);
                    assert!(outgoing_handle.is_some());
                }
                "incoming-after-relog" => {
                    assert_eq!(entries.len(), 1);
                    assert!(
                        entries[0]["handle"]
                            .as_u64()
                            .is_some_and(|handle| handle > 0),
                        "{step}: unusable friend handle"
                    );
                    assert_eq!(entries[0]["state"], "incoming");
                    assert!(entries[0]["main_character"].is_null());
                    assert_ne!(session, initial_sessions[1]);
                    pending_b_session = session;
                    incoming_handle = entries[0]["handle"].as_u64();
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
                        accepted_handle = entries[0]["handle"].as_u64();
                    }
                    assert_eq!(entries.len(), 1);
                    assert!(
                        entries[0]["handle"]
                            .as_u64()
                            .is_some_and(|handle| handle > 0),
                        "{step}: unusable friend handle"
                    );
                    assert_eq!(entries[0]["state"], "friend");
                    assert_eq!(entries[0]["name"].as_str(), inviter.as_deref());
                    assert_eq!(entries[0]["main_character"].as_str(), inviter.as_deref());
                }
                _ => {
                    revoked_b_session = session;
                    assert_ne!(session, accepted_b_session);
                    assert_ne!(session, pending_b_session);
                    assert_ne!(session, initial_sessions[1]);
                    assert!(entries.is_empty(), "{step}");
                }
            }
        } else if operation == vip::Operation::Query {
            let view: serde_json::Value = serde_json::from_str(
                social
                    .view
                    .as_deref()
                    .ok_or("VIP panel has no character view")?,
            )?;
            assert_eq!(view["next_entry"], 0);
            assert_eq!(
                view["consents"].as_array().map(Vec::len),
                Some(0),
                "{step}: unexpected VIP consents"
            );
            assert_eq!(
                view["entries"].as_array().map(Vec::len),
                Some(0),
                "{step}: unexpected VIP contacts"
            );
        }
    }
    let mut cyclopedia_sessions = HashMap::new();
    let mut hidden_owner_session = [0; 16];
    let mut last_owner_frame = HashMap::new();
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
        let (session, bytes, reply) = exchange(root, &log, step)?;
        match step {
            "badge-initial" | "badge-set-private" => {
                assert_eq!(session, pending_a_session, "{step}: owner session")
            }
            "badge-hide-after-relog" => {
                assert_ne!(session, pending_a_session, "{step}: owner must relog");
                assert_ne!(session, initial_sessions[0], "{step}: owner session reused");
                hidden_owner_session = session;
            }
            "badge-set-public" => {
                assert_eq!(session, hidden_owner_session, "{step}: owner session")
            }
            "badge-restore-after-relog" => {
                assert_ne!(
                    session, revoke_session,
                    "{step}: badge owner must differ from Free revoker"
                );
                assert_ne!(session, hidden_owner_session, "{step}: owner must relog");
                assert_ne!(session, pending_a_session, "{step}: owner session reused");
                assert_ne!(session, initial_sessions[0], "{step}: owner session reused");
            }
            _ => return Err("unknown badge replay step".into()),
        }
        check_frame_order(&mut last_owner_frame, session, &reply, step)?;
        let (link, commands, outbox) = cyclopedia_sessions.entry(session).or_insert_with(|| {
            let (link, commands, outbox) = play_channel();
            outbox.cyclopedia_character_initialize(true);
            (link, commands, outbox)
        });
        let intent = match intent {
            Intent::SetBadgeVisibility { badge, .. } => {
                let owner = link.cyclopedia_character_panel();
                assert!(
                    owner.badge_visibility_known,
                    "{step}: missing live badge state"
                );
                Intent::SetBadgeVisibility {
                    badge,
                    public: owner.server_hidden_badges.contains(&badge),
                }
            }
            intent => intent,
        };
        deliver_cyclopedia(link, commands, outbox, intent, &bytes, &reply)?;
        assert_eq!(reply.status, CommandStatus::Accepted, "{step}");
        let owner = link.cyclopedia_character_panel();
        assert!(owner.badge_visibility_known, "{step}");
        assert!(
            owner
                .badges
                .as_ref()
                .is_some_and(|badges| badges.as_slice() == [badge]),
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
    let mut last_peer_frame = HashMap::new();
    let mut peer_target = None;
    for (step, public) in [
        ("pending-peer-profile-after-relog", None),
        ("peer-public", Some(true)),
        ("peer-hidden", Some(false)),
        ("peer-restored", Some(true)),
        ("revoked-peer-profile", None),
        ("revoked-peer-profile-after-relog", None),
        ("revoked-peer-profile-base", None),
    ] {
        let (session, bytes, reply) = exchange(root, &log, step)?;
        let expected_session = match step {
            "revoked-peer-profile" => accepted_b_session,
            "revoked-peer-profile-after-relog" => revoked_b_session,
            "revoked-peer-profile-base" => {
                assert_ne!(session, revoked_b_session, "{step}: must use base session");
                session
            }
            _ => pending_b_session,
        };
        assert_eq!(session, expected_session, "{step}: peer session");
        check_frame_order(&mut last_peer_frame, session, &reply, step)?;
        let target = oteryn_client_runtime::cyclopedia_character::profile::decode_request(&bytes)
            .map_err(|error| format!("{step} request: {error:?}"))?
            .ok_or("missing peer target")?;
        if let Some(previous) = peer_target.replace(target) {
            assert_eq!(previous, target, "{step}");
        }
        let (link, commands, outbox) = cyclopedia_sessions.entry(session).or_insert_with(|| {
            let (link, commands, outbox) = play_channel();
            outbox.cyclopedia_character_initialize(true);
            (link, commands, outbox)
        });
        crate::play::mailbox::lock(&link.mailbox)
            .cyclopedia_character
            .change_target(Some(target));
        deliver_cyclopedia(
            link,
            commands,
            outbox,
            Intent::ProfileBadges,
            &bytes,
            &reply,
        )?;
        let peer = link.cyclopedia_character_panel();
        match public {
            Some(public) => {
                assert_eq!(reply.status, CommandStatus::Accepted, "{step}");
                let profile = peer.profile.as_ref().ok_or("panel has no peer profile")?;
                assert_eq!(profile.character, target, "{step}");
                assert_eq!(Some(profile.name.as_str()), inviter.as_deref(), "{step}");
                assert_eq!(
                    profile
                        .badges
                        .iter()
                        .map(|badge_id| badge_id.id())
                        .collect::<Vec<_>>(),
                    public.then_some(badge).into_iter().collect::<Vec<_>>(),
                    "{step}"
                );
            }
            None => {
                assert_eq!(reply.status, CommandStatus::Rejected, "{step}");
                let payload: &[u8] = if step == "revoked-peer-profile-base" {
                    &[]
                } else {
                    &[1]
                };
                assert_eq!(reply.payload, payload, "{step}");
                assert!(peer.feedback.is_some(), "{step}: refusal feedback missing");
                assert!(peer.profile.is_none(), "{step}");
            }
        }
    }
    Ok(())
}

fn deliver_cyclopedia(
    link: &crate::play::PlayLink,
    commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    outbox: &crate::play::Outbox,
    intent: Intent,
    bytes: &[u8],
    reply: &GatedCommandResult,
) -> TestResult {
    assert!(link.cyclopedia_character_request(intent));
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("Cyclopedia control did not dispatch a feature command".into());
    };
    assert_eq!(command.capability, 199);
    assert_eq!(command.payload, bytes);
    outbox.cyclopedia_character_result(reply);
    assert!(!link.cyclopedia_character_panel().pending);
    assert!(
        commands.try_recv().is_err(),
        "unexpected extra Cyclopedia command"
    );
    Ok(())
}
