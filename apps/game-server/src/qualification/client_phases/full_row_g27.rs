//! G27: account friends and badge visibility (caps 43 and 199).
//! Two sessions (the two provisioned accounts): both choose a main character, the first invites
//! the second by its main-character name, the inviter's own accept is refused (code 10), the
//! invitee accepts, the inviter sees the main character, and a revoke empties the list. Badge
//! visibility is driven through the Cyclopedia badge request for Fledgeling Hero.
//! Fresh sessions verify the changed friend state and the stored badge preferences.
use super::*;
use oteryn_dev_client::DevClientSession;
use sqlx::Connection;

// The version-one badge registry assigns Fledgeling Hero wire id 1.
const FLEDGELING_HERO: u8 = 1;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(180), verdict::observe(journey(clients)))
            .await;
    let (status, detail) = match result {
        Ok(Ok(detail)) => ("PASS", token(&detail)),
        Ok(Err(error)) => ("FAIL", token(&error.to_string())),
        Err(_) => ("FAIL", "step=journey;observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=G27.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn token(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join("-")
}

async fn logout(clients: &SeamClients<'_>, client: &mut DevClientSession) -> TestResult {
    use oteryn_dev_client::SessionEvent;
    use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;

    // Level-one sorcerer with the pinned Newhaven starter kit (222.70 oz carried).
    let mut capacity = super::harness_support::CapacityAssertions::new(
        client.selected_capabilities(),
        InventoryCapacity {
            capacity: 60_000,
            free: 37_730,
        },
        22_270,
        1,
    )?;
    super::harness_support::asserted_logout(client, clients.url).await?;
    let mut capacity_frames = 0;
    for event in client.session_mut().take_events() {
        match event {
            SessionEvent::InventoryCapacity(delta) => {
                capacity_frames += 1;
                if capacity_frames > 1 {
                    return Err("step=logout observed=duplicate-capacity-frame".into());
                }
                capacity.observe_capacity(delta.value, delta.server_sequence, &mut None)?
            }
            SessionEvent::Inventory(_)
            | SessionEvent::ContainerViews(_)
            | SessionEvent::OpenContainer(_)
            | SessionEvent::AchievementEarned(_) => {
                return Err(format!("step=logout observed=collateral:{event:?}").into());
            }
            _ => {}
        }
    }
    capacity.require_initial_capacity()
}

async fn character_name(clients: &SeamClients<'_>, index: usize) -> TestResult<String> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let name: String = sqlx::query_scalar(
        "SELECT name FROM game_character_roots WHERE character_id = encode($1, 'hex')::uuid",
    )
    .bind(clients.characters[index].as_slice())
    .fetch_one(&mut database)
    .await?;
    database.close().await?;
    Ok(name)
}

use oteryn_dev_client::client_runtime::raw_feature;
use oteryn_dev_client::client_ui::cyclopedia_character as cyc;
use oteryn_dev_client::client_ui::vip as vip_panel;
use oteryn_protocol_oteryn::{character_info, vip};

fn capture(
    client: &DevClientSession,
    step: &str,
    request: &[u8],
    reply: &raw_feature::GatedCommandResult,
) -> TestResult {
    if let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        let run = std::env::var("G27_CAPTURE_RUN")?;
        let path = std::path::Path::new(&root).join(format!("g27-{step}.json"));
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)?;
        use sha2::{Digest, Sha256};
        use std::io::Write;
        let bytes = serde_json::to_vec(&(
            run.as_str(),
            client.join_snapshot().game_session_id.as_bytes(),
            request,
            reply.command_id,
            reply.status as u32,
            reply.server_sequence,
            &reply.payload,
            step,
        ))?;
        (&file).write_all(&bytes)?;
        let digest: String = Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        evidence(&format!(
            "G27_CAPTURE run={run} step={step} sha256={digest}"
        ));
    }
    Ok(())
}

fn free_invite_entitlement_denied(line: &str) -> bool {
    let has = |value| line.split_whitespace().any(|field| field == value);
    has("operation=FriendInvite")
        && has("premium_class=NoEntitlement")
        && has("premium_state=not_current")
        && (has("pull_error=none") || has("pull_error=fresh_floor"))
}

#[test]
fn free_invite_rejects_backoff_and_authority_unavailable() {
    assert!(free_invite_entitlement_denied(
        "operation=FriendInvite premium_class=NoEntitlement premium_state=not_current pull_error=fresh_floor"
    ));
    assert!(!free_invite_entitlement_denied(
        "operation=FriendInvite premium_class=NoEntitlement premium_state=pull_failed pull_error=backoff"
    ));
    assert!(!free_invite_entitlement_denied(
        "operation=FriendInvite premium_class=AuthorityUnavailable premium_state=not_current pull_error=none"
    ));
}

async fn friends(
    client: &mut DevClientSession,
    operation: vip::Operation,
    number: u64,
    text: &str,
    evidence_step: Option<&str>,
) -> TestResult<(u8, serde_json::Value)> {
    friends_with_probe(client, operation, number, text, evidence_step, None).await
}

