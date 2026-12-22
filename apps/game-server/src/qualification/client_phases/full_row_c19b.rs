//! C19b: starting items, per-vocation equipment and backpack contents.
//! Admits one untouched Character of each vocation and requires the exact first-entry custody of
//! the `newhaven-starter-r1` template the node-boot world uses (rope, shovel and the vocation's
//! Newhaven kit, `starter_inventory`), and the same after a fresh admission. The loadouts of
//! `send_first_items` (`starting_loadout::items`) are granted only to a root of another starter
//! template, which no node-boot Character has, so the row ends FAIL `needed:...` after the
//! proven leg.
use super::*;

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

const VOCATIONS: [(&str, &str); 5] = [
    ("sorcerer", "NODE_BOOT_C19B_SORCERER_ACCOUNT"),
    ("druid", "NODE_BOOT_C19B_DRUID_ACCOUNT"),
    ("paladin", "NODE_BOOT_C19B_PALADIN_ACCOUNT"),
    ("knight", "NODE_BOOT_C19B_KNIGHT_ACCOUNT"),
    ("monk", "NODE_BOOT_C19B_MONK_ACCOUNT"),
];

async fn check_vocation_kit(
    clients: &SeamClients<'_>,
    vocation: &str,
    account_env: &str,
) -> TestResult {
    let identity = character_prep::dedicated_character(clients, account_env).await?;
    let (accounts, characters) = identity.replace_slot(clients, 1)?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let index = provisioning::item_index()?;
    let expected = starter_inventory::newhaven_loadout(vocation, |id| {
        provisioning::item_reference(&index, id)
    })?;
    for admission in ["first", "fresh"] {
        let mut client = connect_world(clients, 0xc9).await?;
        let inventory = client
            .inventory()
            .ok_or("step=inventory observed=snapshot-absent")?;
        starter_inventory::check_starter(inventory, &expected).map_err(|error| {
            format!("step=vocation-kit vocation={vocation} admission={admission} observed={error}")
        })?;
        full_row_p05::logout_after_combat(&mut client).await?;
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    for (vocation, account_env) in VOCATIONS {
        check_vocation_kit(clients, vocation, account_env).await?;
        evidence(&format!("C19b_CHECK vocation={vocation} status=PASS"));
    }
    Err("newhaven-vocation-kits-proven;needed:non-newhaven-starter-template-root-for-the-send_first_items-vocation-loadouts".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_vocation_has_a_distinct_newhaven_kit() -> TestResult {
        let index = provisioning::item_index()?;
        let mut kits = Vec::new();
        for (vocation, _) in VOCATIONS {
            let kit = starter_inventory::newhaven_loadout(vocation, |id| {
                provisioning::item_reference(&index, id)
            })?;
            assert!(!kit.equipment.is_empty());
            assert!(!kits.contains(&kit));
            kits.push(kit);
        }
        Ok(())
    }
}
