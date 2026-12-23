//! G08: taming mounts (server package SRVPKG1, `gameplay_transport/mount_taming.rs`).
//! Construction self-use (Crystal `mounts.lua`): USE the carried construction object by
//! definition; the creature path needs the same carried taming item plus an adjacent source
//! creature.
//! 1. Admit the node-boot character and list the authored self-use construction rules from the
//!    active taming catalogue (`content/cosmetics/taming.json`). A construction runs on the
//!    item-cosmetic owner, so its recipe and grant key come from that owner's catalogue.
//! 2. For each rule item send the real definition-targeted USE. Accepted + `Committed` must be
//!    followed by the state delta: the account appearance unlock row for the recipe's grant key
//!    (read-only SQL), one unit of every recipe piece consumed, and the unlock still present
//!    after logout and a fresh admission.
//! 3. No player route in the run supplies these items (they are quest/loot/store rewards), so
//!    the fixture grants one full recipe before the first USE. The mount itself is never granted.
//! 4. The creature path is not driven, so the row ends FAIL naming it after a proven
//!    construction.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::world_object::{self, UseDisposition, UseIntent, UseTarget};
use sqlx::Connection;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(Duration::from_secs(90), verdict::observe(journey(clients))).await;
    let (status, detail) = match result {
        // The register also names taming on a source creature, which this row does not drive.
        Ok(Ok(())) => (
            "FAIL",
            "step=creature-taming;observed=not-exercised;construction=validated;needed=carried-taming-item-beside-source-creature"
                .to_owned(),
        ),
        Ok(Err(error)) => ("FAIL", token(&error.to_string())),
        Err(_) => ("FAIL", "step=journey;observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=G08.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn token(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join("-")
}

fn carried(client: &DevClientSession, definition: std::num::NonZeroU32) -> u64 {
    client.inventory().map_or(0, |inventory| {
        inventory
            .main_backpack
            .iter()
            .chain(&inventory.entries)
            .chain(inventory.equipment.iter().map(|entry| &entry.item))
            .filter(|entry| entry.item_definition_ref == definition)
            .map(|entry| u64::from(entry.count.get()))
            .sum()
    })
}

async fn unlocked(clients: &SeamClients<'_>, grant: &str) -> TestResult<bool> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_appearance_unlocks u JOIN game_character_roots r ON r.account_id = u.account_id WHERE r.character_id = encode($1, 'hex')::uuid AND u.unlock_key = $2",
    )
    .bind(clients.characters[1].as_slice())
    .bind(grant)
    .fetch_one(&mut database)
    .await?;
    database.close().await?;
    Ok(count > 0)
}

async fn use_by_definition(
    client: &mut DevClientSession,
    definition: std::num::NonZeroU32,
) -> TestResult<(CommandStatus, UseDisposition)> {
    let payload = world_object::encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(definition),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(|error| format!("step=encode observed={error:?}"))?;
    let reply = client
        .session_mut()
        .world_context_use(&payload)
        .await?;
    let disposition = world_object::decode_use_result(&reply.payload)
        .map_err(|error| format!("step=use observed=reply-decode:{error:?}"))?;
    Ok((reply.status, disposition))
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("step=logout observed=refused".into());
    }
    Ok(())
}

/// One self-use construction: the used item, every piece it consumes and the unlock it writes.
struct Construction {
    item: u32,
    pieces: Vec<u32>,
    grant: &'static str,
}

fn constructions() -> TestResult<Vec<Construction>> {
    crate::content::native_gameplay::mount_taming::rules()
        .iter()
        .filter(|rule| rule.target_item_key.as_deref() == Some(rule.item_key.as_str()))
        .map(|rule| -> TestResult<Construction> {
            let recipe = oteryn_gameplay_items::item_cosmetics::rule(&rule.item_key)
                .ok_or_else(|| format!("step=rules observed=no-recipe:{}", rule.item_key))?;
            let [choice] = recipe.choices.as_slice() else {
                return Err(format!("step=rules observed=choices:{}", recipe.choices.len()).into());
            };
            let [grant] = choice.grants.as_slice() else {
                return Err(format!("step=rules observed=grants:{}", choice.grants.len()).into());
            };
            Ok(Construction {
                item: recipe.item_id,
                pieces: recipe.required_items.clone(),
                grant,
            })
        })
        .collect()
}