async fn friends_with_probe(
    client: &mut DevClientSession,
    operation: vip::Operation,
    number: u64,
    text: &str,
    evidence_step: Option<&str>,
    probe_target: Option<[u8; 16]>,
) -> TestResult<(u8, serde_json::Value)> {
    let mut panel = vip_panel::VipPanel {
        selected: true,
        ..Default::default()
    };
    let intent = match operation {
        vip::Operation::MainCharacter => vip_panel::Intent::MainCharacter,
        vip::Operation::FriendInvite => vip_panel::Intent::FriendInvite(text.into()),
        vip::Operation::FriendAccept => vip_panel::Intent::FriendAccept(number),
        vip::Operation::FriendRevoke => vip_panel::Intent::FriendRevoke(number),
        vip::Operation::FriendsQuery => vip_panel::Intent::FriendsQuery(number),
        vip::Operation::Query => vip_panel::Intent::Query(number),
        _ => return Err(format!("unexpected G27 VIP operation {operation:?}").into()),
    };
    let command = vip_panel::request(&mut panel, intent).ok_or("G27 VIP panel refused intent")?;
    use oteryn_dev_client::client_runtime::vip::{VipResponse, send_with_refresh};
    let mut exchange = (client, None, operation, evidence_step, probe_target);
    let (_, displayed) = send_with_refresh(&mut exchange, &command, |state, request| {
        Box::pin(async move {
            let (client, first, operation, evidence_step, probe_target) = state;
            let session = client.join_snapshot().game_session_id;
            let clock = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
            let sent_ms = clock()?.as_millis();
            let started = std::time::Instant::now();
            let refresh = first.is_some();
            let step = evidence_step.unwrap_or("uncaptured");
            evidence(&format!(
                "row=G27.full event=vip_send session={session:?} step={step} operation={operation:?} refresh={refresh} sent_ms={sent_ms}"
            ));
            let vip_command = (vip::CAPABILITY_VIP_V1, request.kind, request.payload.as_slice());
            let mut invite_reply = None;
            let response = if let Some(target) = probe_target.take() {
                let mut panel = cyc::CyclopediaCharacterPanel {
                    selected: true,
                    target: Some(target),
                    ..Default::default()
                };
                let probe = cyc::request(&mut panel, cyc::Intent::ProfileBadges)
                    .ok_or("G27 probe panel refused intent")?;
                let commands = [vip_command, (probe.capability, probe.kind, probe.payload.as_slice())];
                let [invite, read] = client.session_mut().gated_command_pair(
                    commands,
                    |index, replied, command_id| {
                        let command = ["free-invite", "concurrent-profile-read"][index];
                        let phase = if replied { "reply_read" } else { "write_complete" };
                        if let Ok(now) = clock() {
                            if index == 0 && replied {
                                invite_reply = Some((now.as_millis(), started.elapsed().as_millis()));
                            }
                            evidence(&format!(
                                "row=G27.full event=vip_overlap session={session:?} command={command} phase={phase} command_id={command_id} ts_us={}",
                                now.as_micros()
                            ));
                        }
                    },
                ).await?;
                if !profile_authorization_denied(&read) {
                    return Err(format!("step=concurrent-profile-read observed={read:?}").into());
                }
                evidence(&format!(
                    "row=G27.full step=concurrent-profile-read command_id={} server_sequence={} outcome=authorization_denied",
                    read.command_id, read.server_sequence
                ));
                invite
            } else {
                client.session_mut().gated_command(vip_command.0, vip_command.1, vip_command.2).await?
            };
            let (reply_ms, elapsed_ms) = match invite_reply {
                Some(timing) => timing,
                None => (clock()?.as_millis(), started.elapsed().as_millis()),
            };
            evidence(&format!(
                "row=G27.full event=vip_reply session={session:?} step={step} operation={operation:?} refresh={refresh} command_id={} server_sequence={} sent_ms={sent_ms} reply_ms={reply_ms} elapsed_ms={elapsed_ms}",
                response.command_id, response.server_sequence
            ));
            if response.status != CommandStatus::Accepted {
                return Err(format!(
                    "step=vip-{operation:?} observed=status:{:?}",
                    response.status
                )
                .into());
            }
            let result = vip::decode_result(&response.payload)
                .map_err(|error| format!("step=vip-decode observed={error:?}"))?;
            if first.is_none() && !operation.is_query() && !result.view.is_empty() {
                return Err(
                    format!("step=vip-{operation:?} observed=unexpected-write-view").into(),
                );
            }
            if step == "free-invite" {
                let path = std::env::var_os("NODE_BOOT_ASSERTED_LOGOUT_LOG")
                    .ok_or("free invite requires live server decision evidence")?;
                let log = std::fs::read_to_string(path)?;
                let session_field = format!("game_session_id={}", uuid_text(session.as_bytes()));
                let command_field = format!("command_id={}", response.command_id);
                let mut decisions = log.lines().filter(|line| {
                    let has = |value| line.split_whitespace().any(|field| field == value);
                    has("event=vip_premium_gate_refused")
                        && has(&session_field)
                        && has(&command_field)
                });
                let decision = decisions.next().ok_or("free invite decision missing")?;
                if decisions.next().is_some() || !free_invite_entitlement_denied(decision) {
                    return Err(format!("step=free-invite observed=wrong-premium-decision {decision}").into());
                }
                evidence(decision);
            }
            if let Some(step) = evidence_step {
                let step = if first.is_some() {
                    format!("{step}-refresh")
                } else {
                    step.to_owned()
                };
                capture(client, &step, &request.payload, &response)?;
            }
            let decoded = VipResponse {
                status: response.status,
                result,
            };
            if first.is_none() {
                *first = Some(decoded.result.clone());
            } else if decoded.result.code != 1 || decoded.result.view.is_empty() {
                return Err("Social refresh did not return a successful view".into());
            }
            Ok::<_, Box<dyn std::error::Error>>(decoded)
        })
    })
    .await?;
    vip_panel::apply_result(&mut panel, &displayed);
    let result = exchange.1.ok_or("missing Social action result")?;
    let view = if displayed.result.view.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_str(&displayed.result.view)?
    };
    Ok((result.code, view))
}

