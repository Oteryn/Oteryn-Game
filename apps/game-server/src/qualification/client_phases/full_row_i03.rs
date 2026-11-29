//! I03 concrete player scenario, derived from the matrix, reaudit, and `item_look` owner:
//! 1. Enter through a fresh ordinary admission and LOOK at the character itself; expect the
//!    exact creature description returned in an accepted command reply.
//! 2. LOOK at an item genuinely held by the character (the node-boot starter backpack); expect
//!    accepted exact item text, including the server-computed look-distance description.
//! 3. Send LOOK for a non-existent carried-item handle; expect an accepted reply containing the
//!    fact-free `NotAvailable` refusal, proving the negative path does not disclose item facts.
//! 4. After walking to the authored sign and buying a spellbook and parchment, LOOK at
//!    each real handle; expect exact authored sign/book text and the vocation-filtered spell list
//!    grouped by level (words, name, and fixed or percentage mana cost).
//! 5. Log out normally, obtain a genuinely fresh admission, LOOK at the same durable carried
//!    items again, and require byte-identical book/document and spellbook content.
//! 6. Emit PASS only after every reply and durable re-check succeeds; otherwise emit FAIL with
//!    the first attempted step and observed status/refusal/missing state plus the server/content
//!    facility needed to continue.

use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::item_look as wire;
use std::num::NonZeroU64;

const DOCUMENT_TEXT: &str = "Meet by the bridge. Bring a torch.";

