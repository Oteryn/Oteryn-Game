//! Client replay capture for SCENARIO_MATRIX C16d: the admission snapshot of a character that
//! wears the item look of its own Chameleon cast. An ordinary admission proves nothing here.

use super::*;
use oteryn_protocol_oteryn::appearance;

const CHAMELEON_RUNE: u32 = 3178;
const BACKPACK: u32 = 2854;

pub(super) async fn run_packet(clients: &SeamClients<'_>, _world: &BundleWorld) {
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(Duration::from_secs(240), journey(clients))
        .await
        .unwrap_or_else(|_| Err("C16d client capture timed out".into()));
    let (status, detail) = match result {
        Ok(()) => ("CAPTURED", "chameleon-admission-snapshot".to_owned()),
        Err(error) => ("FAIL", error.to_string().replace([' ', '\n', '\r'], "_")),
    };
    evidence(&format!(
        "e2e_all scenario=C16d.client status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let client = connect_character(clients, 0xd6, C16C_CHARACTER).await?;
    let mut client =
        provisioning::provision_profile(client, clients, C16C_CHARACTER, 100, "c16c-sorcerer")
            .await?;
    character_prep::grant_items(&client, &[(BACKPACK, 1), (CHAMELEON_RUNE, 1)]).await?;
    relog(&mut client, clients, 0xd7).await?;

    let index = provisioning::item_index()?;
    let backpack = provisioning::item_reference(&index, BACKPACK)?;
    let rune = provisioning::item_reference(&index, CHAMELEON_RUNE)?;
    let at = full_e2ef5::empty_adjacent_tile(&mut client)?;
    full_e2ef5::drop_single_item(&mut client, backpack, at).await?;

    let book = native_spell_book()?;
    let spell = book
        .rune(CHAMELEON_RUNE)
        .ok_or("C16d Chameleon rune not in pinned spell book")?;
    let before = full_e2ef5::own_reference(&client)?;
    full_e2ef5::cast_rune(&mut client, spell, rune, None, Some(at)).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while full_e2ef5::own_reference(&client)? == before {
        if tokio::time::Instant::now() >= deadline {
            return Err("C16d Chameleon cast did not change the own appearance".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
    }

    relog(&mut client, clients, 0xd8).await?;
    let look = full_e2ef5::own_binding(&mut client)?.look;
    if look
        != (appearance::Look::Item {
            definition_ref: backpack.get(),
        })
    {
        return Err(format!("C16d admission does not show the backpack look: {look:?}").into());
    }
    let files = client
        .session_mut()
        .c16d_capture_files()
        .ok_or("C16d admission snapshot or replay context absent")?;
    let directory = required("E2E_ALL_CAPTURE_DIR")?;
    for (name, bytes) in files {
        std::fs::write(Path::new(&directory).join(name), bytes)?;
    }
    harness_support::asserted_logout(&mut client, clients.url).await?;
    Ok(())
}

async fn relog(
    client: &mut oteryn_dev_client::DevClientSession,
    clients: &SeamClients<'_>,
    tag: u8,
) -> TestResult {
    harness_support::asserted_logout(client, clients.url).await?;
    *client = connect_character(clients, tag, C16C_CHARACTER).await?;
    Ok(())
}