async fn panel_call(
    client: &mut DevClientSession,
    panel: &mut cyc::CyclopediaCharacterPanel,
    intent: cyc::Intent,
    evidence_step: Option<&str>,
) -> TestResult<bool> {
    let command = cyc::request(panel, intent).ok_or_else(|| {
        format!(
            "step=cyclopedia-request observed=local-refusal:{:?}",
            panel.feedback
        )
    })?;
    let reply = client
        .session_mut()
        .gated_command(command.capability, command.kind, &command.payload)
        .await?;
    if let Some(step) = evidence_step {
        capture(client, step, &command.payload, &reply)?;
    }
    if let cyc::Intent::SetBadgeVisibility { badge, public } = intent
        && !badge_set_acknowledged(&reply, badge, public)
    {
        return Err(format!(
                "step=badge-set-ack observed=status:{:?},sequence:{},payload:{:?};needed=accepted-visibility-{badge}-{public}",
                reply.status, reply.server_sequence, reply.payload
            ).into());
    }
    Ok(cyc::apply_result(panel, &reply))
}

// Only a fresh, typed acknowledgment with the requested value can prove a setter.
fn badge_set_acknowledged(
    reply: &raw_feature::GatedCommandResult,
    badge: u8,
    public: bool,
) -> bool {
    use oteryn_protocol_oteryn::cyclopedia_character::badge_visibility::Reply;
    reply.status == CommandStatus::Accepted
        && Reply::decode(&reply.payload).is_ok_and(|state| {
            state.earned.iter().map(|earned| earned.id()).eq([badge])
                && state
                    .hidden
                    .iter()
                    .map(|hidden| hidden.id())
                    .eq((!public).then_some(badge))
        })
}

#[cfg(test)]
mod badge_ack_tests {
    use super::*;
    use oteryn_protocol_oteryn::cyclopedia_character::{Badge, badge_visibility::Reply};

    #[test]
    fn setter_requires_fresh_typed_acknowledgment_of_requested_visibility() -> TestResult {
        let badge = Badge::FledgelingHero;
        let mut reply = raw_feature::GatedCommandResult {
            command_id: 1,
            status: CommandStatus::Accepted,
            server_sequence: 1,
            payload: Reply {
                earned: vec![badge],
                hidden: vec![badge],
            }
            .encode()
            .map_err(|_| "badge acknowledgment test encoding failed")?,
        };
        assert!(badge_set_acknowledged(&reply, badge.id(), false));
        assert!(!badge_set_acknowledged(&reply, badge.id(), true));
        reply.status = CommandStatus::DuplicateReplay;
        assert!(!badge_set_acknowledged(&reply, badge.id(), false));
        reply.status = CommandStatus::Accepted;
        reply.payload = vec![1, badge.id()];
        assert!(!badge_set_acknowledged(&reply, badge.id(), true));
        reply.payload = Reply {
            earned: vec![],
            hidden: vec![],
        }
        .encode()
        .map_err(|_| "badge acknowledgment test encoding failed")?;
        assert!(!badge_set_acknowledged(&reply, badge.id(), true));
        reply.payload = Reply {
            earned: vec![badge],
            hidden: vec![],
        }
        .encode()
        .map_err(|_| "badge acknowledgment test encoding failed")?;
        assert!(badge_set_acknowledged(&reply, badge.id(), true));
        reply.payload = Reply {
            earned: vec![badge, Badge::VeteranHero],
            hidden: vec![],
        }
        .encode()
        .map_err(|_| "badge acknowledgment test encoding failed")?;
        assert!(!badge_set_acknowledged(&reply, badge.id(), true));
        Ok(())
    }
}

async fn expect_friends(
    client: &mut DevClientSession,
    step: &str,
    main: Option<&str>,
    peer: Option<(&str, &str, Option<&str>)>,
) -> TestResult<Option<u64>> {
    let (code, view) = friends(
        client,
        vip::Operation::FriendsQuery,
        0,
        "",
        match step {
            "main-a-before"
            | "main-b-before"
            | "accepted-view-invitee"
            | "accepted-after-relog-invitee"
            | "revoked-after-relog-invitee"
            | "incoming-after-relog"
            | "outgoing-after-relog" => Some(step),
            _ => None,
        },
    )
    .await?;
    check_friend_view(step, code, &view, main, peer)
}

fn check_friend_view(
    step: &str,
    code: u8,
    view: &serde_json::Value,
    main: Option<&str>,
    peer: Option<(&str, &str, Option<&str>)>,
) -> TestResult<Option<u64>> {
    let handle = view["account_friends"][0]["handle"].as_u64();
    let expected = match peer {
        Some((name, state, peer_main)) => {
            let handle = handle
                .filter(|handle| *handle != 0)
                .ok_or_else(|| format!("step={step} observed=missing-or-invalid-friend-handle"))?;
            serde_json::json!([{
                "handle": handle, "name": name, "state": state, "main_character": peer_main,
            }])
        }
        None => serde_json::json!([]),
    };
    let expected_main = serde_json::json!(main);
    if code != 1
        || view.get("main_character") != Some(&expected_main)
        || view["next_friend"] != 0
        || view["account_friends"] != expected
    {
        return Err(format!("step={step} observed=code:{code},view:{view};needed=main:{expected_main},friends:{expected}").into());
    }
    Ok(handle)
}