/// The recipe pieces whose carried count is not the expected one, as evidence text.
fn wrong_counts(
    client: &DevClientSession,
    pieces: &[(u32, std::num::NonZeroU32, u64)],
    expected: impl Fn(u64) -> u64,
) -> Option<String> {
    let wrong: Vec<_> = pieces
        .iter()
        .filter_map(|&(id, definition, before)| {
            let now = carried(client, definition);
            let needed = expected(before);
            (now != needed).then(|| format!("{id}:{now}/{needed}"))
        })
        .collect();
    (!wrong.is_empty()).then(|| wrong.join(","))
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let index = provisioning::item_index()?;
    let rules = constructions()?;
    let granted: Vec<_> = rules
        .iter()
        .flat_map(|rule| rule.pieces.iter().map(|&id| (id, 1)))
        .collect();
    character_prep::declare_seeded(
        "G08.full",
        &format!("carried mount construction pieces {granted:?}"),
        "no player route in the run supplies a construction piece",
    );
    let mut client = character_prep::connect_world_with_items(clients, 0xcb, &granted).await?;
    let mut observed = String::new();
    for rule in &rules {
        let id = rule.item;
        if unlocked(clients, rule.grant).await? {
            // A grant that already exists cannot prove this USE created it.
            observed = format!("item={id},unlock-already-present");
            continue;
        }
        let definition = provisioning::item_reference(&index, id)?;
        let pieces = rule
            .pieces
            .iter()
            .map(|&piece| -> TestResult<_> {
                let definition = provisioning::item_reference(&index, piece)?;
                Ok((piece, definition, carried(&client, definition)))
            })
            .collect::<TestResult<Vec<_>>>()?;
        if let Some(missing) = pieces.iter().find(|(_, _, before)| *before == 0) {
            return Err(format!("step=seed item={id} observed=piece-not-carried:{}", missing.0).into());
        }
        let (status, disposition) = use_by_definition(&mut client, definition).await?;
        if status == CommandStatus::Accepted && disposition == UseDisposition::Committed {
            if !unlocked(clients, rule.grant).await? {
                return Err(format!("step=use item={id} observed=committed,unlock-row-absent").into());
            }
            // Debit side: exactly one unit of every piece leaves the character.
            let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
            while let Some(wrong) = wrong_counts(&client, &pieces, |before| before - 1) {
                if tokio::time::Instant::now() >= deadline {
                    return Err(format!("step=use item={id} observed=carried/needed:{wrong}").into());
                }
                client.take_events();
                client.service_liveness(Duration::from_millis(50)).await?;
            }
            logout(&mut client).await?;
            drop(client);
            let mut fresh = connect_world(clients, 0xcc).await?;
            let durable = unlocked(clients, rule.grant).await;
            let wrong = wrong_counts(&fresh, &pieces, |before| before - 1);
            logout(&mut fresh).await?;
            if !durable? {
                return Err(format!("step=fresh item={id} observed=unlock-lost").into());
            }
            if let Some(wrong) = wrong {
                return Err(format!("step=fresh item={id} observed=carried/needed:{wrong}").into());
            }
            return Ok(());
        }
        observed = format!("item={id},status={status:?},disposition={disposition:?}");
    }
    logout(&mut client).await?;
    Err(format!(
        "step=use observed=rules-tried:{};last:{observed};needed=committed-construction",
        rules.len()
    )
    .into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_construction_takes_its_recipe_and_grant_from_the_item_cosmetic_owner() -> TestResult {
        let rules = constructions()?;
        assert!(!rules.is_empty());
        for rule in rules {
            assert!(rule.pieces.len() > 1 && rule.pieces.contains(&rule.item));
            // The fixture grants at most this many Item entries in one request.
            assert!(rule.pieces.len() <= crate::node::serve::FIXTURE_ITEM_ENTRIES);
            assert!(rule.grant.starts_with("oteryn:item-grant."), "{}", rule.grant);
        }
        assert_eq!(token("a  b"), "a-b");
        Ok(())
    }
}
