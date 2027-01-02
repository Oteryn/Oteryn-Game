//! A09 covers desktop window readbacks through the served World protocol.
use super::*;
use oteryn_dev_client::{DevClientSession, EntityRef};
use oteryn_protocol_oteryn::{container_tree, item_forge, party, party_skull};

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let (status, detail) = match verdict::observe(journey(clients)).await {
        Ok(()) => ("PASS", "forge-dust;party-revoke;container-next".to_owned()),
        Err(error) => ("FAIL", error.to_string()),
    };
    evidence(&format!(
        "e2e_all scenario=A09.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn record(failures: &mut Vec<String>, step: &str, result: TestResult) {
    match result {
        Ok(()) => evidence(&format!("A09_CHECK step={step} status=PASS")),
        Err(error) => {
            let detail = error
                .to_string()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join("-");
            evidence(&format!(
                "A09_CHECK step={step} status=FAIL observed={detail}"
            ));
            failures.push(format!("{step}={detail}"));
        }
    }
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let mut failures = Vec::new();
    let dust = async {
        // No row forges on this account, so its dust is still the starting value.
        let (accounts, characters) =
            character_prep::dedicated_slots(clients, &[(1, "NODE_BOOT_I19_ACCOUNT")]).await?;
        let clients = &SeamClients {
            accounts: &accounts,
            characters: &characters,
            ..*clients
        };
        let mut client = connect_world(clients, 0xa9).await?;
        let result = forge_dust(&mut client).await;
        let end = logout(&mut client).await;
        result.and(end)
    };
    let pages = async {
        let mut client = connect_world(clients, 0xac).await?;
        // A granted Item reaches the inventory view of the next login.
        if fill_first_page(&mut client).await? {
            logout(&mut client).await?;
            drop(client);
            client = connect_world(clients, 0xad).await?;
        }
        let result = container_next(&mut client).await;
        let end = logout(&mut client).await;
        result.and(end)
    };
    let party = party_revoke(clients);
    for (step, result) in [
        (
            "forge-dust",
            tokio::time::timeout(Duration::from_secs(60), dust).await,
        ),
        (
            "party-revoke",
            tokio::time::timeout(Duration::from_secs(150), party).await,
        ),
        (
            "container-next",
            tokio::time::timeout(Duration::from_secs(75), pages).await,
        ),
    ] {
        record(
            &mut failures,
            step,
            result.unwrap_or_else(|_| Err("step timed out".into())),
        );
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join(";").into())
    }
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    let (result, detail, _, _) = fixture_logout_retrying_busy(client).await?;
    if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("logout refused: {detail}").into());
    }
    Ok(())
}

// The desktop's ordinary container seek uses twelve entries per page.
const SIZE: u8 = 12;

async fn fill_first_page(client: &mut DevClientSession) -> TestResult<bool> {
    let first_page_len = usize::from(SIZE);
    let initial = client.inventory().ok_or("inventory snapshot missing")?;
    let needed = (first_page_len + 1).saturating_sub(initial.entries.len());
    if needed != 0 {
        character_prep::declare_seeded(
            "A09.full",
            &format!("{needed} ordinary ropes in the main backpack"),
            "the Next button needs more than twelve direct entries",
        );
        character_prep::grant_item(client, 3003, u32::try_from(needed)?).await?;
    }
    Ok(needed != 0)
}

async fn container_next(client: &mut DevClientSession) -> TestResult {
    use container_tree as wire;
    let first_page_len = usize::from(SIZE);
    let initial = client.inventory().ok_or("inventory snapshot missing")?;
    let handle = initial.main_backpack.ok_or("main backpack missing")?.handle;
    // CharacterInventory independently publishes the direct entries in display order.
    let entries =
        character_prep::await_state(client, "inventory spanning two pages", |client, _| {
            client.inventory().and_then(|inventory| {
                (inventory.entries.len() > first_page_len).then(|| inventory.entries.clone())
            })
        })
        .await?;
    let open = wire::encode_container_view_intent(&wire::ContainerViewIntent::Open {
        handle,
        replace_view: None,
    })
    .map_err(|error| format!("{error:?}"))?;
    let reply = character_prep::command_unless_busy(
        client,
        wire::CAPABILITY_CONTAINER_TREE_V1,
        wire::COMMAND_TYPE_CONTAINER_VIEW_INTENT,
        &open,
    )
    .await?;
    if reply.status != CommandStatus::Accepted
        || wire::decode_container_view_result(&reply.payload).ok()
            != Some(wire::ContainerViewOutcome::Opened)
    {
        return Err(format!("open backpack status={:?}", reply.status).into());
    }
    let view = backpack_view(client, handle).await?;
    for offset in [0, u16::from(SIZE)] {
        let seek = wire::ContainerSeek {
            view_id: view.view_id,
            offset,
            page_size: SIZE,
        }
        .encode()
        .ok_or("container seek encoding refused")?;
        let reply = character_prep::command_unless_busy(
            client,
            wire::CAPABILITY_CONTAINER_PAGES_V1,
            wire::COMMAND_TYPE_CONTAINER_VIEW_SEEK,
            &seek,
        )
        .await?;
        let expected = wire::ContainerPage {
            offset,
            total: u16::try_from(entries.len())?,
            page_size: SIZE,
        };
        if reply.status != CommandStatus::Accepted
            || wire::ContainerPage::decode(&reply.payload) != Some(expected)
        {
            return Err(format!("container page {expected:?} got {reply:?}").into());
        }
        let page = backpack_view(client, handle).await?;
        let start = usize::from(offset);
        let end = (start + first_page_len).min(entries.len());
        if page.view_id != view.view_id || page.entries != entries[start..end] {
            return Err(format!("wrong visible entries for page {expected:?}: {page:?}").into());
        }
    }
    Ok(())
}

