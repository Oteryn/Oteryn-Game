//! G17 returner reward query and claim (capability 182, commands 6124 and 6125).
//! 1. Admit a dedicated character with native, qualifying inactivity history.
//! 2. With no entitlement (state 0) a claim for an unknown identity must be refused and leave
//!    the inventory and the state unchanged; the row then fails naming the precondition,
//!    because an entitlement needs twelve months of inactivity evidence no player route makes.
//! 3. With an entitlement (state 1) claim its identity: the reply must be disposition 1 carrying
//!    that identity, the same session then reads state 2, a second claim is disposition 2, and
//!    the durable claim receipt joined to its minted item instance must exist (read-only SQL).
//!    The reward is delivered to the reward inbox, not the backpack, so the inventory is not the
//!    evidence. After logout and a fresh admission, require state 0 and the same exact
//!    reward item instance in the recipient’s inbox (state 2 is tied to the source session).

use super::*;
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::daily_reward::{self as daily, returner};
use sha2::{Digest, Sha256};
use sqlx::Connection;

pub(super) async fn run_packet(clients: &SeamClients<'_>, scenario: &str) -> bool {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(90), verdict::observe(journey(clients))).await;
    let (status, detail) = match result {
        Ok(Ok(())) => (
            "CAPTURED",
            "returner-reward-claimed-receipt-durable".to_owned(),
        ),
        Ok(Err(error)) => ("FAIL", compact(&error.to_string())),
        Err(_) => ("FAIL", "step=journey-observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario={scenario} status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
    status == "CAPTURED"
}

fn compact(value: &str) -> String {
    let joined = value.split_whitespace().collect::<Vec<_>>().join("-");
    joined.chars().take(400).collect()
}

fn gate(client: &DevClientSession, capability: u32) -> TestResult {
    if client.selected_capabilities().contains(&capability) {
        return Ok(());
    }
    Err(format!(
        "step=admit observed=capability-{capability}-not-selected needed=capability-{capability}-selected"
    )
    .into())
}

async fn send(
    client: &mut DevClientSession,
    capability: u32,
    command: u32,
    payload: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    gate(client, capability)?;
    let reply = client
        .session_mut()
        .gated_command(capability, command, payload)
        .await?;
    if reply.status != CommandStatus::Accepted {
        evidence(&format!(
            "G17_REFUSAL command={command} command_id={} server_sequence={} status={:?} payload={:?}",
            reply.command_id, reply.server_sequence, reply.status, reply.payload
        ));
    }
    client.service_liveness(Duration::from_millis(50)).await?;
    check_collateral_frames(client)?;
    Ok((reply.status, reply.payload))
}

fn check_collateral_frames(client: &mut DevClientSession) -> TestResult {
    for event in client.take_events() {
        if matches!(
            event,
            SessionEvent::Inventory(_)
                | SessionEvent::ContainerViews(_)
                | SessionEvent::OpenContainer(_)
        ) {
            return Err(format!("unexpected returner collateral frame: {event:?}").into());
        }
    }
    let duplicates = client.take_duplicate_outcomes();
    if !duplicates.is_empty() {
        return Err(format!("unexpected returner duplicate outcomes: {duplicates:?}").into());
    }
    Ok(())
}

async fn accepted(
    client: &mut DevClientSession,
    capability: u32,
    command: u32,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    let (status, payload) = send(client, capability, command, payload).await?;
    if status != CommandStatus::Accepted {
        return Err(format!(
            "step=command-{command} observed=status:{status:?} needed=accepted-reply"
        )
        .into());
    }
    Ok(payload)
}

const CAPABILITY: u32 = daily::CAPABILITY_DAILY_REWARD_V2;
// The returner contract fixes the Game gift because the Global manual gives no item or amount.
const HEALTH_POTION: &str = "oteryn:item.tibia.i266";

const BOGUS: [u8; 16] = [
    0x01, 0x93, 0x5f, 0x3b, 0x2c, 0x4d, 0x7a, 0x11, 0x8b, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88,
];

async fn state(client: &mut DevClientSession) -> TestResult<returner::Reply> {
    let payload = accepted(client, CAPABILITY, returner::QUERY, &[]).await?;
    Ok(returner::Reply::decode(&payload)?)
}

/// Read the client's own Inbox holdings on the admitted session.
async fn inbox_page(client: &mut DevClientSession, delivered: bool) -> TestResult {
    use oteryn_protocol_oteryn::cyclopedia_character::{self, items};
    gate(client, items::filtered::CAPABILITY)?;
    let query = items::filtered::Query {
        offset: 0,
        location: Some(items::Location::Inbox),
        search: String::new(),
    };
    let payload = accepted(
        client,
        cyclopedia_character::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
        cyclopedia_character::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
        &query
            .encode()
            .map_err(|error| format!("encode Inbox query: {error:?}"))?,
    )
    .await?;
    let page = items::filtered::Page::decode(&payload)
        .map_err(|error| format!("decode Inbox page: {error:?}"))?;
    let holdings = &page.holdings;
    let exact = match (delivered, holdings.rows.as_slice()) {
        (false, []) => holdings.total == 0,
        (true, [reward]) => {
            holdings.total == 1
                && reward.definition == HEALTH_POTION
                && reward.quantities[items::Location::Inbox as usize] == 1
        }
        _ => false,
    };
    if !exact || holdings.offset != 0 {
        return Err(format!("unexpected client Inbox holdings: {page:?}").into());
    }
    Ok(())
}

/// Claim reply: field 1 = disposition, field 2 (when claimed) = the 16-byte transaction id.
fn claim_reply_matches(payload: &[u8], disposition: u8, id: Option<[u8; 16]>) -> bool {
    let mut expected = vec![0x08, disposition];
    if let Some(id) = id {
        expected.extend_from_slice(&[0x12, 16]);
        expected.extend_from_slice(&id);
    }
    payload == expected.as_slice()
}

struct ClaimedReward {
    offer: [u8; 16],
    item_instance: String,
    inbox: Vec<InboxItem>,
    claim_command: u64,
    possession: Vec<(String, String)>,
    frames: [Vec<u8>; 3],
}

/// Read the unique claim and verify the exact item and its recipient's inbox location.
async fn claimed_item(
    clients: &SeamClients<'_>,
    offer: &[u8; 16],
    source_session: &[u8; 16],
    command: Option<u64>,
) -> TestResult<Option<String>> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let claim: Option<(String, bool)> = sqlx::query_as(
        "SELECT c.item_instance_id::text,
                c.game_session_id = encode($4, 'hex')::uuid
                AND c.command_id::text = $5
                AND 1 = (
                    SELECT count(*) FROM (
                        SELECT 1 FROM game_character_inbox_deliveries d
                        WHERE d.cause_kind = 'REWARD_CLAIM_MINT'
                          AND split_part(d.cause_ref, ':', 3) = c.offer_id::text
                        LIMIT 2
                    ) deliveries
                )
                AND EXISTS (
                    SELECT 1 FROM game_item_instances i
                    JOIN game_item_character_inbox_locations l USING (item_instance_id, world_id)
                    JOIN game_character_inbox_deliveries d
                      USING (item_instance_id, world_id, character_id, ordinal)
                    WHERE i.item_instance_id = c.item_instance_id
                      AND i.minted_transaction_id = c.offer_id
                      AND i.definition_family = 'Item'
                      AND i.definition_production_key = 'oteryn:item.tibia.i266'
                      AND i.definition_revision_ref = 'definition-r1'
                      AND i.quantity = 1
                      AND l.character_id = e.character_id
                      AND l.world_id = e.world_id
                      AND d.cause_kind = 'REWARD_CLAIM_MINT'
                      AND split_part(d.cause_ref, ':', 1) = c.game_session_id::text
                      AND split_part(d.cause_ref, ':', 2) = c.command_id::text
                      AND split_part(d.cause_ref, ':', 3) = c.offer_id::text
                      AND split_part(d.cause_ref, ':', 4) = '1'
                )
         FROM game_returner_reward_claims c
         JOIN game_returner_reward_entitlements e USING (offer_id)
         WHERE c.offer_id = encode($1, 'hex')::uuid
           AND e.character_id = encode($2, 'hex')::uuid
           AND e.world_id = encode($3, 'hex')::uuid",
    )
    .bind(offer.as_slice())
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .bind(source_session.as_slice())
    .bind(command.unwrap_or_default().to_string())
    .fetch_optional(&mut database)
    .await?;
    database.close().await?;
    match claim {
        None => Ok(None),
        Some((id, true)) => Ok(Some(id)),
        Some((_, false)) => Err("step=claim observed=wrong-inbox-reward".into()),
    }
}

// Use the journal's complete traversal, including equipment, depot, inbox and
// both nested-container representations, with a stable per-instance comparison.
async fn possession(clients: &SeamClients<'_>) -> TestResult<Vec<(String, String)>> {
    const SNAPSHOT: &str = concat!(
        "SELECT item_instance_id, row_to_json(snapshot)::text FROM (",
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../crates/gameplay/durability/src/durability/journal/snapshot.sql"
        )),
        ") snapshot ORDER BY item_instance_id"
    );
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let rows: Vec<(String, String)> = sqlx::query_as(SNAPSHOT)
        .bind(uuid_text(&clients.characters[0]))
        .bind(uuid_text(&clients.world))
        .fetch_all(&mut database)
        .await?;
    if rows.len() >= 524_289 || rows.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return Err("step=possession observed=incomplete-or-duplicate-traversal".into());
    }
    Ok(rows)
}

