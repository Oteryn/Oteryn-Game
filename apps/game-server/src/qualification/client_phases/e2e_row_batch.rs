// One node-boot job cannot run every row journey inside its timeout (each row
// needs about 80 s), so CI runs one batch per head. `OTERYN_E2E_ROW_BATCH` is
// `start:len` over the row indices passed to `e2e_row_selected` in `journeys`;
// `all` runs every row.
const E2E_ROW_BATCH_DEFAULT: (usize, usize) = (0, 15);

fn e2e_row_batch(value: Option<&str>) -> Option<(usize, usize)> {
    match value {
        None => Some(E2E_ROW_BATCH_DEFAULT),
        Some("all") => Some((0, usize::MAX)),
        Some(text) => {
            let (start, len) = text.split_once(':')?;
            Some((start.parse().ok()?, len.parse().ok()?))
        }
    }
}

fn e2e_row_selected(index: usize) -> bool {
    let value = std::env::var("OTERYN_E2E_ROW_BATCH").ok();
    let Some((start, len)) = e2e_row_batch(value.as_deref()) else {
        evidence("e2e_row_batch invalid OTERYN_E2E_ROW_BATCH; running no rows");
        return false;
    };
    index >= start && index - start < len
}

// A failed row can leave its socket open or its session in loss/grace; the
// next row must not inherit that state.
async fn release_row_characters(clients: &SeamClients<'_>) -> TestResult {
    let mut failure = None;
    for index in 0..clients.accounts.len() {
        if let Err(error) = wait_character_released(clients, index).await {
            evidence(&format!("e2e_row_release account={index} error={error}"));
            if failure.is_none() {
                failure = Some(error);
            }
        }
    }
    match failure {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

// Use the same fixture for the journey and its release check. The journey's
// own timeout can cancel a socket, so release runs after its reporter returns.
async fn run_dedicated_row(
    clients: &SeamClients<'_>,
    account_variable: &str,
    run: impl AsyncFnOnce(&SeamClients<'_>),
) -> TestResult {
    let accounts = [required(account_variable)?];
    let characters = [full_row_g01::fixture_character(clients, &accounts[0]).await?];
    let fixture = SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    run(&fixture).await;
    release_row_characters(&fixture).await
}

#[cfg(test)]
mod e2e_row_batch_tests {
    use super::*;

    #[test]
    fn nodeboot_fx2_dedicated_fixture_has_one_scope_for_journey_and_release()
    -> TestResult {
        let source = include_str!("world.rs");
        let compact = source.split_whitespace().collect::<String>().replace(",)", ")");
        for (account, reporter) in [
            ("NODE_BOOT_W19A_ACCOUNT_ID", "full_row_w19a::run_packet"),
            ("NODE_BOOT_W19A_ACCOUNT_ID", "client_row_w19a::run_packet"),
            ("NODE_BOOT_W01B_ACCOUNT_ID", "full_row_w01b::run_packet"),
        ] {
            let caller = format!(r#"run_dedicated_row(clients,"{account}",{reporter})"#);
            assert!(compact.contains(&caller), "{reporter} bypasses scoped cleanup");
        }
        let source = include_str!("e2e_row_batch.rs");
        let body = source.split_once("async fn run_dedicated_row(").ok_or("row owner missing")?.1;
        let run = body.find("run(&fixture).await").ok_or("dedicated journey missing")?;
        let cleanup = body.find("release_row_characters(&fixture).await").ok_or("dedicated release missing")?;
        assert!(run < cleanup);
        let source = include_str!("client_row_w19a.rs");
        let outcome = source.find("LogoutResult::Accepted").ok_or("logout result discarded")?;
        let capture = source.find(r#"capture("w19a-before.bin","#).ok_or("capture missing")?;
        assert!(outcome < capture);
        Ok(())
    }

    #[test]
    fn nodeboot_fx2_rat_placement_requires_retryable_logout_before_saving()
    -> TestResult {
        let source = include_str!("full_row_w01b.rs");
        let (logout, placement) = source
            .split_once("async fn place_observer(")
            .ok_or("observer placement missing")?;
        let logout = logout.split_once("async fn logout(").ok_or("row logout missing")?.1;
        assert!(logout.contains("logout_retrying_busy(client).await?"));
        assert!(logout.contains("LogoutResult::Accepted"));
        let logout = placement.find("logout(&mut client).await?").ok_or("placement logout missing")?;
        let saved = placement.find("UPDATE game_character_last_positions").ok_or("placement write missing")?;
        assert!(logout < saved);
        Ok(())
    }

    #[test]
    fn nodeboot_fx2_party_observations_service_all_live_bots()
    -> TestResult {
        let source = include_str!("mp/mp01_party_pvp.rs");
        let (_, party) = source.split_once("async fn party_views(").ok_or("party views missing")?;
        let (party, durable) = party.split_once("async fn durable_party(").ok_or("durable observation missing")?;
        assert!(party.contains("with_live_peers(bots, index,"));
        assert!(party.contains("durable_party(bots, index)"));
        assert!(party.contains("with_live_peers(bots, outside,"));
        assert!(party.contains("durable_party(bots, outside)"));
        let wrapper = durable.split_once("async fn durable_party_rows(").ok_or("durable query missing")?.0;
        assert!(wrapper.contains("while_servicing_liveness(query,"));
        assert!(wrapper.contains("bots::pump(bots).await"));
        Ok(())
    }

    #[test]
    fn e2e_row_batch_parses_default_all_and_ranges() {
        assert_eq!(e2e_row_batch(None), Some(E2E_ROW_BATCH_DEFAULT));
        assert_eq!(e2e_row_batch(Some("all")), Some((0, usize::MAX)));
        assert_eq!(e2e_row_batch(Some("20:20")), Some((20, 20)));
        assert_eq!(e2e_row_batch(Some("20")), None);
        assert_eq!(e2e_row_batch(Some("x:1")), None);
    }
}