async fn backpack_view(
    client: &mut DevClientSession,
    handle: std::num::NonZeroU64,
) -> TestResult<container_tree::ContainerView> {
    use container_tree as wire;
    let update = client
        .session_mut()
        .read_gated_delta(
            wire::STATE_DOMAIN_CONTAINER_VIEWS,
            wire::DELTA_TYPE_CONTAINER_VIEWS_V1,
        )
        .await?;
    selected_container_views(client.selected_capabilities(), &update.payload)
        .map_err(|error| format!("{error:?}"))?
        .views
        .into_iter()
        .find(|view| view.container_handle == handle)
        .ok_or_else(|| "backpack missing from container delta".into())
}

async fn forge_dust(client: &mut DevClientSession) -> TestResult {
    let reply = character_prep::command_unless_busy(
        client,
        item_forge::CAPABILITY_ITEM_FORGE_V1,
        item_forge::COMMAND_TYPE_FORGE_DUST_QUERY,
        &[],
    )
    .await?;
    let body: serde_json::Value = serde_json::from_slice(&reply.payload)?;
    // An untouched character starts with zero dust and a limit of 100.
    if reply.status != CommandStatus::Accepted
        || body["current_dust"].as_u64() != Some(0)
        || body["dust_limit"].as_u64() != Some(100)
    {
        return Err(format!("expected 0/100 dust, got {:?} {body}", reply.status).into());
    }
    Ok(())
}

fn own(client: &DevClientSession) -> TestResult<EntityRef> {
    let entities = client.world_entities().ok_or("entity snapshot absent")?;
    entities
        .iter()
        .find(|entry| &entry.entity.identity == entities.own_identity())
        .map(|entry| entry.entity)
        .ok_or_else(|| "own actor absent".into())
}

async fn party_revoke(clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let mut leader = connect_character(clients, 0xaa, 0).await?;
    let mut peer = match connect_character(clients, 0xab, 1).await {
        Ok(peer) => peer,
        Err(error) => {
            logout(&mut leader).await?;
            return Err(error);
        }
    };
    let result = async {
        let other = tile(peer.world_spatial().actor_position)?;
        let path = route(world, tile(leader.world_spatial().actor_position)?, |at| {
            at != other
                && at.floor == other.floor
                && at.x.abs_diff(other.x).max(at.y.abs_diff(other.y)) <= 1
        })
        .ok_or("peer approach route unavailable")?;
        walk(&mut leader, world, &path).await?;
        let target = own(&peer)?;
        if !leader
            .selected_capabilities()
            .contains(&party::CAPABILITY_PARTY_REVOKE_V1)
        {
            return Err("Party revoke capability missing".into());
        }
        party_command(&mut leader, Some(party::PartyIntent::Invite(target))).await?;
        if party_command(&mut peer, None).await?.invitations.len() != 1 {
            return Err("invitee did not see one incoming invitation".into());
        }
        outgoing_shield(&mut leader, target, true).await?;
        party_command(&mut leader, Some(party::PartyIntent::Revoke(target))).await?;
        outgoing_shield(&mut leader, target, false).await?;
        if !party_command(&mut peer, None).await?.invitations.is_empty() {
            return Err("invitee still saw the revoked invitation".into());
        }
        Ok(())
    }
    .await;
    let leader_end = logout(&mut leader).await;
    let peer_end = logout(&mut peer).await;
    result.and(leader_end).and(peer_end)
}

async fn party_command(
    client: &mut DevClientSession,
    intent: Option<party::PartyIntent>,
) -> TestResult<party::PartyResult> {
    let (kind, payload) = if let Some(intent) = intent {
        (
            party::COMMAND_TYPE_PARTY_INTENT,
            party::encode_party_intent(intent).map_err(|error| format!("{error:?}"))?,
        )
    } else {
        (party::COMMAND_TYPE_PARTY_QUERY, Vec::new())
    };
    let reply =
        character_prep::command_unless_busy(client, party::CAPABILITY_PARTY_V1, kind, &payload)
            .await?;
    let result =
        party::decode_party_result(&reply.payload).map_err(|error| format!("{error:?}"))?;
    if reply.status != CommandStatus::Accepted || result.disposition != party::PartyDisposition::Ok
    {
        return Err(format!("party command {kind}: {:?} {result:?}", reply.status).into());
    }
    Ok(result)
}

async fn outgoing_shield(
    client: &mut DevClientSession,
    target: EntityRef,
    expected: bool,
) -> TestResult {
    let reply = character_prep::command_unless_busy(
        client,
        party_skull::CAPABILITY_PARTY_SKULL_V1,
        party_skull::COMMAND_TYPE_PARTY_SKULL_QUERY,
        &[],
    )
    .await?;
    let icons =
        party_skull::decode_party_icons(&reply.payload).map_err(|error| format!("{error:?}"))?;
    // The party window derives the outgoing invitation from shield 2 on the invitee.
    let outgoing = icons
        .iter()
        .any(|icon| icon.entity == target && icon.shield == 2);
    if reply.status != CommandStatus::Accepted || outgoing != expected {
        return Err(format!("outgoing invitation expected={expected}, observed={outgoing}").into());
    }
    Ok(())
}
