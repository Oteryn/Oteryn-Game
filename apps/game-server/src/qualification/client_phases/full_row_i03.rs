//! I03 concrete player scenario, derived from the matrix, reaudit, and `item_look` owner:
//! 1. Enter through a fresh ordinary admission and LOOK at the character itself; expect the
//!    description to state the level shown in General Stats.
//! 2. LOOK at an item genuinely held by the character (the node-boot starter backpack); expect
//!    the authored backpack name and capacity in the description.
//! 3. Send LOOK for a non-existent carried-item handle; expect an accepted reply containing the
//!    fact-free `NotAvailable` refusal, proving the negative path does not disclose item facts.
//! 4. Buy a spellbook before walking to an authored readable placement. LOOK at the readable
//!    and the carried spellbook; expect exact authored text and the vocation-filtered spell list
//!    grouped by level (words, name, and fixed or percentage mana cost).
//! 5. Log out normally, obtain a genuinely fresh admission, LOOK at the same durable carried
//!    items again, and require byte-identical book/document and spellbook content.
//! 6. Emit PASS only after every reply and durable re-check succeeds; otherwise emit FAIL with
//!    the failed step and observed status/refusal/missing state. Both initial descriptions are
//!    checked before reporting either failure.

use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::item_look as wire;
use std::num::NonZeroU64;

const DOCUMENT: &str = "Meet me at the Thais depot.";

async fn look(
    client: &mut DevClientSession,
    target: wire::ItemLookTarget,
) -> TestResult<(CommandStatus, wire::ItemLookResult)> {
    let selection = wire::ItemLookSelection { extended: true };
    let payload = wire::encode_item_look_intent_for(wire::ItemLookIntent { target }, selection)
        .map_err(|error| format!("I03 LOOK encode: {error:?}"))?;
    let reply = character_prep::command_unless_busy(
        client,
        wire::ITEM_LOOK_CAPABILITY_ID.ok_or("I03 LOOK capability unallocated")?,
        wire::ITEM_LOOK_COMMAND_ID.ok_or("I03 LOOK command unallocated")?,
        &payload,
    )
    .await?;
    let result = wire::decode_item_look_result_for(&reply.payload, selection)
        .map_err(|error| format!("I03 LOOK decode status={:?}: {error:?}", reply.status))?;
    Ok((reply.status, result))
}

async fn look_at_self(client: &mut DevClientSession) -> TestResult {
    let entities = client
        .world_entities()
        .ok_or("step-1: own actor view missing")?;
    let own = entities
        .iter()
        .find(|entry| entry.entity.identity == *entities.own_identity())
        .ok_or("step-1: own actor missing from visible entities")?
        .entity;
    // General Stats serves the current character level independently of LOOK. This row can
    // follow other journeys on the same character, so the starter level is not an oracle.
    let (stats, _) = general_stats::query(client, 1).await?;
    let expected = format!("You see yourself (Level {}", stats.level);
    let observed = look(client, wire::ItemLookTarget::Creature(own)).await?;
    if observed.0 != CommandStatus::Accepted
        || !matches!(&observed.1, wire::ItemLookResult::Text(text)
            if text.strip_prefix(&expected).is_some_and(|suffix|
                suffix == ")." || (suffix.starts_with(", ") && suffix.ends_with(")."))))
    {
        return Err(format!(
            "expected self description with level {}; observed={observed:?}",
            stats.level
        )
        .into());
    }
    Ok(())
}