async fn look(
    client: &mut DevClientSession,
    target: wire::ItemLookTarget,
) -> TestResult<(CommandStatus, wire::ItemLookResult)> {
    let position = client.world_spatial().actor_position;
    let inventory = client
        .inventory()
        .ok_or("I03 inventory missing before LOOK")?
        .clone();
    let selection = wire::ItemLookSelection { extended: true };
    let payload = wire::encode_item_look_intent_for(wire::ItemLookIntent { target }, selection)
        .map_err(|error| format!("I03 LOOK encode: {error:?}"))?;
    let reply = client
        .session_mut()
        .gated_command(
            wire::ITEM_LOOK_CAPABILITY_ID.ok_or("I03 LOOK capability unallocated")?,
            wire::ITEM_LOOK_COMMAND_ID.ok_or("I03 LOOK command unallocated")?,
            &payload,
        )
        .await?;
    let result = wire::decode_item_look_result_for(&reply.payload, selection)
        .map_err(|error| format!("I03 LOOK decode status={:?}: {error:?}", reply.status))?;
    if matches!(result, wire::ItemLookResult::Refused(_)) || reply.status != CommandStatus::Accepted
    {
        evidence(&format!(
            "I03_LOOK_REFUSAL command_id={} server_sequence={} status={:?} result={result:?}",
            reply.command_id, reply.server_sequence, reply.status
        ));
    }
    if client.inventory() != Some(&inventory) || client.world_spatial().actor_position != position {
        return Err(format!(
            "I03 LOOK command_id={} changed inventory or position",
            reply.command_id
        )
        .into());
    }
    Ok((reply.status, result))
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let identity = character_prep::dedicated_character(clients, "NODE_BOOT_I03_ACCOUNT").await?;
    let clients = &identity.clients(clients);
    let items = provisioning::item_index()?;
    let spellbook = provisioning::item_reference(&items, 3059)?;
    let gold = provisioning::item_reference(&items, 3031)?;
    let parchment = provisioning::item_reference(&items, 2814)?;
    character_prep::declare_seeded(
        "I03.full",
        "120 additional gold coins",
        "fund the live spellbook purchase and prepare document writing",
    );
    let mut setup = connect_character(clients, 0xb3, 0).await?;
    let setup_session = setup.join_snapshot().game_session_id;
    for profile in ["item-3031-100", "item-3031-20"] {
        evidence(&format!("FIXTURE row=I03.full profile={profile}"));
        request_fixture_control(
            uuid_text(setup_session.as_bytes()),
            "--profile",
            profile.into(),
        )
        .await?;
    }
    harness_support::asserted_logout(&mut setup, clients.url).await?;
    drop(setup);
    let mut client = connect_character(clients, 0xb3, 0).await?;
    let before = durable_items(clients).await?;
    require_gold(&client, gold, 170)?;
    if before
        .iter()
        .any(|item| matches!(item.1.as_str(), SPELLBOOK_KEY | PARCHMENT_KEY))
    {
        return Err("I03 purchase target already in durable inventory".into());
    }
    if client.join_snapshot().game_session_id == setup_session {
        return Err("step=spellbook-fixture observed=session-reused".into());
    }
    let entities = client
        .world_entities()
        .ok_or("step-1: own actor view missing")?;
    let own = entities
        .iter()
        .find(|entry| entry.entity.identity == *entities.own_identity())
        .ok_or("step-1: own actor missing from visible entities")?
        .entity;
    let observed = look(&mut client, wire::ItemLookTarget::Creature(own)).await?;
    if observed.0 != CommandStatus::Accepted
        || !matches!(&observed.1, wire::ItemLookResult::Text(text) if text == "You see yourself (Level 1, sorcerer).")
    {
        return Err(format!(
            "step-1 self LOOK expected exact accepted description; observed={observed:?}"
        )
        .into());
    }

    let backpack = client
        .inventory()
        .and_then(|inventory| inventory.main_backpack)
        .ok_or("step-2: legitimate starter backpack missing from inventory delta")?;
    let item_observed = look(&mut client, wire::ItemLookTarget::Item(backpack.handle)).await?;
    if item_observed.0 != CommandStatus::Accepted
        || !matches!(&item_observed.1, wire::ItemLookResult::Text(text) if text == "You see backpack (Vol:20).\nImbuement slots: 1.\nIt weighs 18.00 oz.")
    {
        return Err(
            format!("step-2 starter-item LOOK expected text; observed={item_observed:?}").into(),
        );
    }

    let absent = NonZeroU64::new(u64::MAX).ok_or("step-3: invalid test handle")?;
    let inventory_before = client
        .inventory()
        .ok_or("missing inventory before refusal")?;
    if inventory_before
        .main_backpack
        .iter()
        .chain(&inventory_before.entries)
        .any(|entry| entry.handle == absent)
        || inventory_before
            .equipment
            .iter()
            .any(|entry| entry.item.handle == absent)
    {
        return Err("step-3: negative handle is already present".into());
    }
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
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    // Thais, Upper Swamp Lane. The same inscription occurs on several other signs.
    // https://tibia.fandom.com/wiki/Upper_Swamp_Lane
    const SIGN: TilePos = TilePos {
        x: 32370,
        y: 32250,
        floor: -7,
    };
    const NEAR: TilePos = TilePos {
        x: 32369,
        y: 32250,
        floor: -7,
    };
    const FAR: TilePos = TilePos {
        x: 32365,
        y: 32250,
        floor: -7,
    };
    const SIGN_ORDINAL: u8 = 2;
    const NEAR_TEXT: &str = "You see street sign.\nYou read: Upper Swamp Lane";
    const FAR_TEXT: &str = "You see street sign.\nYou are too far away to read it";

    let at = SIGN;
    let close = NEAR;
    let key = crate::map::view::placement_key(at, SIGN_ORDINAL)
        .ok_or("I03 sign placement key out of bounds")?;
    let start = tile(client.world_spatial().actor_position)?;
    if start != TOWN {
        return Err(format!("I03 sign route starts at {start:?}, expected {TOWN:?}").into());
    }
    let path = route(world, start, |pos| pos == close)
        .ok_or("I03 missing route to the exact Upper Swamp Lane approach")?;
    walk_once(&mut client, world, &path).await?;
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
        || !matches!(&near.1, wire::ItemLookResult::Text(value) if value == NEAR_TEXT)
    {
        return Err(format!("step=near-map-reading position={at:?} observed={near:?}").into());
    }
    verdict::Harness::global().progress("near-sign");
    let far_path = route(world, close, |pos| pos == FAR)
        .ok_or("I03 missing route to the exact five-tile viewpoint")?;
    walk_once(&mut client, world, &far_path).await?;
    let far = look(&mut client, target.clone()).await?;
    if far.0 != CommandStatus::Accepted
        || !matches!(&far.1, wire::ItemLookResult::Text(value) if value == FAR_TEXT)
    {
        return Err(format!("step=far-map-reading position={at:?} observed={far:?}").into());
    }
    verdict::Harness::global().progress("far-sign");
    // TibiaWiki's Spellbook entry lists one spellbook for 150 gold.
    super::full_row_i14::acquire_from(
        &mut client,
        world,
        3059,
        1,
        Some((
            "oteryn:npc.xodet",
            "Xodet",
            TilePos {
                x: 32398,
                y: 32222,
                floor: -7,
            },
            TilePos {
                x: 32398,
                y: 32226,
                floor: -7,
            },
            150,
        )),
    )
    .await?;
    require_gold(&client, gold, 20)?;
    verdict::Harness::global().progress("spellbook-purchase");
    let handle = carried_handle(&client, spellbook)?;
    require_known_spells(clients).await?;
    let expected = LEVEL_ONE_SPELLBOOK;
    let book = look(&mut client, wire::ItemLookTarget::Item(handle)).await?;
    if book.0 != CommandStatus::Accepted
        || !matches!(&book.1, wire::ItemLookResult::Text(value) if spellbook_matches(value, expected))
    {
        return Err(format!("step=spellbook-look observed={book:?}").into());
    }
    // TibiaWiki's Parchment (Rewritable) entry lists the standard price as 8 gold.
    super::full_row_i14::acquire_from(
        &mut client,
        world,
        2814,
        1,
        Some((
            "oteryn:npc.gorn",
            "Gorn",
            TilePos {
                x: 32377,
                y: 32200,
                floor: -7,
            },
            TilePos {
                x: 32377,
                y: 32204,
                floor: -7,
            },
            8,
        )),
    )
    .await?;
    require_gold(&client, gold, 12)?;
    verdict::Harness::global().progress("parchment-purchase");
    let document = write_and_look(&mut client, parchment).await?;
    verdict::Harness::global().progress("written-document");
    require_gold(&client, gold, 12)?;
    let from = tile(client.world_spatial().actor_position)?;
    let back = route(world, from, |pos| pos == close)
        .ok_or("step=relog-map-reading missing=return-route")?;
    walk_once(&mut client, world, &back).await?;
    let session = client.join_snapshot().game_session_id;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    let committed = durable_items(clients).await?;
    verify_purchases(&before, &committed, &uuid_text(&clients.characters[0]))?;
    drop(client);
    let mut fresh = connect_character(clients, 0xb4, 0).await?;
    if fresh.join_snapshot().game_session_id == session {
        return Err("step=relog-map-reading observed=session-reused".into());
    }
    let relog_position = tile(fresh.world_spatial().actor_position)?;
    if relog_position != NEAR || look(&mut fresh, target).await? != near {
        return Err(format!(
            "step=relog-map-reading position={relog_position:?} expected={NEAR:?}"
        )
        .into());
    }
    if durable_items(clients).await? != committed {
        return Err("I03 committed inventory changed at fresh admission".into());
    }
    require_gold(&fresh, gold, 12)?;
    require_known_spells(clients).await?;
    let handle = carried_handle(&fresh, spellbook)?;
    if look(&mut fresh, wire::ItemLookTarget::Item(handle)).await? != book {
        return Err("step=relog-spellbook observed=spell-list-changed".into());
    }
    evidence(&format!(
        "I03_CHECK map-reading-and-spellbook near-far-relog PASS position={at:?}"
    ));
    let handle = carried_handle(&fresh, parchment)?;
    if look(&mut fresh, wire::ItemLookTarget::Item(handle)).await? != document {
        return Err("step=relog-document observed=reading-changed".into());
    }
    evidence("I03_CHECK carried-document blank-write-look-relog PASS");
    harness_support::asserted_logout(&mut fresh, clients.url).await?;
    if durable_items(clients).await? != committed {
        return Err("I03 relog LOOK changed committed inventory through logout".into());
    }
    Ok(())
}

