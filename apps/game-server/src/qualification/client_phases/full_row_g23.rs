//! G23 wheel presentation and gem presentation (capability 148, commands 6119 and 6121).
//! Provision and promote a dedicated Character, then query both presentation catalogues at
//! the committed Wheel and Atelier revisions obtained after fresh admission.

use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_gameplay_progression::wheel_gem_data::WheelGemData;
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::{
    atelier, gem_presentation as gem, wheel as allocation, wheel_presentation as wheel,
};

pub(super) async fn run_packet(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
) {
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(
        Duration::from_secs(180),
        verdict::observe(journey(clients, world, npcs)),
    )
    .await;
    let (status, detail) = match result {
        Ok(Ok(())) => ("PASS", "wheel-and-gem-presentation-validated".to_owned()),
        Ok(Err(error)) => ("FAIL", compact(&error.to_string())),
        Err(_) => ("FAIL", "step=journey-observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=G23.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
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
    client.service_liveness(Duration::from_millis(50)).await?;
    Ok((reply.status, reply.payload))
}

async fn finish(client: &mut DevClientSession) -> TestResult {
    let (result, detail, _, _) = fixture_logout_retrying_busy(client).await?;
    if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("step=logout observed={detail}").into());
    }
    Ok(())
}

const CAPABILITY: u32 = wheel::CAPABILITY_WHEEL_PRESENTATION_V1;

fn consistent(eligible: bool, reason: &str, nodes: usize, catalogue: &str, vocation: &str) -> bool {
    nodes > 0 && !catalogue.is_empty() && !vocation.is_empty() && (eligible || !reason.is_empty())
}

async fn wheel_reply(
    client: &mut DevClientSession,
    request: &wheel::Request,
) -> TestResult<wheel::Reply> {
    let payload = request
        .encode()
        .ok_or("step=wheel observed=request-encode")?;
    let (status, reply) = send(
        client,
        CAPABILITY,
        wheel::COMMAND_TYPE_WHEEL_PRESENTATION,
        &payload,
    )
    .await?;
    if status != CommandStatus::Accepted {
        return Err(format!(
            "step=wheel observed={status:?} needed=committed-revisions request={request:?}"
        )
        .into());
    }
    let reply = wheel::Reply::decode(&reply).ok_or("step=wheel observed=decode-failed")?;
    if &reply.request != request {
        return Err("step=wheel observed=request-not-echoed".into());
    }
    Ok(reply)
}

async fn gem_reply(client: &mut DevClientSession, revision: u64) -> TestResult<gem::Reply> {
    let request = gem::Request { nonce: 2, revision };
    let payload = request.encode().ok_or("step=gem observed=request-encode")?;
    let (status, reply) = send(
        client,
        gem::CAPABILITY_GEM_PRESENTATION_V1,
        gem::COMMAND_TYPE_GEM_PRESENTATION,
        &payload,
    )
    .await?;
    if status != CommandStatus::Accepted {
        return Err(format!(
            "step=gem observed={status:?} needed=committed-atelier-revision revision={revision}"
        )
        .into());
    }
    let reply = gem::Reply::decode(&reply).ok_or("step=gem observed=decode-failed")?;
    if reply.request != request {
        return Err("step=gem observed=request-not-echoed".into());
    }
    Ok(reply)
}

