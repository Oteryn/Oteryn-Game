//! G27: account friends and badge visibility (caps 43 and 199).
//! Two sessions (the two provisioned accounts): both choose a main character, the first invites
//! the second by its main-character name, the inviter's own accept is refused (code 10), the
//! invitee accepts, the inviter sees the main character, and a revoke empties the list. Before
//! the revoke, the inviter hides and restores a badge through the Cyclopedia badge request.
//! The badge is earned at the inviter's admission from a seeded Platform loyalty projection of
//! 101 points (more than 100 grants Tibia Loyalist grade 1). The friendship is revoked even
//! when the badge leg fails. Only the owner's view of the visibility is served to a client.
use super::*;
use oteryn_dev_client::DevClientSession;
use sqlx::Connection;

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
use oteryn_protocol_oteryn::vip;

async fn friends(
    client: &mut DevClientSession,
    operation: vip::Operation,
    number: u64,
    text: &str,
) -> TestResult<(u8, serde_json::Value)> {
    let (kind, bytes) = vip::encode_request(&vip::Request {
        operation,
        number,
        text: text.into(),
        icon: 0,
        notify: false,
        groups: vec![],
    })
    .map_err(|error| format!("step=vip-encode observed={error:?}"))?;
    // A busy durability holder refuses without executing; the player presses again.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let response = loop {
        let response = client
            .session_mut()
            .gated_command(vip::CAPABILITY_VIP_V1, kind, &bytes)
            .await?;
        if response.status != CommandStatus::Rejected
            || response.payload != oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL
            || tokio::time::Instant::now() >= deadline
        {
            break response;
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    };
    if response.status != CommandStatus::Accepted {
        return Err(format!(
            "step=vip-{operation:?} observed=status:{:?},payload:{:?}",
            response.status, response.payload
        )
        .into());
    }
    let result = vip::decode_result(&response.payload)
        .map_err(|error| format!("step=vip-decode observed={error:?}"))?;
    let view = if result.view.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_str(&result.view)?
    };
    Ok((result.code, view))
}

async fn panel_call(
    client: &mut DevClientSession,
    panel: &mut cyc::CyclopediaCharacterPanel,
    intent: cyc::Intent,
) -> TestResult<bool> {
    let command = cyc::request(panel, intent).ok_or_else(|| {
        format!(
            "step=cyclopedia-request observed=local-refusal:{:?}",
            panel.feedback
        )
    })?;
    let reply = raw_feature::send(client.session_mut(), &command).await?;
    Ok(cyc::apply_result(panel, &reply))
}

/// Loyalty is Platform authority; the run has no Platform, so project the points directly.
async fn seed_loyalty(clients: &SeamClients<'_>, index: usize) -> TestResult {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    sqlx::query(
        "INSERT INTO game_account_loyalty_projections AS current(account_id,loyalty_points,platform_revision)
         VALUES($1::uuid,101,1)
         ON CONFLICT (account_id) DO UPDATE SET
             loyalty_points=greatest(current.loyalty_points,101),
             platform_revision=current.platform_revision+1",
    )
    .bind(&clients.accounts[index])
    .execute(&mut database)
    .await?;
    database.close().await?;
    Ok(())
}