const SPELLBOOK_KEY: &str = "oteryn:item.tibia.i3059";
const PARCHMENT_KEY: &str = "oteryn:item.tibia.i2814";
const GOLD_KEY: &str = "oteryn:item.tibia.i3031";

pub(super) type DurableItem = (
    String,
    String,
    i64,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

async fn durable_items(clients: &SeamClients<'_>) -> TestResult<Vec<DurableItem>> {
    durable_items_for(clients.url, &clients.characters[0]).await
}

pub(super) async fn durable_items_for(
    url: &str,
    character: &[u8; 16],
) -> TestResult<Vec<DurableItem>> {
    use sqlx::Connection as _;
    let mut database = sqlx::PgConnection::connect(url).await?;
    Ok(sqlx::query_as(
        "WITH RECURSIVE roots(id, slot) AS (
             SELECT item_instance_id, NULL::smallint FROM game_item_container_slots
                 WHERE character_id = encode($1, 'hex')::uuid
             UNION ALL
             SELECT item_instance_id, slot FROM game_character_equipment_slots
                 WHERE character_id = encode($1, 'hex')::uuid
         ), carried(id, parent, slot, ordinal) AS (
             SELECT id, NULL::uuid, slot, NULL::numeric FROM roots
             UNION ALL
             SELECT e.item_instance_id, e.parent_item_instance_id, NULL::smallint, e.placement_ordinal::numeric
             FROM carried c JOIN (
                 SELECT item_instance_id, parent_item_instance_id, placement_ordinal FROM game_item_container_entries
                 UNION ALL
                 SELECT item_instance_id, parent_item_instance_id, placement_ordinal FROM game_item_nested_entries
             ) e ON e.parent_item_instance_id = c.id
         )
         SELECT c.id::text, i.definition_production_key, i.quantity, COALESCE(c.parent::text, c.slot::text),
                t.text, t.writer_character_id::text, t.text_revision::text, c.ordinal::text
         FROM carried c JOIN game_item_instances i ON i.item_instance_id = c.id
         LEFT JOIN game_item_texts t ON t.item_instance_id = c.id
         WHERE i.lifecycle = 1 ORDER BY c.id",
    )
    .bind(character.as_slice())
    .fetch_all(&mut database)
    .await?)
}

