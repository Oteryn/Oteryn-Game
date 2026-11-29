//! Capture the inventory and own-vitals payloads exposed after a real rune command.
use super::*;
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::{actor_spell, item_view, refusal_detail::RefusalDetail, world_object};
use sqlx::Connection;
use std::io::Write;

const LIGHT_MAGIC_MISSILE_RUNE: u32 = 3174;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let result =
        verdict::indexed_timeout(Duration::from_secs(240), verdict::observe(capture(clients)))
            .await;
    match result {
        Ok(Ok(())) => evidence(
            "e2e_all scenario=C06.client status=FAIL evidence=production-control-replay-not-run",
        ),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=C06.client status=FAIL evidence={error}"
        )),
        Err(_) => {
            evidence("e2e_all scenario=C06.client status=FAIL evidence=240s-journey-deadline")
        }
    }
}

async fn capture(clients: &SeamClients<'_>) -> TestResult {
    let capture_root = required("E2E_ALL_CAPTURE_DIR")?;
    let capture_root = Path::new(&capture_root);
    if !std::fs::symlink_metadata(capture_root)?.is_dir()
        || std::fs::read_dir(capture_root)?.next().is_some()
    {
        return Err("C06 requires a fresh empty capture directory".into());
    }
    let caster =
        character_prep::dedicated_character(clients, "NODE_BOOT_C06_CASTER_ACCOUNT").await?;
    let (accounts, characters) = caster.replace_slot(clients, 1)?;
    let character = *characters.get(1).ok_or("C06 caster absent")?;
    let scope = SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let clients = &scope;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let mut prepared = connect_world(clients, 0xc6).await?;
    let preparation_session = prepared.join_snapshot().game_session_id;
    evidence("FIXTURE row=C06.client profile=c06-sorcerer level=15 gold_item=3035 gold_count=3 purpose=live-rune-purchase");
    request_fixture_control(
        uuid_text(preparation_session.as_bytes()),
        "--profile",
        full_row_c06::PREPARATION.profile.to_owned(),
    )
    .await?;
    harness_support::asserted_logout(&mut prepared, clients.url).await?;

    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let index = provisioning::item_index()?;
    let rune = provisioning::item_reference(&index, LIGHT_MAGIC_MISSILE_RUNE)?;
    let mut client = connect_world(clients, 0xc7).await?;
    let initial = client.inventory().ok_or("C06 admission inventory absent")?;
    if initial
        .entries
        .iter()
        .any(|entry| entry.item_definition_ref == rune)
    {
        return Err("C06 rune was present before the live purchase".into());
    }
    full_row_c06::acquire(
        &mut client,
        world,
        &metadata.npcs,
        rune,
        LIGHT_MAGIC_MISSILE_RUNE,
        1,
    )
    .await?;
    let before_inventory = client.inventory().cloned().ok_or("C06 inventory absent")?;
    let before_vitals = client.actor_vitals().copied().ok_or("C06 vitals absent")?;
    let before_items = carried_items(&mut database, character).await?;
    client.take_events();
    let mut runes = before_inventory
        .entries
        .iter()
        .filter(|entry| entry.item_definition_ref == rune);
    let purchased = runes.next().ok_or("C06 purchased rune absent")?;
    if purchased.count.get() != 1 || runes.next().is_some() {
        return Err("C06 live purchase did not yield exactly one one-charge rune stack".into());
    }
    let handle = purchased.handle;

    // A real backpack handle reaches the rune bridge. Its cross-floor target must
    // be refused before charging the item or changing vitals.
    let position = client.world_spatial().actor_position;
    let invalid = world_object::UseIntent {
        target: world_object::UseTarget::Item(handle),
        use_with: None,
        use_with_map_item: None,
        use_with_position: Some(actor_spell::SpellTargetPosition {
            x: position.x,
            y: position.y,
            floor: position
                .floor
                .checked_sub(1)
                .ok_or("C06 cross-floor target overflow")?,
        }),
    };
    let payload = world_object::encode_item_use_intent(&invalid)
        .map_err(|error| format!("C06 refusal encode: {error:?}"))?;
    if !client
        .session_mut()
        .is_selected(oteryn_protocol_oteryn::refusal_detail::CAPABILITY_REFUSAL_DETAIL_V1)
    {
        return Err("C06 directional refusal capability was not negotiated".into());
    }
    let sequence_before_use = client.last_server_sequence();
    let reply = client.session_mut().world_context_use(&payload).await?;
    evidence(&format!(
        "C06_CLIENT_USE_RESULT session={} command_id={} status={:?} server_sequence={} payload={:?}",
        uuid_text(client.join_snapshot().game_session_id.as_bytes()),
        reply.command_id,
        reply.status,
        reply.server_sequence,
        reply.payload,
    ));
    if reply.server_sequence <= sequence_before_use {
        return Err("C06 refusal reply did not advance the live session sequence".into());
    }
    let (payload, detail) =
        oteryn_protocol_oteryn::refusal_detail::split_refusal_detail(&reply.payload)
            .map_err(|error| format!("C06 refusal detail: {error:?}"))?;
    let disposition = world_object::decode_use_result(payload)
        .map_err(|error| format!("C06 use result: {error:?}"))?;
    check_floor_refusal(reply.status, disposition, detail)?;
    let session = client.join_snapshot().game_session_id;
    let result_file = capture_root.join(format!(
        "c06-{}-{}-{}.use-result",
        uuid_text(session.as_bytes()),
        reply.command_id,
        reply.server_sequence
    ));
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&result_file)?
        .write_all(&reply.payload)?;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    assert_no_refusal_changes(&mut client)?;
    check_committed_vitals(&mut database, character, before_vitals).await?;
    if carried_items(&mut database, character).await? != before_items {
        return Err("C06 PostgreSQL carried item or container custody changed".into());
    }
    if client.inventory() != Some(&before_inventory)
        || client.actor_vitals() != Some(&before_vitals)
    {
        return Err("C06 client state changed before logout completed".into());
    }
    drop(client);
    let mut fresh = connect_world(clients, 0xc8).await?;
    let fresh_session = fresh.join_snapshot().game_session_id;
    if fresh_session == session {
        return Err("C06 relog reused the refusal session".into());
    }
    let fresh_inventory = fresh
        .inventory()
        .cloned()
        .ok_or("C06 relog inventory absent")?;
    let fresh_vitals = fresh
        .actor_vitals()
        .copied()
        .ok_or("C06 relog vitals absent")?;
    check_durable_state(
        &before_inventory,
        before_vitals,
        &fresh_inventory,
        fresh_vitals,
    )?;
    check_committed_vitals(&mut database, character, fresh_vitals).await?;

    if carried_items(&mut database, character).await? != before_items {
        return Err("C06 PostgreSQL carried state changed after fresh admission".into());
    }
    if std::fs::read(&result_file)? != reply.payload {
        return Err("C06 captured refusal differs from the live command reply".into());
    }
    let session_api = fresh.session_mut();
    let (sequence, raw_body) = session_api.qualification_join_body();
    let file = capture_root.join(format!(
        "c06-{}-{sequence}.snapshot",
        uuid_text(fresh_session.as_bytes())
    ));
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&file)?
        .write_all(raw_body)?;
    let (inventory, vitals) = session_api.qualification_replay_join_inventory_and_vitals(
        fresh_session,
        sequence,
        &std::fs::read(&file)?,
    )?;
    if inventory != fresh_inventory || vitals != fresh_vitals {
        return Err("C06 wire replay differs from the fresh admission".into());
    }
    check_durable_state(&before_inventory, before_vitals, &inventory, vitals)?;
    evidence(&format!(
        "C06_CLIENT_CHECK post-refusal-relog-snapshot-decode session={} sequence={sequence}",
        uuid_text(fresh_session.as_bytes())
    ));

    harness_support::asserted_logout(&mut fresh, clients.url).await?;
    Ok(())
}