async fn catalogue_requests_use_committed_revisions(client: &mut DevClientSession) -> TestResult {
    let (status, payload) = send(
        client,
        allocation::CAPABILITY_WHEEL_ALLOCATION_V1,
        allocation::COMMAND_TYPE_WHEEL_ALLOCATION,
        &[8, 0],
    )
    .await?;
    if status != CommandStatus::Accepted {
        return Err(format!("step=allocation observed={status:?} needed=current-wheel").into());
    }
    let allocation = allocation::decode_wheel_reply(&payload)
        .map_err(|error| format!("step=allocation observed={error:?}"))?;
    let (status, payload) = send(
        client,
        allocation::CAPABILITY_WHEEL_ALLOCATION_V1,
        atelier::COMMAND_TYPE_ATELIER_QUERY,
        &[],
    )
    .await?;
    if status != CommandStatus::Accepted {
        return Err(format!("step=atelier observed={status:?} needed=current-atelier").into());
    }
    let atelier = atelier::decode_reply(&payload)
        .map_err(|error| format!("step=atelier observed={error:?}"))?;
    let wheel = wheel_reply(
        client,
        &wheel::Request {
            nonce: 1,
            wheel_revision: allocation.revision,
            atelier_revision: atelier.revision,
            points: [0; 36],
            vessels: [None; 4],
        },
    )
    .await?;
    if !consistent(
        wheel.eligible,
        &wheel.reason,
        wheel.nodes.len(),
        &wheel.catalogue,
        &wheel.vocation,
    ) {
        return Err(format!(
            "step=wheel observed=eligible:{}-reason:{}-nodes:{}",
            wheel.eligible,
            wheel.reason,
            wheel.nodes.len()
        )
        .into());
    }
    if !wheel.eligible || atelier.refused {
        return Err(format!(
            "step=atelier observed=eligible:{}-refused:{}-reason:{} needed=eligible-admission",
            wheel.eligible, atelier.refused, wheel.reason
        )
        .into());
    }
    let gem = gem_reply(client, atelier.revision).await?;
    let data = WheelGemData::embedded()?;
    let vocation = oteryn_gameplay_progression::wheel::base_vocation(&wheel.vocation);
    if gem.modifiers.is_empty()
        || wheel.catalogue != format!("{}@{}", data.revision(), data.source_candidate_sha256())
        || gem.catalogue != format!("{}@{}", data.revision(), data.gems_sha256())
        || vocation != Some(gem.vocation.as_str())
    {
        return Err(format!(
            "step=gem observed=modifiers:{}-catalogue:{}-wheel-catalogue:{}",
            gem.modifiers.len(),
            gem.catalogue,
            wheel.catalogue
        )
        .into());
    }
    Ok(())
}

pub(super) async fn provision_promoted(
    client: DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
) -> TestResult<DevClientSession> {
    let client = provisioning::provision_profile(client, clients, 0, 100, "g23").await?;
    purchase_promotion(client, clients, world, npcs).await
}

pub(super) async fn purchase_promotion(
    mut client: DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
) -> TestResult<DevClientSession> {
    let npc =
        full_row_p20::approach_npc(&mut client, world, npcs, "oteryn:npc.king_tibianus").await?;
    let greeting = full_row_p20::talk(&mut client, npc, "Hail King").await?;
    if greeting != ["I greet thee, my loyal subject."] {
        return Err(format!("step=greeting observed={greeting:?}").into());
    }
    let quote = full_row_p20::talk(&mut client, npc, "promotion").await?;
    let price = oteryn_gameplay_progression::promotion::PROMOTION_PRICE;
    if quote
        != [format!(
            "Do you want to be promoted for {price} gold coins?"
        )]
    {
        return Err(format!("step=promotion-quote observed={quote:?}").into());
    }
    let confirmation = full_row_p20::talk(&mut client, npc, "yes").await?;
    if confirmation != ["You are now promoted."]
        || full_row_p20::promotion_for(clients, &clients.characters[0])
            .await?
            .is_none()
    {
        return Err(format!(
            "step=promotion-confirmation observed={confirmation:?} needed=committed-promotion"
        )
        .into());
    }
    let previous = client.join_snapshot().game_session_id;
    finish(&mut client).await?;
    drop(client);
    let fresh = connect_character(clients, 0x89, 0).await?;
    if fresh.join_snapshot().game_session_id == previous {
        return Err("step=admission observed=reused-session needed=fresh-promotion-load".into());
    }
    Ok(fresh)
}

async fn journey(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
) -> TestResult {
    let accounts = [required("NODE_BOOT_G23_ACCOUNT")?];
    let characters = [full_row_g01::fixture_character(clients, &accounts[0]).await?];
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let mut client = connect_character(clients, 0x88, 0).await?;
    if full_row_p20::promotion_for(clients, &characters[0])
        .await?
        .is_none()
    {
        client = provision_promoted(client, clients, world, npcs).await?;
    }
    let outcome = verdict::observe(catalogue_requests_use_committed_revisions(&mut client)).await;
    let closed = verdict::observe(finish(&mut client)).await;
    outcome?;
    closed
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn ineligible_wheel_must_explain_itself() {
        assert!(consistent(true, "", 3, "c@1", "knight"));
        assert!(consistent(false, "level", 3, "c@1", "knight"));
        assert!(!consistent(false, "", 3, "c@1", "knight"));
        assert!(!consistent(true, "", 0, "c@1", "knight"));
    }
}
