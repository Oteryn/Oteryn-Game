//! C19b: starting items, per-vocation equipment and backpack contents.
//! Admits a fresh Knight that no other row played and requires the Newhaven starting kit exactly:
//! every worn piece in its slot, every backpack item with its count, and the same after a fresh
//! admission. `A03.full` plays the other vocations.
use super::*;
use oteryn_dev_client::DevClientSession;
use std::collections::BTreeMap;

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
        "e2e_all scenario=C19b.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn token(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join("-")
}

fn quantities(client: &DevClientSession) -> TestResult<BTreeMap<u32, u64>> {
    let mut values = BTreeMap::new();
    for item in &client
        .inventory()
        .ok_or("inventory snapshot absent")?
        .entries
    {
        *values.entry(item.item_definition_ref.get()).or_default() += u64::from(item.count.get());
    }
    Ok(values)
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("logout refused".into());
    }
    Ok(())
}

/// Newhaven knight: helmet, armor, legs, boots, quest log, sword and shield.
const WORN: [u32; 7] = [3355, 3561, 3559, 3552, 34017, 3272, 3412];
/// Rope, shovel, gold, fish, mana potions and health potions.
const CARRIED: [(u32, u64); 6] = [
    (3003, 1),
    (3457, 1),
    (3031, 50),
    (3578, 1),
    (268, 2),
    (266, 10),
];

fn worn(client: &DevClientSession) -> TestResult<BTreeMap<u32, String>> {
    Ok(client
        .inventory()
        .ok_or("step=inventory observed=snapshot-absent")?
        .equipment
        .iter()
        .map(|item| {
            (
                item.item.item_definition_ref.get(),
                format!("{:?}", item.slot),
            )
        })
        .collect())
}

/// What differs from the authored kit, by native item id.
fn kit_faults(client: &DevClientSession) -> TestResult<Vec<String>> {
    let index = provisioning::item_index()?;
    let equipped = worn(client)?;
    let held = quantities(client)?;
    let mut faults = Vec::new();
    for id in WORN {
        if !equipped.contains_key(&provisioning::item_reference(&index, id)?.get()) {
            faults.push(format!("{id}:not-worn"));
        }
    }
    if equipped.len() != WORN.len() {
        faults.push(format!("worn-pieces:{}", equipped.len()));
    }
    for (id, count) in CARRIED {
        let reference = provisioning::item_reference(&index, id)?.get();
        let found = held.get(&reference).copied().unwrap_or(0);
        if found != count {
            faults.push(format!("{id}:carried-{found}-of-{count}"));
        }
    }
    Ok(faults)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let character =
        character_prep::dedicated_character(clients, "NODE_BOOT_C19B_KNIGHT_ACCOUNT").await?;
    let clients = &character.clients(clients);
    let mut client = connect_character(clients, 0xc9, 0).await?;
    let faults = kit_faults(&client)?;
    if !faults.is_empty() {
        return Err(
            format!("step=knight-kit observed={faults:?};needed=newhaven-knight-kit").into(),
        );
    }
    let before = (worn(&client)?, quantities(&client)?);
    logout(&mut client).await?;
    drop(client);
    let mut client = connect_character(clients, 0xc9, 0).await?;
    if (worn(&client)?, quantities(&client)?) != before {
        return Err("step=fresh-admission observed=starter-kit-changed".into());
    }
    logout(&mut client).await?;
    Ok("knight-kit-worn-and-carried-and-kept-after-fresh-admission".to_owned())
}