async fn body(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
) -> TestResult<ClaimedReward> {
    let session = client.join_snapshot().game_session_id;
    let before = inbox(clients).await?;
    if !before.is_empty() {
        return Err("step=admit observed=nonempty-disposable-inbox".into());
    }
    inbox_page(client, false).await?;
    let before_possession = possession(clients).await?;
    client.session_mut().capture_next_command_result();
    let initial = state(client).await?;
    let query_frame = client
        .session_mut()
        .take_captured_command_result()
        .ok_or("missing live returner query frame")?;
    let inventory = client.inventory().cloned();
    match (initial.state, initial.id) {
        (1, Some(id)) => {
            let mut database = sqlx::PgConnection::connect(clients.url).await?;
            let source: Option<Vec<u8>> = sqlx::query_scalar(
                "SELECT uuid_send(source_session_id) FROM game_returner_reward_entitlements
                 WHERE offer_id = encode($1, 'hex')::uuid
                   AND account_id = $2::text::uuid
                   AND character_id = encode($3, 'hex')::uuid
                   AND world_id = encode($4, 'hex')::uuid
                   AND predecessor_session_id = '01934f10-7c00-7000-8000-000000000249'::uuid",
            )
            .bind(id.as_slice())
            .bind(&clients.accounts[0])
            .bind(clients.characters[0].as_slice())
            .bind(clients.world.as_slice())
            .fetch_optional(&mut database)
            .await?;
            validate_offer_source(
                source.as_deref(),
                client.join_snapshot().game_session_id.as_bytes(),
            )?;
            if claimed_item(clients, &id, session.as_bytes(), None)
                .await?
                .is_some()
            {
                return Err("step=pre-claim observed=existing-claim".into());
            }
            let (status, reply) = send(client, CAPABILITY, returner::CLAIM, &BOGUS).await?;
            client.session_mut().capture_next_command_result();
            let still_available = state(client).await?;
            let refresh_frame = client
                .session_mut()
                .take_captured_command_result()
                .ok_or("missing live returner refresh frame")?;
            if status != CommandStatus::Rejected
                || !claim_reply_matches(&reply, 3, None)
                || still_available.state != 1
                || still_available.id != Some(id)
                || claimed_item(clients, &id, session.as_bytes(), None)
                    .await?
                    .is_some()
                || client.inventory().cloned() != inventory
                || inbox(clients).await? != before
                || possession(clients).await? != before_possession
            {
                return Err("step=bogus-claim observed=entitlement-or-inventory-changed".into());
            }
            evidence("G17_CHECK step=history-entitlement status=PASS");
            client.session_mut().capture_next_command_result();
            let (status, reply) = send(client, CAPABILITY, returner::CLAIM, &id).await?;
            let claim_frame = client
                .session_mut()
                .take_captured_command_result()
                .ok_or("missing live returner claim frame")?;
            if status != CommandStatus::Accepted {
                return Err(format!(
                    "step=returner-claim observed=status:{status:?},payload:{reply:?}"
                )
                .into());
            }
            if !claim_reply_matches(&reply, 1, Some(id)) {
                return Err(format!("step=claim observed=reply:{reply:?}").into());
            }
            let claim_command = oteryn_protocol_oteryn::decode_command_result(
                oteryn_protocol_oteryn::decode_wire_envelope(&claim_frame)?.payload(),
            )?
            .command_id;
            let after = state(client).await?;
            if after.state != 2 || after.id != Some(id) {
                return Err(format!("step=claim observed=state:{}", after.state).into());
            }
            let item_instance = claimed_item(clients, &id, session.as_bytes(), Some(claim_command))
                .await?
                .ok_or("step=claim observed=no-claim-receipt-with-item")?;
            let delivered = inbox(clients).await?;
            if !added_only_reward(&before, &delivered, &item_instance) {
                return Err("step=claim observed=unexpected-inbox-delta".into());
            }
            let after_possession = possession(clients).await?;
            if !after_possession
                .iter()
                .filter(|item| item.0 != item_instance)
                .eq(&before_possession)
                || after_possession.len() != before_possession.len() + 1
                || client.inventory().cloned() != inventory
            {
                return Err("step=claim observed=collateral-possession-change".into());
            }
            let replay = accepted(client, CAPABILITY, returner::CLAIM, &id).await?;
            if !claim_reply_matches(&replay, 2, None) {
                return Err(format!("step=claim-replay observed=reply:{replay:?}").into());
            }
            if claimed_item(clients, &id, session.as_bytes(), Some(claim_command))
                .await?
                .as_ref()
                != Some(&item_instance)
                || inbox(clients).await? != delivered
                || possession(clients).await? != after_possession
                || client.inventory().cloned() != inventory
            {
                return Err("step=claim-replay observed=inbox-reward-changed".into());
            }
            Ok(ClaimedReward {
                offer: id,
                item_instance,
                inbox: delivered,
                claim_command,
                possession: after_possession,
                frames: [query_frame, refresh_frame, claim_frame],
            })
        }
        (0, _) => {
            let (status, reply) = send(client, CAPABILITY, returner::CLAIM, &BOGUS).await?;
            let after = state(client).await?;
            if status != CommandStatus::Rejected
                || !claim_reply_matches(&reply, 3, None)
                || after.state != 0
                || after.id.is_some()
                || client.inventory().cloned() != inventory
                || inbox(clients).await? != before
                || possession(clients).await? != before_possession
            {
                return Err(format!(
                    "step=bogus-claim observed=status:{status:?}-state:{} needed=refusal-without-change",
                    after.state
                )
                .into());
            }
            Err("step=query observed=state-0-no-entitlement needed=returner-entitlement-after-12-month-inactivity".into())
        }
        (other, _) => Err(format!(
            "step=query observed=state-{other} needed=fresh-returner-entitlement"
        )
        .into()),
    }
}

