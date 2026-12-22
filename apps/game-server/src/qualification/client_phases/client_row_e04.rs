//! E04.client uses the native client session and records both live streams and both fresh joins.
use super::*;
use oteryn_dev_client::e04::{self, Inventory, Transcript};

async fn connect(
    clients: &SeamClients<'_>,
    index: usize,
    tag: u8,
    transcript: Transcript,
) -> TestResult<e04::RecordedClient> {
    wait_character_released(clients, index).await?;
    let generation = platform_generation(clients.descriptor, &clients.accounts[index]).await?;
    let (nonce, attempt) = fresh_grant_material(tag)?;
    let token = sign_grant(
        &Grant {
            signing: clients.signing,
            key_id: clients.key_id,
            account_id: &clients.accounts[index],
            character_id: clients.characters[index],
            world_id: clients.world,
            channel_id: clients.channel,
            security_generation: generation,
            scope_generation: clients.scope_generation,
            nonce,
            attempt,
        },
        now_seconds()?,
    );
    let client = e04::connect(
        oteryn_dev_client::JoinRequest {
            address: clients.address,
            server_name: "localhost",
            root_certificate: clients.certificate,
            schema_revision: 1,
            character_id: crate::foundation::CharacterId::decode(&clients.characters[index])?,
            admission_material: token.as_bytes(),
            client_build_id: "oteryn-dev-client/e04",
            deadline: Duration::from_secs(20),
        },
        transcript,
    )
    .await?;
    verdict::Harness::global().progress("E04 admission");
    Ok(client)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<(&'static str, String)> {
    // Untouched Characters: what earlier rows walked, looted or built cannot change this row.
    let (accounts, characters) = super::character_prep::dedicated_slots(
        clients,
        &[
            (0, "NODE_BOOT_E04_FIRST_ACCOUNT"),
            (1, "NODE_BOOT_E04_SECOND_ACCOUNT"),
        ],
    )
    .await?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let folder = std::env::var_os("E2E_ALL_CAPTURE_DIR");
    let index = provisioning::item_index()?;
    let item = |id| provisioning::item_reference(&index, id);
    let refs = [item(3003)?.get(), item(3457)?.get()];
    let profile = std::env::var("NODE_BOOT_PROFILE").unwrap_or_else(|_| "sorcerer".into());
    let vocation = if profile == "explorer" {
        "knight"
    } else {
        &profile
    };
    let starter = super::starter_inventory::newhaven_loadout(vocation, item)?;
    let mut inventory: Inventory = vec![[10, starter.backpack.get(), 1, 0]];
    inventory.extend(
        starter
            .entries
            .iter()
            .map(|(definition, count)| [0, definition.get(), *count, 0]),
    );
    inventory.extend(
        starter
            .equipment
            .iter()
            .map(|(slot, definition, count)| [*slot as u32, definition.get(), *count, 0]),
    );
    inventory.sort_unstable();
    let before = [inventory.clone(), inventory];

    let captures: [Transcript; 4] = Default::default();
    let mut a = connect(clients, 0, 0xa4, captures[0].clone()).await?;
    let mut b = connect(clients, 1, 0xa5, captures[1].clone()).await?;
    let sessions = [
        a.join_snapshot().game_session_id,
        b.join_snapshot().game_session_id,
    ];
    let (expected, completed) = e04::trade(&mut a, &mut b, refs, &before, true).await?;
    drop((a, b));
    let a = connect(clients, 0, 0xa6, captures[2].clone()).await?;
    e04::fresh(&a, sessions[0], &expected[0])?;
    let b = connect(clients, 1, 0xa7, captures[3].clone()).await?;
    e04::fresh(&b, sessions[1], &expected[1])?;
    drop((a, b));
    wait_character_released(clients, 0).await?;
    wait_character_released(clients, 1).await?;
    let status = if let Some(folder) = folder {
        e04::write_capture(Path::new(&folder), refs, &before, &captures)?;
        "CAPTURED"
    } else {
        "PASS"
    };
    Ok((
        status,
        format!(
            "own-look_cancel_reciprocal-settlement_logout-race_both-fresh-inventories_commits-{completed}"
        ),
    ))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(120), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok((status, observed))) => evidence(&format!(
            "e2e_all scenario=E04.client status={status} evidence={observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=E04.client status=FAIL evidence={}",
            error.to_string().replace(' ', "_")
        )),
        Err(_) => evidence("e2e_all scenario=E04.client status=FAIL evidence=timeout"),
    }
}