fn check_main_prestate(step: &str, code: u8, view: &serde_json::Value) -> TestResult {
    if code != 1
        || view["next_friend"] != 0
        || view["account_friends"].as_array().map(Vec::len) != Some(0)
        || view.get("main_character") != Some(&serde_json::Value::Null)
    {
        return Err(format!("step={step} observed=invalid-main-prestate:{view}").into());
    }
    Ok(())
}

#[test]
fn g27_rejects_preselected_main_and_unusable_refresh_handle() -> TestResult {
    let mut pre = serde_json::json!({
        "main_character": null, "next_friend": 0, "account_friends": []
    });
    check_main_prestate("main-a-before", 1, &pre)?;
    pre["main_character"] = "Alice".into();
    assert!(check_main_prestate("main-a-before", 1, &pre).is_err());
    pre["main_character"] = "".into();
    assert!(check_main_prestate("main-a-before", 1, &pre).is_err());

    let mut refreshed = serde_json::json!({
        "main_character": "Alice", "next_friend": 0,
        "account_friends": [{"handle": 1, "name": "Bob", "state": "outgoing", "main_character": null}]
    });
    let outgoing = Some(("Bob", "outgoing", None));
    assert_eq!(
        check_friend_view("invite-refresh", 1, &refreshed, Some("Alice"), outgoing)?,
        Some(1)
    );
    refreshed["account_friends"][0]["handle"] = 0.into();
    assert!(check_friend_view("invite-refresh", 1, &refreshed, Some("Alice"), outgoing).is_err());
    Ok(())
}

// Item handles are scoped to a GameSession. Compare the durable item identities and
// placements instead, including children of every carried container.
async fn carried_items(clients: &SeamClients<'_>, index: usize) -> TestResult<serde_json::Value> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let items = sqlx::query_scalar(
        "WITH RECURSIVE
         roots AS (
             SELECT item_instance_id, to_jsonb(s) AS placement
             FROM game_item_container_slots s WHERE character_id = encode($1, 'hex')::uuid
             UNION ALL
             SELECT item_instance_id, to_jsonb(s)
             FROM game_character_equipment_slots s WHERE character_id = encode($1, 'hex')::uuid
         ), edges AS (
             SELECT item_instance_id, parent_item_instance_id, to_jsonb(e) AS placement
             FROM game_item_container_entries e
             UNION ALL
             SELECT item_instance_id, parent_item_instance_id, to_jsonb(e)
             FROM game_item_nested_entries e
         ), carried AS (
             SELECT item_instance_id, placement, ARRAY[item_instance_id] AS path FROM roots
             UNION ALL
             SELECT e.item_instance_id, e.placement, c.path || e.item_instance_id
             FROM carried c JOIN edges e ON e.parent_item_instance_id = c.item_instance_id
             WHERE NOT e.item_instance_id = ANY(c.path)
         )
         SELECT coalesce(jsonb_agg(jsonb_build_array(c.placement, to_jsonb(i))
                                   ORDER BY c.path), '[]'::jsonb)
         FROM carried c JOIN game_item_instances i USING (item_instance_id)",
    )
    .bind(clients.characters[index].as_slice())
    .fetch_one(&mut database)
    .await?;
    database.close().await?;
    Ok(items)
}

async fn relog(
    clients: &SeamClients<'_>,
    mut client: DevClientSession,
    tag: u8,
    index: usize,
) -> TestResult<DevClientSession> {
    let session = client.join_snapshot().game_session_id;
    let items = carried_items(clients, index).await?;
    logout(clients, &mut client).await?;
    drop(client);
    let fresh = super::client_row_p12c::connect_p12c(clients, tag, index).await?;
    if carried_items(clients, index).await? != items {
        return Err(format!(
            "step=relog account-index={index} observed=collateral-inventory-or-containers"
        )
        .into());
    }
    if fresh.join_snapshot().game_session_id == session {
        return Err(format!("step=relog account-index={index} observed=reused-session").into());
    }
    Ok(fresh)
}

async fn expect_badges(
    client: &mut DevClientSession,
    step: &str,
    hidden: &[u8],
) -> TestResult<cyc::CyclopediaCharacterPanel> {
    let mut panel = cyc::CyclopediaCharacterPanel {
        selected: true,
        ..Default::default()
    };
    let badge = FLEDGELING_HERO;
    if !panel_call(
        client,
        &mut panel,
        cyc::Intent::Badges,
        match step {
            "badge-initial" | "badge-hide-after-relog" | "badge-restore-after-relog" => Some(step),
            _ => None,
        },
    )
    .await?
        || !panel.badge_visibility_known
        || !panel
            .badges
            .as_ref()
            .is_some_and(|earned| earned.as_slice() == [badge])
        || !panel
            .server_hidden_badges
            .iter()
            .copied()
            .eq(hidden.iter().copied())
    {
        return Err(format!(
            "step={step} observed=earned:{:?},hidden:{:?},known:{};needed=earned-{badge},hidden:{hidden:?}",
            panel.badges, panel.server_hidden_badges, panel.badge_visibility_known
        )
        .into());
    }
    Ok(panel)
}