async fn verify(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    data: &ClaimedReward,
    source_session: &[u8; 16],
) -> TestResult {
    let after = state(client).await?;
    if after.state != 0 || after.id.is_some() {
        return Err("step=relog observed=unexpected-returner-state".into());
    }
    inbox_page(client, true).await?;
    if claimed_item(
        clients,
        &data.offer,
        source_session,
        Some(data.claim_command),
    )
    .await?
    .as_ref()
        != Some(&data.item_instance)
        || inbox(clients).await? != data.inbox
        || possession(clients).await? != data.possession
    {
        return Err("step=relog observed=inbox-reward-changed".into());
    }
    Ok(())
}

pub(crate) fn validate_offer_source(source: Option<&[u8]>, session: &[u8; 16]) -> TestResult {
    if source != Some(session.as_slice()) {
        return Err("step=query observed=offer-not-issued-for-this-admission".into());
    }
    Ok(())
}

type InboxItem = (String, String, String, String, i64, String);

async fn inbox(clients: &SeamClients<'_>) -> TestResult<Vec<InboxItem>> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let rows = sqlx::query_as(
        "SELECT i.item_instance_id::text, i.definition_family, i.definition_production_key,
                i.definition_revision_ref, i.quantity, l.ordinal::text
         FROM game_item_character_inbox_locations l
         JOIN game_item_instances i USING (item_instance_id, world_id)
         WHERE l.character_id = encode($1, 'hex')::uuid
           AND l.world_id = encode($2, 'hex')::uuid
         ORDER BY l.ordinal, i.item_instance_id LIMIT 1025",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .fetch_all(&mut database)
    .await?;
    if rows.len() == 1025 {
        return Err("step=inbox observed=snapshot-limit-exceeded".into());
    }
    Ok(rows)
}