async fn look_at_starter_backpack(client: &mut DevClientSession) -> TestResult {
    let backpack = client
        .inventory()
        .and_then(|inventory| inventory.main_backpack)
        .ok_or("starter backpack missing from inventory delta")?;
    let reference = provisioning::item_reference(&provisioning::item_index()?, 2854)?;
    if backpack.item_definition_ref != reference {
        return Err(
            format!("expected starter backpack ref {reference}; observed={backpack:?}").into(),
        );
    }
    let definitions: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/items/definitions/items-16000-16499.json"
    )))?;
    let semantics = definitions["records"]
        .as_array()
        .and_then(|records| {
            records
                .iter()
                .find(|record| record["definition"]["identity"]["key"] == "oteryn:item.tibia.i2854")
        })
        .map(|record| &record["definition"]["semantics"])
        .ok_or("authored starter backpack definition missing")?;
    let name = semantics["presentation"]["value"]["name"]["value"]
        .as_str()
        .ok_or("authored starter backpack name missing")?;
    let capacity = semantics["container"]["value"]["capacity"]["value"]
        .as_u64()
        .ok_or("authored starter backpack capacity missing")?;
    // LOOK puts the authored name and a container's volume on the first line.
    let expected = format!("You see {name} (Vol:{capacity}).");
    let item_observed = look(client, wire::ItemLookTarget::Item(backpack.handle)).await?;
    if item_observed.0 != CommandStatus::Accepted
        || !matches!(&item_observed.1, wire::ItemLookResult::Text(text) if text.lines().next() == Some(expected.as_str()))
    {
        return Err(format!(
            "expected starter backpack description {expected:?}; observed={item_observed:?}"
        )
        .into());
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    character_prep::declare_seeded(
        "I03.full",
        "ten platinum coins",
        "the row buys its spellbook and letter from NPCs",
    );
    let mut client = character_prep::connect_world_with_items(clients, 0xb3, &[(3035, 10)]).await?;
    let mut failures = Vec::new();
    match look_at_self(&mut client).await {
        Ok(()) => evidence("I03_CHECK look-at-self PASS"),
        Err(error) => failures.push(format!("step=look-at-self {error}")),
    }
    match look_at_starter_backpack(&mut client).await {
        Ok(()) => evidence("I03_CHECK look-at-starter-backpack PASS"),
        Err(error) => failures.push(format!("step=look-at-starter-backpack {error}")),
    }
    if !failures.is_empty() {
        return Err(failures.join("; ").into());
    }

    let absent = NonZeroU64::new(u64::MAX).ok_or("step-3: invalid test handle")?;
    let refusal = look(&mut client, wire::ItemLookTarget::Item(absent)).await?;
    if refusal
        != (
            CommandStatus::Accepted,
            wire::ItemLookResult::Refused(wire::ItemLookRefusal::NotAvailable),
        )
    {
        return Err(
            format!("step-3 unavailable-item refusal mismatch; observed={refusal:?}").into(),
        );
    }

    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes.clone(),
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    // Buy before the reading walk, which can take the character underground.
    let spellbook = provisioning::item_reference(&provisioning::item_index()?, 3059)?;
    super::full_row_i14::acquire(&mut client, world, 3059, 1)
        .await
        .map_err(|error| {
            verdict::context(format!("step=spellbook-purchase observed={error}"), error)
        })?;
    // A letter the player buys and writes is a carried document of their own.
    let letter = provisioning::item_reference(&provisioning::item_index()?, 3505)?;
    super::full_row_i14::acquire(&mut client, world, 3505, 1)
        .await
        .map_err(|error| {
            verdict::context(format!("step=letter-purchase observed={error}"), error)
        })?;
    let letter_handle = carried_handle(&client, letter)?;
    let blank = look(&mut client, wire::ItemLookTarget::Item(letter_handle)).await?;
    if blank.0 != CommandStatus::Accepted
        || !matches!(&blank.1, wire::ItemLookResult::Text(value) if !value.contains("You read: "))
    {
        return Err(format!("step=blank-document-look observed={blank:?}").into());
    }
    full_row_e09::write(&mut client, letter_handle.get(), DOCUMENT.to_owned()).await?;
    let written = carried_handle(&client, letter)?;
    let document = look(&mut client, wire::ItemLookTarget::Item(written)).await?;
    if document.0 != CommandStatus::Accepted
        || !matches!(&document.1, wire::ItemLookResult::Text(value) if reading_matches(value, DOCUMENT))
    {
        return Err(format!("step=written-document-look observed={document:?}").into());
    }
    let start = tile(client.world_spatial().actor_position)?;
    let mut readable = Vec::new();
    oteryn_world_bundle::bundle::visit(&bytes, |_, sector| {
        if start.floor.abs_diff(sector.floor) > 2 {
            return Ok(());
        }
        for tile in sector.tiles {
            if start.x.abs_diff(tile.x) > 160 || start.y.abs_diff(tile.y) > 160 {
                continue;
            }
            let at = TilePos {
                x: tile.x,
                y: tile.y,
                floor: sector.floor,
            };
            for (ordinal, item) in tile.items.iter().filter(|item| item.depth == 0).enumerate() {
                if let Some(text) = item
                    .attrs
                    .text
                    .as_ref()
                    .filter(|text| !text.is_empty() && text.len() <= 256)
                    && let Ok(ordinal) = u8::try_from(ordinal)
                    && let Some(key) = crate::map::view::placement_key(at, ordinal)
                {
                    readable.push((at, key, text.clone()));
                }
            }
        }
        Ok(())
    })?;
    let distance = |a: TilePos, b: TilePos| {
        (a.floor == b.floor).then(|| a.x.abs_diff(b.x).max(a.y.abs_diff(b.y)))
    };
    let mut approaches = std::collections::BTreeMap::new();
    for (index, (at, _, _)) in readable.iter().enumerate() {
        for x in at.x.saturating_sub(1)..=at.x.saturating_add(1) {
            for y in at.y.saturating_sub(1)..=at.y.saturating_add(1) {
                let approach = TilePos {
                    x,
                    y,
                    floor: at.floor,
                };
                if distance(approach, *at) == Some(1) {
                    approaches.entry(approach).or_insert(index);
                }
            }
        }
    }
    let path = route(world, start, |pos| approaches.contains_key(&pos))
        .ok_or("step=map-reading missing=reachable-authored-text-placement")?;
    evidence(&format!(
        "I03_CHECK near-map-reading walk_steps={}",
        path.len()
    ));
    walk(&mut client, world, &path).await?;
    let arrived = tile(client.world_spatial().actor_position)?;
    let (at, key, text) = approaches
        .get(&arrived)
        .and_then(|index| readable.get(*index))
        .ok_or("step=map-reading missing=authored-text-at-arrival")?;
    let at = *at;
    let mut placement = world.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let target = wire::ItemLookTarget::WorldObject(
        oteryn_protocol_oteryn::world_object::WorldObjectTarget {
            placement,
            expected_revision: 0,
        },
    );
    let near = look(&mut client, target.clone()).await?;
    if near.0 != CommandStatus::Accepted
        || !matches!(&near.1, wire::ItemLookResult::Text(value) if reading_matches(value, text))
    {
        return Err(format!("step=near-map-reading position={at:?} observed={near:?}").into());
    }
    let close = tile(client.world_spatial().actor_position)?;
    let far_path = route(world, close, |pos| distance(pos, at) == Some(5))
        .ok_or("step=far-map-reading missing=route-to-five-tile-reading-distance")?;
    walk(&mut client, world, &far_path).await?;
    let far = look(&mut client, target.clone()).await?;
    if far.0 != CommandStatus::Accepted
        || !matches!(&far.1, wire::ItemLookResult::Text(value) if value.contains("\nYou are too far away to read it") && !value.contains("\nYou read: "))
    {
        return Err(format!("step=far-map-reading position={at:?} observed={far:?}").into());
    }
    let handle = carried_handle(&client, spellbook)?;
    let expected = expected_spellbook(&mut client).await?;
    let book = look(&mut client, wire::ItemLookTarget::Item(handle)).await?;
    if book.0 != CommandStatus::Accepted
        || !matches!(&book.1, wire::ItemLookResult::Text(value) if spellbook_matches(value, &expected))
    {
        return Err(format!("step=spellbook-look observed={book:?}").into());
    }
    let from = tile(client.world_spatial().actor_position)?;
    let back = route(world, from, |pos| pos == close)
        .ok_or("step=relog-map-reading missing=return-route")?;
    walk(&mut client, world, &back).await?;
    let session = client.join_snapshot().game_session_id;
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("step=relog-map-reading observed=logout-refused".into());
    }
    drop(client);
    let mut fresh = connect_world(clients, 0xb4).await?;
    if fresh.join_snapshot().game_session_id == session || look(&mut fresh, target).await? != near {
        return Err("step=relog-map-reading observed=session-reused-or-reading-changed".into());
    }
    let handle = carried_handle(&fresh, spellbook)?;
    if look(&mut fresh, wire::ItemLookTarget::Item(handle)).await? != book {
        return Err("step=relog-spellbook observed=spell-list-changed".into());
    }
    let handle = carried_handle(&fresh, letter)?;
    if look(&mut fresh, wire::ItemLookTarget::Item(handle)).await? != document {
        return Err("step=relog-document observed=written-text-changed".into());
    }
    evidence("I03_CHECK carried-document written-look-and-relog PASS");
    evidence(&format!(
        "I03_CHECK map-reading-and-spellbook near-far-relog PASS position={at:?}"
    ));
    if fresh.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("step=relog-spellbook observed=final-logout-refused".into());
    }
    Ok(())
}