fn assert_no_refusal_changes(client: &mut DevClientSession) -> TestResult {
    for event in client.take_events() {
        if matches!(
            event,
            SessionEvent::Inventory(_)
                | SessionEvent::ContainerViews(_)
                | SessionEvent::OpenContainer(_)
                | SessionEvent::ActorVitals(_)
                | SessionEvent::ActorCooldowns(_)
                | SessionEvent::ItemEffects(_)
                | SessionEvent::AchievementEarned(_)
                | SessionEvent::InventoryCapacity(_)
                | SessionEvent::NpcConversation(_)
                | SessionEvent::NpcTradeWindow(_)
                | SessionEvent::GiftOfLife { .. }
        ) {
            return Err(format!("C06 unexpected publication through logout: {event:?}").into());
        }
    }
    Ok(())
}

pub(super) async fn check_committed_vitals(
    database: &mut sqlx::PgConnection,
    character: [u8; 16],
    expected: actor_spell::ActorVitals,
) -> TestResult {
    let (health, mana) = sqlx::query_as::<_, (Option<i32>, Option<i32>)>(
        "SELECT health, mana FROM game_character_last_positions
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(database)
    .await?;
    let actual = (
        health.unwrap_or(i32::try_from(expected.max_health)?),
        mana.unwrap_or(i32::try_from(expected.max_mana)?),
    );
    if actual
        != (
            i32::try_from(expected.health)?,
            i32::try_from(expected.mana)?,
        )
    {
        return Err(format!("C06 committed vitals {actual:?} differ from {expected:?}").into());
    }
    Ok(())
}

pub(super) type CarriedItem = (serde_json::Value, serde_json::Value);

pub(super) async fn carried_items(
    database: &mut sqlx::PgConnection,
    character: [u8; 16],
) -> TestResult<Vec<CarriedItem>> {
    let rows = sqlx::query_as::<_, CarriedItem>(
        "WITH roots AS (
           SELECT item_instance_id, to_jsonb(s) AS origin FROM game_item_container_slots s
             WHERE character_id=encode($1,'hex')::uuid
           UNION ALL
           SELECT item_instance_id, to_jsonb(s) FROM game_character_equipment_slots s
             WHERE character_id=encode($1,'hex')::uuid
         )
         SELECT jsonb_build_object('root', roots.origin, 'edge', to_jsonb(edge)), to_jsonb(item)
           FROM roots CROSS JOIN LATERAL game_item_loop_subtree_edges(roots.item_instance_id) edge
           JOIN game_item_instances item ON item.item_instance_id=edge.item_instance_id
          ORDER BY roots.item_instance_id, edge.depth, edge.item_instance_id
          LIMIT 530",
    )
    .bind(character.as_slice())
    .fetch_all(database)
    .await?;
    if rows.is_empty() || rows.len() >= 530 {
        return Err("C06 PostgreSQL item snapshot is empty or exceeds the custody bound".into());
    }
    Ok(rows)
}