async fn peer_profile(
    peer: &mut DevClientSession,
    target: [u8; 16],
    step: &str,
) -> TestResult<raw_feature::GatedCommandResult> {
    let mut panel = cyc::CyclopediaCharacterPanel {
        selected: true,
        target: Some(target),
        ..Default::default()
    };
    let command = cyc::request(&mut panel, cyc::Intent::ProfileBadges)
        .ok_or("G27 profile panel refused intent")?;
    let reply = peer
        .session_mut()
        .gated_command(command.capability, command.kind, &command.payload)
        .await
        .map_err(|error| format!("step={step} {error}"))?;
    capture(peer, step, &command.payload, &reply)?;
    if reply.status != CommandStatus::Accepted {
        evidence(&format!(
            "row=G27.full step={step} session={:?} command_id={} server_sequence={} status={:?} payload={:?}",
            peer.join_snapshot().game_session_id,
            reply.command_id,
            reply.server_sequence,
            reply.status,
            reply.payload
        ));
    }
    let applied = cyc::apply_result(&mut panel, &reply);
    if applied != (reply.status == CommandStatus::Accepted) {
        return Err(format!("step={step} observed=profile-panel-disagrees-with-reply").into());
    }
    Ok(reply)
}

fn profile_authorization_denied(reply: &raw_feature::GatedCommandResult) -> bool {
    reply.status == CommandStatus::Rejected
        && reply.payload == [character_info::CharacterInfoRefusal::AuthorizationDenied as u8]
}

async fn expect_peer_profile_refused(
    peer: &mut DevClientSession,
    target: [u8; 16],
    step: &str,
) -> TestResult {
    let reply = peer_profile(peer, target, step).await?;
    if !profile_authorization_denied(&reply) {
        return Err(format!(
            "step={step} observed=status:{:?},payload:{:?};needed=authorization-denied",
            reply.status, reply.payload
        )
        .into());
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn profile_refusal_rejects_accepted_or_disclosing_reply() {
    let mut reply = raw_feature::GatedCommandResult {
        command_id: 1,
        status: CommandStatus::Accepted,
        server_sequence: 1,
        payload: vec![],
    };
    assert!(!profile_authorization_denied(&reply));
    reply.status = CommandStatus::Rejected;
    reply.payload.push(132);
    assert!(!profile_authorization_denied(&reply));
    reply.payload.clear();
    assert!(!profile_authorization_denied(&reply));
    reply
        .payload
        .push(character_info::CharacterInfoRefusal::AuthorizationDenied as u8);
    assert!(profile_authorization_denied(&reply));
}

async fn expect_peer_profile_badge(
    peer: &mut DevClientSession,
    target: [u8; 16],
    name: &str,
    badge: u8,
    public: bool,
    step: &str,
) -> TestResult {
    use oteryn_protocol_oteryn::cyclopedia_character::profile;
    let reply = peer_profile(peer, target, step).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "step={step} observed=status:{:?},command:{},sequence:{},payload:{:?}",
            reply.status, reply.command_id, reply.server_sequence, reply.payload
        )
        .into());
    }
    let view = profile::Profile::decode(&reply.payload)
        .map_err(|error| format!("step=peer-badge-profile observed=decode:{error:?}"))?;
    let exact_badges = view
        .badges
        .iter()
        .map(|earned| earned.id())
        .eq(public.then_some(badge));
    if view.character != target || view.name != name || !exact_badges {
        return Err(format!(
            "step=peer-badge-profile observed=name:{},badges:{:?};needed=name:{name},badge-{badge}-public:{public}",
            view.name, view.badges
        ).into());
    }
    Ok(())
}

// The wire view defaults to public when there is no stored preference.
async fn expect_badge_preference(
    clients: &SeamClients<'_>,
    badge: u8,
    public: Option<bool>,
) -> TestResult {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let stored: Vec<(String, i16, bool)> = sqlx::query_as(
        "SELECT account_id::text, badge, is_public FROM game_account_badge_visibility
         WHERE account_id IN ($1::text::uuid, $2::text::uuid)
         ORDER BY account_id, badge LIMIT 2",
    )
    .bind(&clients.accounts[0])
    .bind(&clients.accounts[1])
    .fetch_all(&mut database)
    .await?;
    database.close().await?;
    let expected: Vec<_> = public
        .map(|public| (clients.accounts[0].clone(), i16::from(badge), public))
        .into_iter()
        .collect();
    if stored != expected {
        return Err(
            format!("step=badge-preference observed={stored:?};needed={expected:?}").into(),
        );
    }
    Ok(())
}

fn fresh_vip_view_is_empty(view: &serde_json::Value) -> bool {
    view["next_entry"].as_u64() == Some(0)
        && view["consents"].as_array().is_some_and(Vec::is_empty)
        && view["entries"].as_array().is_some_and(Vec::is_empty)
}

#[cfg(test)]
#[test]
fn vip_exclusion_rejects_truncated_or_malformed_views() {
    use serde_json::json;
    assert!(fresh_vip_view_is_empty(
        &json!({"next_entry": 0, "entries": [], "consents": []})
    ));
    for view in [
        json!({"next_entry": 25, "entries": [{"name": "Other"}], "consents": []}),
        json!({"entries": [], "consents": []}),
        json!({"next_entry": "0", "entries": [], "consents": []}),
        json!({"next_entry": 0, "entries": [{"name": "Owner"}], "consents": []}),
        json!({"next_entry": 0, "entries": [{}], "consents": []}),
        json!({"next_entry": 0, "entries": [{"name": "Other"}], "consents": []}),
        json!({"next_entry": 0, "entries": []}),
        json!({"next_entry": 0, "entries": [], "consents": [{"inviter": "Owner", "accepted": true}]}),
        json!({"next_entry": 0, "entries": [], "consents": {}}),
    ] {
        assert!(!fresh_vip_view_is_empty(&view));
    }
}