fn carried_handle(
    client: &DevClientSession,
    definition: std::num::NonZeroU32,
) -> TestResult<NonZeroU64> {
    client
        .inventory()
        .and_then(|inventory| {
            inventory
                .entries
                .iter()
                .find(|entry| entry.item_definition_ref == definition)
        })
        .map(|entry| entry.handle)
        .ok_or_else(|| "step=spellbook-look observed=missing-carried-handle".into())
}

fn reading_matches(value: &str, authored: &str) -> bool {
    value
        .split_once("\nYou read: ")
        .is_some_and(|(_, text)| text == authored)
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(300), verdict::observe(journey(clients)))
            .await;
    let evidence_text = match result {
        Ok(Ok(())) => None,
        Ok(Err(error)) => Some(error.to_string()),
        Err(_) => Some("step deadline; observed=timeout; need responsive LOOK/content path".into()),
    };
    if let Some(detail) = &evidence_text {
        evidence(&format!("I03_GAP {detail}"));
    }
    evidence(&format!(
        "e2e_all scenario=I03.full status={} seconds={:.3}{}",
        if evidence_text.is_none() {
            "PASS"
        } else {
            "FAIL"
        },
        started.elapsed().as_secs_f64(),
        evidence_text
            .as_deref()
            .map(|text| format!(" evidence={}", text.replace([' ', '\n'], "_")))
            .unwrap_or_default(),
    ));
}