fn added_only_reward(before: &[InboxItem], after: &[InboxItem], reward: &str) -> bool {
    after.len() == before.len() + 1
        && after.iter().filter(|item| item.0 == reward).count() == 1
        && after.iter().filter(|item| item.0 != reward).eq(before)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let accounts = [required("NODE_BOOT_G17_ACCOUNT")?];
    let characters = [full_row_g01::fixture_character(clients, &accounts[0]).await?];
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let mut client = connect_character(clients, 0x7c, 0).await?;
    let source_session = client.join_snapshot().game_session_id;
    let outcome = verdict::observe(body(&mut client, clients)).await;
    let closed = verdict::observe(harness_support::asserted_logout(&mut client, clients.url)).await;
    let data = outcome?;
    closed?;
    check_collateral_frames(&mut client)?;
    if inbox(clients).await? != data.inbox || possession(clients).await? != data.possession {
        return Err("step=source-logout observed=late-possession-change".into());
    }
    let mut fresh = connect_character(clients, 0x7d, 0).await?;
    if fresh.join_snapshot().game_session_id == source_session {
        return Err("step=relog observed=admission-reused-source-session".into());
    }
    let checked = verdict::observe(verify(
        &mut fresh,
        clients,
        &data,
        source_session.as_bytes(),
    ))
    .await;
    let closed = verdict::observe(harness_support::asserted_logout(&mut fresh, clients.url)).await;
    checked?;
    closed?;
    check_collateral_frames(&mut fresh)?;
    if inbox(clients).await? != data.inbox || possession(clients).await? != data.possession {
        return Err("step=logout observed=late-possession-change".into());
    }
    let root = required("NODE_BOOT_G17_CAPTURE_DIR")?;
    let session = uuid_text(source_session.as_bytes());
    let mut binding = Sha256::new().chain_update(session.as_bytes());
    for (name, frame) in ["query.frame", "refresh.frame", "claim.frame"]
        .into_iter()
        .zip(data.frames)
    {
        use std::io::Write;
        binding.update(Sha256::digest(&frame));
        std::fs::File::create_new(std::path::Path::new(&root).join(name))?.write_all(&frame)?;
    }
    use std::fmt::Write as _;
    let mut digest = String::with_capacity(64);
    for byte in binding.finalize() {
        write!(digest, "{byte:02x}")?;
    }
    evidence(&format!(
        "G17_CAPTURE_BINDING session={session} sha256={digest}"
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inbox_delta_rejects_extra_and_replaced_items() {
        let item = |id: &str| {
            (
                id.to_owned(),
                "Item".into(),
                "i266".into(),
                "r1".into(),
                1,
                id.into(),
            )
        };
        let existing = item("existing");
        let reward = item("reward");
        let extra = item("extra");
        assert!(added_only_reward(
            std::slice::from_ref(&existing),
            &[existing.clone(), reward.clone()],
            "reward"
        ));
        assert!(!added_only_reward(
            std::slice::from_ref(&existing),
            &[existing.clone(), reward.clone(), extra.clone()],
            "reward"
        ));
        assert!(!added_only_reward(
            std::slice::from_ref(&existing),
            &[extra, reward],
            "reward"
        ));
        assert!(!added_only_reward(
            std::slice::from_ref(&existing),
            std::slice::from_ref(&existing),
            "reward"
        ));
    }

    #[test]
    fn compact_is_one_bounded_token() {
        assert_eq!(
            compact("step=a  observed=b\nneeded=c"),
            "step=a-observed=b-needed=c"
        );
        assert!(!compact(&"x ".repeat(500)).contains(' '));
        assert!(compact(&"y".repeat(900)).len() <= 400);
    }

    #[test]
    fn claim_reply_is_matched_exactly() {
        let mut claimed = vec![0x08, 1, 0x12, 16];
        claimed.extend_from_slice(&BOGUS);
        assert!(claim_reply_matches(&claimed, 1, Some(BOGUS)));
        assert!(!claim_reply_matches(&claimed, 2, None));
        assert!(claim_reply_matches(&[0x08, 2], 2, None));
        assert!(claim_reply_matches(&[0x08, 3], 3, None));
        assert!(!claim_reply_matches(&[0x08, 3], 1, Some(BOGUS)));
    }

    #[test]
    fn bogus_identity_is_a_uuid_v7() {
        assert_eq!(BOGUS[6] >> 4, 7);
        assert_eq!(BOGUS[8] >> 6, 2);
        assert_eq!(returner::decode_claim(&BOGUS), Ok(BOGUS));
    }
}