/// Hide and restore the first earned badge, returning its id.
async fn badge_visibility(client: &mut DevClientSession) -> TestResult<u8> {
    let mut panel = cyc::CyclopediaCharacterPanel {
        selected: true,
        ..Default::default()
    };
    if !panel_call(client, &mut panel, cyc::Intent::Badges).await? {
        return Err("step=badges observed=reply-not-applied".into());
    }
    let badge = *panel
        .badges
        .as_ref()
        .and_then(|earned| earned.first())
        .ok_or("step=badges observed=none-earned;needed=earned-badge")?;
    if !panel_call(
        client,
        &mut panel,
        cyc::Intent::SetBadgeVisibility {
            badge,
            public: false,
        },
    )
    .await?
    {
        return Err("step=badge-hide observed=reply-not-applied".into());
    }
    if !panel_call(client, &mut panel, cyc::Intent::Badges).await?
        || !panel.badge_visibility_known
        || !panel.server_hidden_badges.contains(&badge)
    {
        return Err(format!(
            "step=badge-hide observed=server-hidden:{:?};known:{};needed=contains-{badge}",
            panel.server_hidden_badges, panel.badge_visibility_known
        )
        .into());
    }
    if !panel_call(
        client,
        &mut panel,
        cyc::Intent::SetBadgeVisibility {
            badge,
            public: true,
        },
    )
    .await?
    {
        return Err("step=badge-restore observed=reply-not-applied".into());
    }
    if !panel_call(client, &mut panel, cyc::Intent::Badges).await?
        || !panel.badge_visibility_known
        || panel.server_hidden_badges.contains(&badge)
    {
        return Err(format!(
            "step=badge-restore observed=server-hidden:{:?};known:{};needed=not-contains-{badge}",
            panel.server_hidden_badges, panel.badge_visibility_known
        )
        .into());
    }
    Ok(badge)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let name_b = character_name(clients, 1).await?;
    seed_loyalty(clients, 0).await?;
    let mut a = connect_character(clients, 0xd7, 0).await?;
    let mut b = connect_world(clients, 0xd8).await?;
    for client in [&a, &b] {
        for capability in [vip::CAPABILITY_VIP_V1, 199] {
            if !client.selected_capabilities().contains(&capability) {
                return Err(
                    format!("step=admit observed=capability-{capability}-not-selected").into(),
                );
            }
        }
    }
    for client in [&mut a, &mut b] {
        let (code, _) = friends(client, vip::Operation::MainCharacter, 0, "").await?;
        if code != 1 {
            return Err(format!("step=main-character observed=code:{code};needed=1").into());
        }
    }
    let (code, _) = friends(&mut a, vip::Operation::FriendInvite, 0, &name_b).await?;
    if code != 1 {
        return Err(format!("step=invite observed=code:{code};needed=1").into());
    }
    let (_, view) = friends(&mut a, vip::Operation::FriendsQuery, 0, "").await?;
    if view["account_friends"][0]["state"] != "outgoing" {
        return Err(format!(
            "step=outgoing observed={};needed=outgoing",
            view["account_friends"][0]["state"]
        )
        .into());
    }
    let outgoing = view["account_friends"][0]["handle"]
        .as_u64()
        .ok_or("step=outgoing observed=no-handle")?;
    let (self_accept, _) = friends(&mut a, vip::Operation::FriendAccept, outgoing, "").await?;
    if self_accept != 10 {
        return Err(format!("step=self-accept observed=code:{self_accept};needed=10").into());
    }
    let (_, view) = friends(&mut b, vip::Operation::FriendsQuery, 0, "").await?;
    let incoming = view["account_friends"][0]["handle"]
        .as_u64()
        .ok_or("step=incoming observed=no-handle")?;
    let (code, _) = friends(&mut b, vip::Operation::FriendAccept, incoming, "").await?;
    if code != 1 {
        return Err(format!("step=accept observed=code:{code};needed=1").into());
    }
    let (_, view) = friends(&mut a, vip::Operation::FriendsQuery, 0, "").await?;
    if view["account_friends"][0]["main_character"].as_str() != Some(name_b.as_str()) {
        return Err(format!(
            "step=accepted-view observed={};needed={name_b}",
            view["account_friends"][0]["main_character"]
        )
        .into());
    }
    let badge = badge_visibility(&mut a).await;
    let (code, _) = friends(&mut a, vip::Operation::FriendRevoke, outgoing, "").await?;
    if code != 1 {
        return Err(format!("step=revoke observed=code:{code};needed=1").into());
    }
    let (_, view) = friends(&mut a, vip::Operation::FriendsQuery, 0, "").await?;
    if !view["account_friends"]
        .as_array()
        .is_some_and(|rows| rows.is_empty())
    {
        return Err("step=revoke observed=friend-still-listed".into());
    }
    harness_support::asserted_logout(&mut a, clients.url).await?;
    harness_support::asserted_logout(&mut b, clients.url).await?;
    Ok(format!("friends-and-badge-{}-hidden-and-restored", badge?))
}