async fn expected_spellbook(client: &mut DevClientSession) -> TestResult<String> {
    use crate::spell::{Carrier, ManaCost, Vocation};
    use oteryn_protocol_oteryn::cyclopedia_character as cyclopedia;
    use std::fmt::Write as _;

    let request = [cyclopedia::CharacterTab::GeneralStats as u8, 0, 0, 1];
    let reply = client
        .session_mut()
        .settled_reply(
            cyclopedia::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            388,
            &request,
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("step=spellbook-vocation observed={:?}", reply.status).into());
    }
    let vocation_id = general_stats::validate(&reply.payload, general_stats::selected(client))?
        .ok_or("step=spellbook-vocation missing=served-vocation-id")?;
    let vocation = [
        "none",
        "druid",
        "elder_druid",
        "sorcerer",
        "master_sorcerer",
        "knight",
        "elite_knight",
        "paladin",
        "royal_paladin",
        "monk",
        "exalted_monk",
    ]
    .into_iter()
    .find(|key| cyclopedia::vocation_id(key) == Some(vocation_id))
    .and_then(Vocation::from_key)
    .ok_or("step=spellbook-vocation observed=unknown-vocation-id")?;

    let catalogue = native_spell_book()?;
    let mut entries: Vec<_> = catalogue
        .spells
        .iter()
        .enumerate()
        .filter(|(index, spell)| {
            !catalogue.inactive_aliases.contains(index)
                && spell.level > 0
                && spell.vocations.contains(&vocation)
        })
        .filter_map(|(_, spell)| match &spell.carrier {
            Carrier::Instant { words, .. } => Some((spell, words)),
            Carrier::Rune { .. } => None,
        })
        .collect();
    entries.sort_by_key(|(spell, _)| spell.level);
    let mut expected = String::new();
    let mut level = None;
    for (spell, words) in entries {
        if level != Some(spell.level) {
            if level.is_some() {
                expected.push('\n');
            }
            writeln!(expected, "Spells for Level {}", spell.level)?;
            level = Some(spell.level);
        }
        let mana = match spell.mana {
            ManaCost::Fixed(amount) => amount.to_string(),
            ManaCost::PercentOfMaximum(amount) => format!("{amount}%"),
        };
        writeln!(expected, "  {words} - {} : {mana}", spell.name)?;
    }
    expected.push('\n');
    Ok(expected)
}

fn spellbook_matches(value: &str, expected: &str) -> bool {
    // The ordinary description of the book comes first, the spell list follows.
    value
        .strip_suffix(expected)
        .is_some_and(|item| item.starts_with("You see ") && item.ends_with('\n'))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn review_second_spellbook_rejects_truncated_wrong_and_incomplete_lists() {
        let expected = "Spells for Level 8\n  alpha - A : 20\n  beta - B : 50%\n\n";
        let shown = |list: &str| format!("You see a spellbook.\n{list}");
        assert!(spellbook_matches(&shown(expected), expected));
        assert!(!spellbook_matches(expected, expected));
        assert!(!spellbook_matches(
            &shown("Spells for Level 8\n  alpha - A : 20\n\n"),
            expected
        ));
        assert!(!spellbook_matches(
            &shown(&expected.replace("50%", "50")),
            expected
        ));
        assert!(!spellbook_matches(
            &shown(&expected.replace("beta", "gamma")),
            expected
        ));
    }

    #[test]
    fn authored_reading_requires_complete_text() {
        assert!(reading_matches(
            "You see a sign.\nYou read: North\nEast",
            "North\nEast"
        ));
        assert!(!reading_matches(
            "You see a sign.\nYou read: North",
            "North\nEast"
        ));
        assert!(!reading_matches("You see North\nEast", "North\nEast"));
    }

    #[test]
    fn unavailable_handle_is_nonzero_and_outside_normal_allocation() {
        assert_eq!(
            NonZeroU64::new(u64::MAX).map(NonZeroU64::get),
            Some(u64::MAX)
        );
    }
}