async fn assert_inviter_premium(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::premium_overview::{self, Overview, State};

    let reply = client
        .session_mut()
        .gated_command(
            character_info::CAPABILITY_CHARACTER_INFO_V1,
            character_info::COMMAND_TYPE_CHARACTER_INFO,
            &[premium_overview::OPERATION],
        )
        .await?;
    let session = client.join_snapshot().game_session_id;
    if reply.status != CommandStatus::Accepted {
        return Err(
            format!("step=invite-premium-preflight session={session:?} reply={reply:?}").into(),
        );
    }
    let overview =
        Overview::decode(&reply.payload).ok_or("invalid Premium overview before invite")?;
    evidence(&format!(
        "row=G27.full step=invite-premium-preflight session={session:?} command_id={} server_sequence={} state={:?} authority_revision={} valid_for_us={}",
        reply.command_id,
        reply.server_sequence,
        overview.state,
        overview.authority_revision,
        overview.valid_for_us
    ));
    if overview.state != State::Active
        || overview.authority_revision == 0
        || overview.valid_for_us == 0
    {
        return Err(format!("step=invite-premium-preflight observed={overview:?}").into());
    }
    Ok(())
}

/// Read the account/world records independently of the Social projection.
async fn durable_social(
    clients: &SeamClients<'_>,
    step: &str,
    main_selected: bool,
    expected_relation: Option<bool>,
) -> TestResult {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let (world, peer_world): (String, String) = sqlx::query_as(
        "SELECT a.world_id::text, b.world_id::text
         FROM game_character_roots a CROSS JOIN game_character_roots b
         WHERE a.character_id = encode($1, 'hex')::uuid AND a.account_id = $2::text::uuid
           AND b.character_id = encode($3, 'hex')::uuid AND b.account_id = $4::text::uuid",
    )
    .bind(clients.characters[0].as_slice())
    .bind(&clients.accounts[0])
    .bind(clients.characters[1].as_slice())
    .bind(&clients.accounts[1])
    .fetch_one(&mut database)
    .await?;
    if world != uuid_text(&clients.world)
        || peer_world != world
        || clients.accounts[0] == clients.accounts[1]
    {
        return Err(format!(
            "step={step} expected distinct accounts in one world: {world}, {peer_world}"
        )
        .into());
    }
    for (account, character) in clients.accounts.iter().zip(clients.characters).take(2) {
        let state: Vec<Option<bool>> = sqlx::query_scalar(
            "SELECT CASE WHEN main_character IS NULL THEN NULL
                         ELSE main_character = encode($3, 'hex')::uuid END
             FROM game_account_social_profiles
             WHERE account_id = $1::text::uuid AND world_id = $2::text::uuid",
        )
        .bind(account)
        .bind(&world)
        .bind(character.as_slice())
        .fetch_all(&mut database)
        .await?;
        if (main_selected && state != [Some(true)])
            || (!main_selected && !matches!(state.as_slice(), [] | [None]))
        {
            return Err(format!(
                "step={step} account={account} unexpected durable main: {state:?}"
            )
            .into());
        }
    }
    let relations: Vec<(bool, bool)> = sqlx::query_as(
        "SELECT accepted, world_id = $3::text::uuid
             AND left_account = LEAST($1::text::uuid, $2::text::uuid)
             AND right_account = GREATEST($1::text::uuid, $2::text::uuid)
             AND requester = $1::text::uuid
             AND requester_name = (SELECT name FROM game_character_roots
                                   WHERE character_id = encode($4, 'hex')::uuid)
             AND target_name = (SELECT name FROM game_character_roots
                                WHERE character_id = encode($5, 'hex')::uuid)
         FROM game_account_friends
         WHERE left_account IN ($1::text::uuid, $2::text::uuid)
            OR right_account IN ($1::text::uuid, $2::text::uuid)
         LIMIT 2",
    )
    .bind(&clients.accounts[0])
    .bind(&clients.accounts[1])
    .bind(&world)
    .bind(clients.characters[0].as_slice())
    .bind(clients.characters[1].as_slice())
    .fetch_all(&mut database)
    .await?;
    database.close().await?;
    match (expected_relation, relations.as_slice()) {
        (None, []) => {}
        (Some(expected), [(actual, true)]) if expected == *actual => {}
        _ => {
            return Err(format!("step={step} unexpected durable friendship: {relations:?}").into());
        }
    }
    evidence(&format!(
        "row=G27.full step={step} world={world} durable_main_selected={main_selected} durable_relation={expected_relation:?}"
    ));
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let (name_a, name_b) = (
        character_name(clients, 0).await?,
        character_name(clients, 1).await?,
    );
    durable_social(clients, "before-main-selection", false, None).await?;
    let mut a = super::client_row_p12c::connect_p12c(clients, 0xd7, 0).await?;
    let mut b = super::client_row_p12c::connect_p12c(clients, 0xd8, 1).await?;
    let baseline = [
        carried_items(clients, 0).await?,
        carried_items(clients, 1).await?,
    ];
    for client in [&a, &b] {
        for capability in [vip::CAPABILITY_VIP_V1, 199] {
            if !client.selected_capabilities().contains(&capability) {
                return Err(
                    format!("step=admit observed=capability-{capability}-not-selected").into(),
                );
            }
        }
    }
    for (client, name, step) in [
        (&mut a, name_a.as_str(), "main-a"),
        (&mut b, name_b.as_str(), "main-b"),
    ] {
        let before = if step == "main-a" {
            "main-a-before"
        } else {
            "main-b-before"
        };
        let (before_code, before_view) =
            friends(client, vip::Operation::FriendsQuery, 0, "", Some(before)).await?;
        check_main_prestate(before, before_code, &before_view)?;
        let (code, refresh) =
            friends(client, vip::Operation::MainCharacter, 0, "", Some(step)).await?;
        check_friend_view(step, code, &refresh, Some(name), None)?;
        expect_friends(client, "main-character", Some(name), None).await?;
    }
    let (code, _) = friends_with_probe(
        &mut b,
        vip::Operation::FriendInvite,
        0,
        &name_a,
        Some("free-invite"),
        Some(clients.characters[0]),
    )
    .await?;
    if code != 10 {
        return Err(format!("step=free-invite observed=code:{code};needed=10").into());
    }
    durable_social(clients, "after-free-refusal", true, None).await?;
    assert_inviter_premium(&mut a).await?;
    let (code, refresh) = friends(
        &mut a,
        vip::Operation::FriendInvite,
        0,
        &name_b,
        Some("invite"),
    )
    .await?;
    if code != 1 {
        return Err(format!("step=invite observed=code:{code};needed=1").into());
    }
    let outgoing = Some((name_b.as_str(), "outgoing", None));
    let incoming = Some((name_a.as_str(), "incoming", None));
    let a_main = Some(name_a.as_str());
    let b_main = Some(name_b.as_str());
    let shown_handle = check_friend_view("invite-refresh", code, &refresh, a_main, outgoing)?;
    let queried_handle = expect_friends(&mut a, "outgoing", a_main, outgoing).await?;
    if shown_handle != queried_handle {
        return Err("step=invite-refresh observed=handle-differs-from-query".into());
    }
    expect_friends(&mut b, "incoming", b_main, incoming).await?;
    a = relog(clients, a, 0xd7, 0).await?;
    b = relog(clients, b, 0xd8, 1).await?;
    durable_social(clients, "pending-after-relog", true, Some(false)).await?;
    let outgoing_handle = expect_friends(&mut a, "outgoing-after-relog", a_main, outgoing)
        .await?
        .ok_or("step=outgoing-after-relog observed=no-handle")?;
    let incoming_handle = expect_friends(&mut b, "incoming-after-relog", b_main, incoming)
        .await?
        .ok_or("step=incoming-after-relog observed=no-handle")?;
    expect_peer_profile_refused(
        &mut b,
        clients.characters[0],
        "pending-peer-profile-after-relog",
    )
    .await?;
    let (self_accept, _) = friends(
        &mut a,
        vip::Operation::FriendAccept,
        outgoing_handle,
        "",
        Some("self-accept"),
    )
    .await?;
    if self_accept != 10 {
        return Err(format!("step=self-accept observed=code:{self_accept};needed=10").into());
    }
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let receipted: bool = sqlx::query_scalar(
        "SELECT EXISTS (
            SELECT 1
            FROM game_account_friend_receipts receipt
            JOIN game_account_friend_handles handle USING (game_session_id, character_id)
            JOIN game_account_friends relation ON relation.id = handle.relation_id
            JOIN game_character_roots actor ON actor.character_id = receipt.character_id
            WHERE receipt.game_session_id = encode($1,'hex')::uuid
              AND receipt.character_id = encode($2,'hex')::uuid
              AND receipt.request->>'op' = $3
              AND receipt.request->>'number' = $4
              AND receipt.request->'valid' = 'true'::jsonb
              AND receipt.result->>'code' = '10'
              AND handle.handle = $4::text::bigint
              AND relation.requester = actor.account_id
              AND NOT relation.accepted
        )",
    )
    .bind(a.join_snapshot().game_session_id.as_bytes().as_slice())
    .bind(clients.characters[0].as_slice())
    .bind((vip::Operation::FriendAccept as u8).to_string())
    .bind(outgoing_handle.to_string())
    .fetch_one(&mut database)
    .await?;
    database.close().await?;
    if !receipted {
        return Err("step=self-accept observed=no-receipted-outgoing-refusal".into());
    }
    let a_after =
        expect_friends(&mut a, "self-accept-unchanged-outgoing", a_main, outgoing).await?;
    let b_after =
        expect_friends(&mut b, "self-accept-unchanged-incoming", b_main, incoming).await?;
    if a_after != Some(outgoing_handle) || b_after != Some(incoming_handle) {
        return Err("step=self-accept observed=handles-changed".into());
    }
    let (code, refresh) = friends(
        &mut b,
        vip::Operation::FriendAccept,
        incoming_handle,
        "",
        Some("accept"),
    )
    .await?;
    if code != 1 {
        return Err(format!("step=accept observed=code:{code};needed=1").into());
    }
    let a_friend = Some((name_b.as_str(), "friend", b_main));
    let b_friend = Some((name_a.as_str(), "friend", a_main));
    expect_friends(&mut a, "accepted-view-inviter", a_main, a_friend).await?;
    let shown_handle = check_friend_view("accept-refresh", code, &refresh, b_main, b_friend)?;
    let queried_handle = expect_friends(&mut b, "accepted-view-invitee", b_main, b_friend).await?;
    if shown_handle != queried_handle {
        return Err("step=accept-refresh observed=handle-differs-from-query".into());
    }

    // Account friendship must be sufficient for the Social profile route.
    // Verify the peer cannot fall through to character VIP authorization.
    let (query, view) =
        friends(&mut b, vip::Operation::Query, 0, "", Some("vip-exclusion")).await?;
    if query != 1 || !fresh_vip_view_is_empty(&view) {
        return Err(format!(
            "step=friend-profile-without-vip observed=code:{query},next-entry:{},entries:{},consents:{}",
            view["next_entry"], view["entries"], view["consents"]
        )
        .into());
    }

    let badge = FLEDGELING_HERO;
    expect_peer_profile_badge(
        &mut b,
        clients.characters[0],
        &name_a,
        badge,
        true,
        "peer-public",
    )
    .await?;
    expect_badges(&mut a, "badge-initial", &[]).await?;
    expect_badge_preference(clients, badge, None).await?;
    for (public, before, after, step) in [
        (false, &[][..], &[badge][..], "badge-hide"),
        (true, &[badge][..], &[][..], "badge-restore"),
    ] {
        let mut panel = expect_badges(&mut a, step, before).await?;
        if !panel_call(
            &mut a,
            &mut panel,
            cyc::Intent::SetBadgeVisibility { badge, public },
            Some(if public {
                "badge-set-public"
            } else {
                "badge-set-private"
            }),
        )
        .await?
        {
            return Err(format!("step={step} observed=reply-not-applied").into());
        }
        expect_badges(&mut a, step, after).await?;
        a = relog(clients, a, 0xd7, 0).await?;
        expect_badges(&mut a, &format!("{step}-after-relog"), after).await?;
        expect_badge_preference(clients, badge, Some(public)).await?;
        expect_peer_profile_badge(
            &mut b,
            clients.characters[0],
            &name_a,
            badge,
            public,
            if public {
                "peer-restored"
            } else {
                "peer-hidden"
            },
        )
        .await?;
    }
    b = relog(clients, b, 0xd8, 1).await?;
    durable_social(clients, "accepted-after-relog", true, Some(true)).await?;
    expect_friends(&mut a, "accepted-after-relog-inviter", a_main, a_friend).await?;
    let accepted_handle = expect_friends(&mut b, "accepted-after-relog-invitee", b_main, b_friend)
        .await?
        .ok_or("step=accepted-after-relog-invitee observed=no-handle")?;

    let (code, refresh) = friends(
        &mut b,
        vip::Operation::FriendRevoke,
        accepted_handle,
        "",
        Some("revoke"),
    )
    .await?;
    if code != 1 {
        return Err(format!("step=revoke observed=code:{code};needed=1").into());
    }
    check_friend_view("revoke-refresh", code, &refresh, b_main, None)?;
    expect_friends(&mut a, "revoked-inviter", a_main, None).await?;
    expect_friends(&mut b, "revoked-invitee", b_main, None).await?;
    expect_peer_profile_refused(&mut b, clients.characters[0], "revoked-peer-profile").await?;
    a = relog(clients, a, 0xd7, 0).await?;
    b = relog(clients, b, 0xd8, 1).await?;
    durable_social(clients, "revoked-after-relog", true, None).await?;
    expect_friends(&mut a, "revoked-after-relog-inviter", a_main, None).await?;
    expect_friends(&mut b, "revoked-after-relog-invitee", b_main, None).await?;
    expect_peer_profile_refused(
        &mut b,
        clients.characters[0],
        "revoked-peer-profile-after-relog",
    )
    .await?;
    logout(clients, &mut a).await?;
    logout(clients, &mut b).await?;
    let mut base = connect_character_with_capabilities(
        clients,
        0xd8,
        1,
        oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES,
    )
    .await?;
    if base
        .selected_capabilities()
        .contains(&character_info::CAPABILITY_CHARACTER_INFO_REFUSAL_V1)
    {
        return Err("base profile session selected qualification-only refusal capability".into());
    }
    let log_path = std::env::var_os("NODE_BOOT_ASSERTED_LOGOUT_LOG")
        .ok_or("legacy profile refusal requires live server decision evidence")?;
    let log_offset = std::fs::metadata(&log_path)?.len();
    let reply = peer_profile(
        &mut base,
        clients.characters[0],
        "revoked-peer-profile-base",
    )
    .await?;
    if reply.status != CommandStatus::Rejected || !reply.payload.is_empty() {
        return Err(format!("base profile denial wire mismatch: {reply:?}").into());
    }
    // The legacy capability deliberately omits the refusal byte. Bind the reason to
    // the server records appended while this was the only active row session.
    use std::io::{Read, Seek, SeekFrom};
    let mut server_log = std::fs::File::open(log_path)?;
    server_log.seek(SeekFrom::Start(log_offset))?;
    let mut tail = String::new();
    server_log.read_to_string(&mut tail)?;
    let command = format!("command_id={}", reply.command_id);
    let mut decisions = tail.lines().filter(|line| {
        line.split_whitespace()
            .any(|field| field == "event=cyclopedia_profile_refused")
            && line.split_whitespace().any(|field| field == command)
    });
    let decision = decisions
        .next()
        .ok_or("legacy profile refusal decision missing")?;
    if decisions.next().is_some()
        || !decision
            .split_whitespace()
            .any(|field| field == "kind=authorization_denied")
    {
        return Err(format!("step=revoked-peer-profile-base observed={decision}").into());
    }
    evidence(decision);
    logout(clients, &mut base).await?;
    for (index, items) in baseline.iter().enumerate() {
        if &carried_items(clients, index).await? != items {
            return Err(format!(
                "step=journey account-index={index} observed=collateral-inventory-or-containers"
            )
            .into());
        }
    }
    Ok(format!(
        "friends-and-badge-{badge}-hidden-and-restored-after-relog"
    ))
}
