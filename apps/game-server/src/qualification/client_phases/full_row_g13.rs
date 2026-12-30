//! G13 spellbook details query and spell augments (capabilities 449 and 199, commands 733, 388).
//! 1. Admit the node-boot character; read every spellbook page (command 733) with no filter.
//! 2. Re-query with vocation and premium/level filters; every returned entry must satisfy the
//!    filter and the filtered total must equal the matching count of the unfiltered catalogue.
//! 3. Open the Cyclopedia offence augment page (command 388) and require at least one augment
//!    row from an equipped source.
//!
//! The fixture gives the row's own Character the C12 monk build and grants the Fists of Enlightenment (50271); the row
//! equips them over the ordinary hotkey command, so the augment rows come from the worn item.

use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::cyclopedia_character as cyclopedia;
use oteryn_protocol_oteryn::spellbook_details as wire;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(Duration::from_secs(90), verdict::observe(journey(clients))).await;
    let (status, detail) = match result {
        Ok(Ok(())) => (
            "PASS",
            "spellbook-filters-and-augments-validated".to_owned(),
        ),
        Ok(Err(error)) => ("FAIL", compact(&error.to_string())),
        Err(_) => ("FAIL", "step=journey-observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=G13.full status={status} seconds={:.3} evidence={detail}",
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
        .settled_reply(capability, command, payload)
        .await?;
    client.service_liveness(Duration::from_millis(50)).await?;
    Ok((reply.status, reply.payload))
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

async fn finish(client: &mut DevClientSession) -> TestResult {
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("step=logout observed=refused".into());
    }
    Ok(())
}

async fn page(client: &mut DevClientSession, query: &wire::Query) -> TestResult<wire::Page> {
    let payload = query
        .encode()
        .ok_or("step=spellbook observed=query-encode")?;
    let reply = accepted(
        client,
        wire::CAPABILITY_SPELLBOOK_DETAILS_V1,
        wire::COMMAND_TYPE_SPELLBOOK_QUERY,
        &payload,
    )
    .await?;
    wire::Page::decode(&reply).ok_or_else(|| "step=spellbook observed=decode-failed".into())
}

fn query(page: u16, vocation: u8, premium: u8, min_level: u32) -> wire::Query {
    wire::Query {
        page,
        vocation,
        premium,
        min_level,
        max_level: 0,
        group: 0,
        search: String::new(),
    }
}

async fn all(
    client: &mut DevClientSession,
    template: &wire::Query,
) -> TestResult<(u16, Vec<wire::DetailedSpell>)> {
    let mut entries = Vec::new();
    let mut number = 0u16;
    loop {
        let next = wire::Query {
            page: number,
            vocation: template.vocation,
            premium: template.premium,
            min_level: template.min_level,
            max_level: template.max_level,
            group: template.group,
            search: template.search.clone(),
        };
        let current = page(client, &next).await?;
        entries.extend(current.entries);
        number += 1;
        if usize::from(number) * wire::PAGE_SIZE >= usize::from(current.total) {
            return Ok((current.total, entries));
        }
    }
}

async fn body(client: &mut DevClientSession, _clients: &SeamClients<'_>) -> TestResult {
    let (total, catalogue) = all(client, &query(0, 0, 0, 0)).await?;
    if total == 0 || catalogue.len() != usize::from(total) {
        return Err(format!(
            "step=spellbook observed=total:{total}-entries:{}",
            catalogue.len()
        )
        .into());
    }
    // The full book includes other vocations and excludes inactive aliases.
    let book = native_spell_book()?;
    let expected: Vec<_> = (1..=u32::try_from(book.source_len())?)
        .filter_map(std::num::NonZeroU32::new)
        .filter_map(|index| {
            let (spell, active) = book.source_indexed(index)?;
            active.then(|| {
                let (words, rune) = match &spell.carrier {
                    crate::spell::Carrier::Instant { words, .. } => (words.as_str(), None),
                    crate::spell::Carrier::Rune { item, .. } => ("", Some(*item)),
                };
                (index.get(), words, rune)
            })
        })
        .collect();
    let mut actual: Vec<_> = catalogue
        .iter()
        .map(|entry| {
            (
                entry.spell.cast_index,
                entry.spell.words.as_str(),
                entry.spell.rune_item,
            )
        })
        .collect();
    actual.sort_unstable();
    if actual != expected {
        let missing = expected.iter().find(|entry| !actual.contains(entry));
        let unexpected = actual.iter().find(|entry| !expected.contains(entry));
        return Err(format!(
            "step=spellbook-content expected={} observed={} missing={missing:?} unexpected={unexpected:?}",
            expected.len(), actual.len()
        ).into());
    }
    for filter in [query(0, 1, 0, 0), query(0, 0, 1, 0), query(0, 2, 0, 8)] {
        let expected = catalogue
            .iter()
            .filter(|entry| filter.matches(entry))
            .count();
        let (filtered, entries) = all(client, &filter).await?;
        if usize::from(filtered) != expected
            || entries.len() != expected
            || !entries.iter().all(|entry| filter.matches(entry))
        {
            return Err(format!(
                "step=filter observed=total:{filtered}-entries:{}-expected:{expected}",
                entries.len()
            )
            .into());
        }
    }
    let augment = cyclopedia::offence::Query::default()
        .encode()
        .map_err(|error| format!("step=augments observed=encode-{error:?}"))?;
    let reply = accepted(
        client,
        cyclopedia::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
        cyclopedia::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
        &augment,
    )
    .await?;
    let augments = cyclopedia::offence::Page::decode(&reply)
        .map_err(|error| format!("step=augments observed=decode-{error:?}"))?;
    let rows = augments.facts.as_ref().map_or(0, |facts| facts.rows.len());
    if rows == 0 || augments.total == 0 {
        return Err(format!(
            "step=augments observed=total:{}-rows:{rows} needed=equipped-spell-augment-source",
            augments.total
        )
        .into());
    }
    Ok(())
}

/// The Fists of Enlightenment: a monk weapon (level 20) with spell augments.
const AUGMENT_WEAPON: u32 = 50271;

fn worn(client: &DevClientSession, definition: std::num::NonZeroU32) -> bool {
    client.inventory().is_some_and(|inventory| {
        inventory
            .equipment
            .iter()
            .any(|entry| entry.item.item_definition_ref == definition)
    })
}

async fn equip(client: &mut DevClientSession) -> TestResult {
    let weapon = provisioning::item_reference(&provisioning::item_index()?, AUGMENT_WEAPON)?;
    // An earlier row of the same stack may leave it worn, and the hotkey would take it off.
    if worn(client, weapon) {
        return Ok(());
    }
    let outcome = oteryn_dev_client::client_runtime::hotkey_equip::equip_definition(
        client.session_mut(),
        weapon,
    )
    .await?;
    if outcome != oteryn_dev_client::ItemMoveOutcome::Moved {
        return Err(format!("step=equip observed={outcome:?} needed=Moved").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
    loop {
        client.take_events();
        if worn(client, weapon) {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("step=equip observed=weapon-not-worn-after-Moved".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let identity =
        character_prep::dedicated_character(clients, "NODE_BOOT_G13_MONK_ACCOUNT").await?;
    let clients = &identity.clients(clients);
    character_prep::declare_seeded(
        "G13.full",
        "level 80 monk build with items 3276, 3003 and 3457, and one carried item 50271",
        "spell augments need a worn augment source",
    );
    let mut seed = connect_character(clients, 0x74, 0).await?;
    request_fixture_control(
        uuid_text(seed.join_snapshot().game_session_id.as_bytes()),
        "--profile",
        "c12-monk-augment".to_owned(),
    )
    .await?;
    character_prep::grant_item(&seed, AUGMENT_WEAPON, 1).await?;
    harness_support::seed_logout(&mut seed).await?;
    drop(seed);
    let mut client = connect_character(clients, 0x74, 0).await?;
    let outcome = verdict::observe(async {
        equip(&mut client).await?;
        body(&mut client, clients).await
    })
    .await;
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
}