fn check_floor_refusal(
    status: CommandStatus,
    disposition: world_object::UseDisposition,
    detail: Option<RefusalDetail>,
) -> TestResult {
    if status == CommandStatus::Accepted
        && disposition == world_object::UseDisposition::TargetIllegal
        && detail == Some(RefusalDetail::FirstGoUpstairs)
    {
        return Ok(());
    }
    Err(format!(
        "C06 expected TargetIllegal/FirstGoUpstairs, got {status:?}/{disposition:?}/{detail:?}"
    )
    .into())
}

pub(super) fn check_durable_state(
    before: &item_view::CharacterInventory,
    before_vitals: actor_spell::ActorVitals,
    after: &item_view::CharacterInventory,
    after_vitals: actor_spell::ActorVitals,
) -> TestResult {
    fn without_handles(
        mut inventory: item_view::CharacterInventory,
    ) -> item_view::CharacterInventory {
        for entry in inventory
            .main_backpack
            .iter_mut()
            .chain(&mut inventory.entries)
            .chain(
                inventory
                    .equipment
                    .iter_mut()
                    .map(|equipped| &mut equipped.item),
            )
        {
            entry.handle = std::num::NonZeroU64::MIN;
        }
        inventory
    }
    if without_handles(before.clone()) != without_handles(after.clone()) {
        return Err("C06 refusal changed durable inventory".into());
    }
    if before_vitals != after_vitals {
        return Err(format!(
            "C06 refusal changed durable vitals: {before_vitals:?} -> {after_vitals:?}"
        )
        .into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c06_floor_refusal_rejects_generic_and_wrong_direction() {
        let target_illegal = world_object::UseDisposition::TargetIllegal;
        assert!(check_floor_refusal(CommandStatus::Accepted, target_illegal, None).is_err());
        assert!(
            check_floor_refusal(
                CommandStatus::Accepted,
                target_illegal,
                Some(RefusalDetail::FirstGoDownstairs),
            )
            .is_err()
        );
        assert!(
            check_floor_refusal(
                CommandStatus::Accepted,
                target_illegal,
                Some(RefusalDetail::FirstGoUpstairs),
            )
            .is_ok()
        );
    }

    #[test]
    fn c06_relog_rejects_vitals_and_inventory_changes_with_equal_rune_count() -> TestResult {
        let item = item_view::ItemEntry {
            appearance_id: 3174,
            handle: std::num::NonZeroU64::MIN,
            item_definition_ref: std::num::NonZeroU32::new(LIGHT_MAGIC_MISSILE_RUNE)
                .ok_or("rune id")?,
            count: std::num::NonZeroU32::MIN,
            sub_type: 0,
        };
        let before = item_view::CharacterInventory {
            entries: vec![item],
            ..Default::default()
        };
        let vitals = actor_spell::ActorVitals {
            health: 150,
            max_health: 150,
            mana: 55,
            max_mana: 55,
            soul: 1,
            harmony: 0,
            serene: false,
        };
        let mut after = before.clone();
        after.entries[0].handle = std::num::NonZeroU64::new(2).ok_or("handle")?;
        check_durable_state(&before, vitals, &after, vitals)?;
        assert!(
            check_durable_state(
                &before,
                vitals,
                &after,
                actor_spell::ActorVitals {
                    health: 149,
                    ..vitals
                }
            )
            .is_err()
        );
        after.equipment.push(item_view::EquippedItem {
            slot: item_view::EquipmentSlot::Head,
            item,
        });
        assert!(check_durable_state(&before, vitals, &after, vitals).is_err());
        Ok(())
    }
}