fn verify_purchases(before: &[DurableItem], after: &[DurableItem], writer: &str) -> TestResult {
    let count = |items: &[DurableItem]| {
        items
            .iter()
            .filter(|item| item.1 == GOLD_KEY)
            .map(|item| item.2)
            .sum::<i64>()
    };
    let changes = |key| {
        after
            .iter()
            .filter(move |item| item.1 == key)
            .collect::<Vec<_>>()
    };
    let spellbooks = changes(SPELLBOOK_KEY);
    let parchments = changes(PARCHMENT_KEY);
    let expected_unchanged: Vec<_> = before.iter().filter(|item| item.1 != GOLD_KEY).collect();
    let unchanged: Vec<_> = after
        .iter()
        .filter(|item| !matches!(item.1.as_str(), GOLD_KEY | SPELLBOOK_KEY | PARCHMENT_KEY))
        .collect();
    let backpack = before
        .iter()
        .find(|item| item.3.is_none())
        .ok_or("I03 durable main backpack missing")?;
    if let ([book], [paper]) = (spellbooks.as_slice(), parchments.as_slice())
        && book.3.as_deref() == Some(backpack.0.as_str())
        && paper.3 == book.3
        && book.7.is_some()
        && paper.7.is_some()
        && book.7 != paper.7
        && book.2 == 1
        && book.4.is_none()
        && paper.2 == 1
        && paper.4.as_deref() == Some(DOCUMENT_TEXT)
        && paper.5.as_deref() == Some(writer)
        && paper.6.as_deref() == Some("1")
        && count(before) == 170
        && count(after) == 12
        && unchanged == expected_unchanged
    {
        return Ok(());
    }
    Err(format!("I03 durable purchases or collateral inventory mismatch: {after:?}").into())
}

fn require_gold(
    client: &DevClientSession,
    definition: std::num::NonZeroU32,
    expected: u64,
) -> TestResult {
    let observed: u64 = client
        .inventory()
        .ok_or("I03 inventory missing")?
        .entries
        .iter()
        .filter(|item| item.item_definition_ref == definition)
        .map(|item| u64::from(item.count.get()))
        .sum();
    if observed != expected {
        return Err(format!("I03 carried gold expected {expected}, observed {observed}").into());
    }
    Ok(())
}

async fn walk_once(
    client: &mut DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
) -> TestResult {
    for &direction in path {
        let before = tile(client.world_spatial().actor_position)?;
        let expected = destination(world, before, direction).ok_or("missing route destination")?;
        harness_support::route_step(client, direction, expected).await?;
    }
    Ok(())
}

