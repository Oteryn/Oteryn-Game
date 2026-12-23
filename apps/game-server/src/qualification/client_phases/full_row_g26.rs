//! G26: house sale escrow and authority (cmd 6129, cap 49).
//! The dedicated G01 character owns the authored house (settled by the G01 fixture); the
//! node-boot character is the buyer, with fixture bank gold and Premium.
//! 1. The buyer offering a house it does not own is refused and the catalogue is unchanged.
//! 2. The owner offers it to the buyer; both catalogues show the offer.
//! 3. The buyer accepts: price plus rent leaves the buyer's bank into escrow.
//! 4. The owner cancels the accepted transfer: the escrow is refunded in full.
//! 5. A fresh admission of the owner still serves the house as owned with no transfer.
//!
//! The row still ends FAIL: the register entry also needs the due-date settlement to the
//! recipient (the offer is at least a day away) and charged furniture wrapping.
use super::*;
use oteryn_dev_client::DevClientSession;
use sqlx::Connection;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(120), verdict::observe(journey(clients)))
            .await;
    let (status, detail) = match result {
        Ok(Ok(detail)) => ("PASS", token(&detail)),
        Ok(Err(error)) => ("FAIL", token(&error.to_string())),
        Err(_) => ("FAIL", "step=journey;observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=G26.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn token(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join("-")
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("step=logout observed=refused".into());
    }
    Ok(())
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

use oteryn_protocol_oteryn::house_sale as sale;

async fn catalogue(client: &mut DevClientSession) -> TestResult<sale::HouseSaleReply> {
    let payload = sale::encode_request(&sale::HouseSaleRequest::catalogue(String::new()))
        .map_err(|error| format!("step=encode observed={error:?}"))?;
    let response = client
        .session_mut()
        .gated_command(sale::CAPABILITY, sale::COMMAND, &payload)
        .await?;
    if response.status != CommandStatus::Accepted {
        return Err(format!("step=catalogue observed=status:{:?}", response.status).into());
    }
    sale::decode_reply(&response.payload)
        .map_err(|error| format!("step=catalogue-decode observed={error:?}").into())
}

const PRICE: u64 = 1_000;
const NEEDED: &str = "needed:due-transfer-settlement-and-charged-furniture-wrapping-driver";

async fn sale_command(
    client: &mut DevClientSession,
    request: &sale::HouseSaleRequest,
) -> TestResult<CommandStatus> {
    let payload = sale::encode_request(request)
        .map_err(|error| format!("step=action-{} observed=encode:{error:?}", request.action))?;
    // A busy durability holder refuses without executing; the player presses again.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let response = loop {
        let response = client
            .session_mut()
            .gated_command(sale::CAPABILITY, sale::COMMAND, &payload)
            .await?;
        if response.status != CommandStatus::Rejected
            || response.payload != oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL
            || tokio::time::Instant::now() >= deadline
        {
            break response;
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    };
    Ok(response.status)
}

fn action(action: u8, row: &sale::HouseSaleRow) -> sale::HouseSaleRequest {
    sale::HouseSaleRequest {
        action,
        house: row.house.clone(),
        expected_revision: row.revision,
        due_at_unix_ms: 0,
        recipient: String::new(),
        price: 0,
        after_house: String::new(),
    }
}

/// The fixture house as this session's catalogue serves it.
async fn house_row(client: &mut DevClientSession) -> TestResult<sale::HouseSaleRow> {
    catalogue(client)
        .await?
        .rows
        .into_iter()
        .find(|row| row.house == full_row_g01::HOUSE)
        .ok_or_else(|| "step=catalogue observed=authored-house-not-listed".into())
}

async fn accepted(client: &mut DevClientSession, request: &sale::HouseSaleRequest) -> TestResult {
    let status = sale_command(client, request).await?;
    if status != CommandStatus::Accepted {
        return Err(format!(
            "step=action-{} observed=status:{status:?};needed=accepted",
            request.action
        )
        .into());
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let accounts = [required("NODE_BOOT_G01_ACCOUNT")?];
    let characters = [full_row_g01::fixture_character(clients, &accounts[0]).await?];
    let owning = SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    full_row_g01::prepare_owned_house(&owning).await?;
    let own = character_name(&owning, 0).await?;
    let peer = character_name(clients, 1).await?;
    let escrow = PRICE
        + full_row_g01::authored_house()?["rent_gold"]
            .as_u64()
            .ok_or("step=fixture observed=no-authored-rent")?;
    full_row_e06::deposit_bank_gold(clients, 1, "G26", i64::try_from(escrow)?).await?;

    let mut buyer = connect_world(clients, 0xb6).await?;
    character_prep::grant_premium(&buyer).await?;
    let mut owner = connect_character(&owning, 0xd6, 0).await?;
    if !owner.selected_capabilities().contains(&sale::CAPABILITY) {
        return Err(format!(
            "step=admit observed=capability-{}-not-selected",
            sale::CAPABILITY
        )
        .into());
    }
    let free = house_row(&mut owner).await?;
    if free.owner != own || free.transfer_state != 0 {
        return Err(format!("step=catalogue observed={free:?};needed=owned-untransferred").into());
    }
    let due = catalogue(&mut owner).await?.now_unix_ms + 2 * 86_400_000;
    let offer = sale::HouseSaleRequest {
        due_at_unix_ms: due,
        recipient: peer.clone(),
        price: PRICE,
        ..action(3, &free)
    };
    let refusal = sale_command(&mut buyer, &offer).await?;
    if refusal == CommandStatus::Accepted || house_row(&mut owner).await? != free {
        return Err(format!(
            "step=offer-not-owner observed=status:{refusal:?};needed=refusal-without-change"
        )
        .into());
    }

    accepted(&mut owner, &offer).await?;
    let offered = house_row(&mut buyer).await?;
    if offered.transfer_state != 1 || offered.recipient != peer || offered.price != PRICE {
        return Err(format!("step=offer observed={offered:?};needed=offered-to-{peer}").into());
    }
    let funded = full_row_e06::bank_balance(clients, 1).await?;
    accepted(&mut buyer, &action(5, &offered)).await?;
    let held = full_row_e06::bank_balance(clients, 1).await?;
    let escrowed = house_row(&mut owner).await?;
    if escrowed.transfer_state != 2 || funded.checked_sub(escrow) != Some(held) {
        return Err(format!(
            "step=accept observed=state:{},bank:{funded}->{held};needed=state:2,held:{escrow}",
            escrowed.transfer_state
        )
        .into());
    }
    accepted(&mut owner, &action(4, &escrowed)).await?;
    let refunded = full_row_e06::bank_balance(clients, 1).await?;
    let cancelled = house_row(&mut owner).await?;
    if cancelled.transfer_state != 0 || refunded != funded {
        return Err(format!(
            "step=cancel observed=state:{},bank:{refunded};needed=state:0,bank:{funded}",
            cancelled.transfer_state
        )
        .into());
    }
    logout(&mut buyer).await?;
    logout(&mut owner).await?;
    wait_character_released(&owning, 0).await?;
    let mut fresh = connect_character(&owning, 0xb7, 0).await?;
    let durable = house_row(&mut fresh).await?;
    logout(&mut fresh).await?;
    if durable.owner != own || durable.transfer_state != 0 {
        return Err(format!("step=fresh observed={durable:?};needed=owned-untransferred").into());
    }
    Err(format!("escrow-offer-accept-cancel-refund-proven;{NEEDED}").into())
}