async fn write_and_look(
    client: &mut DevClientSession,
    parchment: std::num::NonZeroU32,
) -> TestResult<(CommandStatus, wire::ItemLookResult)> {
    use oteryn_protocol_oteryn::mail;

    let handle = carried_handle(client, parchment)?;
    let target = wire::ItemLookTarget::Item(handle);
    let (status, blank) = look(client, target.clone()).await?;
    require_mechanic_acceptance(status, "blank-document-look")?;
    let wire::ItemLookResult::Text(blank) = blank else {
        return Err("blank-document LOOK refused".into());
    };
    // https://tibia.fandom.com/wiki/Parchment_(Rewritable)
    const BLANK: &str = "You see parchment.\nIt weighs 2.00 oz.\nIt is rewriteable.";
    if blank != BLANK {
        return Err(format!("unexpected blank-document description: {blank:?}").into());
    }

    let payload = mail::encode_intent(&mail::MailIntent::WriteText {
        item_handle: handle.get(),
        text: DOCUMENT_TEXT.into(),
    })
    .map_err(|error| format!("document write encode: {error:?}"))?;
    let reply = client
        .session_mut()
        .gated_command(
            u32::from(mail::CAPABILITY_MAIL_V1),
            u32::from(mail::COMMAND_TYPE_MAIL),
            &payload,
        )
        .await?;
    require_mechanic_acceptance(reply.status, "document-write")?;
    if reply.payload != [mail::MailOutcome::TextWritten as u8] {
        return Err(format!("document write refused: {:?}", reply.payload).into());
    }

    let expected = (
        CommandStatus::Accepted,
        wire::ItemLookResult::Text(format!("{BLANK}\nYou read: {DOCUMENT_TEXT}")),
    );
    let observed = look(client, target).await?;
    if observed != expected {
        return Err(
            format!("written document LOOK expected={expected:?} observed={observed:?}").into(),
        );
    }
    Ok(observed)
}

fn carried_handle(
    client: &DevClientSession,
    definition: std::num::NonZeroU32,
) -> TestResult<NonZeroU64> {
    let mut matches = client
        .inventory()
        .ok_or("I03 inventory missing")?
        .entries
        .iter()
        .filter(|entry| entry.item_definition_ref == definition);
    let item = matches.next().ok_or("I03 carried LOOK target missing")?;
    if item.count.get() != 1 || matches.next().is_some() {
        return Err(
            format!("I03 expected exactly one carried item of definition {definition}").into(),
        );
    }
    Ok(item.handle)
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(600), verdict::observe(journey(clients)))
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

// Global entries: https://tibia.fandom.com/wiki/Buzz,
// https://tibia.fandom.com/wiki/Magic_Patch and https://tibia.fandom.com/wiki/Scorch.
// https://tibia.fandom.com/wiki/Practise_Magic_Missile documents an NPC-only spell.
const LEVEL_ONE_SPELLBOOK: &str = concat!(
    "Spells for Level 1\n",
    "  exori infir vis - Buzz : 6\n",
    "  exura infir - Magic Patch : 6\n",
    "  exevo infir flam hur - Scorch : 8\n",
    "\n",
);

async fn require_known_spells(clients: &SeamClients<'_>) -> TestResult {
    use sqlx::Connection as _;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let learned: Vec<String> = sqlx::query_scalar(
        "SELECT spell_key FROM game_character_known_spells
         WHERE character_id = encode($1, 'hex')::uuid ORDER BY spell_key",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_all(&mut database)
    .await?;
    if learned
        != [
            "candidate:spell/buzz",
            "candidate:spell/magic_patch",
            "candidate:spell/scorch",
        ]
    {
        return Err(format!("I03 known level-one sorcerer spells: {learned:?}").into());
    }
    Ok(())
}

fn spellbook_matches(value: &str, expected: &str) -> bool {
    value == expected
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn review_second_spellbook_rejects_truncated_wrong_and_incomplete_lists() {
        let expected = "Spells for Level 8\n  alpha - A : 20\n  beta - B : 50%\n\n";
        assert!(spellbook_matches(expected, expected));
        assert!(!spellbook_matches(
            "Spells for Level 8\n  alpha - A : 20\n\n",
            expected
        ));
        assert!(!spellbook_matches(&expected.replace("50%", "50"), expected));
        assert!(!spellbook_matches(
            &expected.replace("beta", "gamma"),
            expected
        ));
    }

    #[test]
    fn unavailable_handle_is_nonzero_and_outside_normal_allocation() {
        assert_eq!(
            NonZeroU64::new(u64::MAX).map(NonZeroU64::get),
            Some(u64::MAX)
        );
    }
}
