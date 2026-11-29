//! C19b: exact Newhaven first-entry inventory and equipment across fresh admission.
use super::*;
use oteryn_protocol_oteryn::container_tree::ContainerViewOutcome;
use oteryn_protocol_oteryn::item_view::{ItemHandle, wire_slot};
use sqlx::Connection;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(120), verdict::observe(journey(clients)))
            .await;
    let (status, detail) = match result {
        Ok(Ok(())) => (
            "PASS",
            "five-vocations;once-only-custody;paladin-quiver".to_owned(),
        ),
        Ok(Err(error)) => (
            "FAIL",
            error
                .to_string()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join("-"),
        ),
        Err(_) => ("FAIL", "step=journey;observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=C19b.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

struct VocationKit {
    vocation: &'static str,
    account: &'static str,
    weapon: u32,
    offhand: Option<u32>,
    mana: u32,
    health: u32,
    rune: bool,
}

// Global's Newhaven and 15.12 pages describe the tutorial without listing kit
// quantities. Use Crystal 201189f8, data-global/lib/others/newhaven.lua:3-95,
// 126-142 for the kits. The base backpack grant also supplies rope and shovel.
const KITS: [VocationKit; 5] = [
    VocationKit {
        vocation: "sorcerer",
        account: "NODE_BOOT_C19B_SORCERER_ACCOUNT",
        weapon: 21348,
        offhand: Some(21400),
        mana: 10,
        health: 2,
        rune: true,
    },
    VocationKit {
        vocation: "druid",
        account: "NODE_BOOT_C19B_DRUID_ACCOUNT",
        weapon: 21350,
        offhand: Some(21400),
        mana: 10,
        health: 2,
        rune: true,
    },
    VocationKit {
        vocation: "paladin",
        account: "NODE_BOOT_C19B_PALADIN_ACCOUNT",
        weapon: 3350,
        offhand: Some(35562),
        mana: 7,
        health: 5,
        rune: false,
    },
    VocationKit {
        vocation: "knight",
        account: "NODE_BOOT_C19B_KNIGHT_ACCOUNT",
        weapon: 3272,
        offhand: Some(3412),
        mana: 2,
        health: 10,
        rune: false,
    },
    VocationKit {
        vocation: "monk",
        account: "NODE_BOOT_C19B_MONK_ACCOUNT",
        weapon: 50166,
        offhand: None,
        mana: 5,
        health: 7,
        rune: false,
    },
];

type Placement = (u32, u32, i16, Option<i16>);

impl VocationKit {
    fn grants(&self) -> Vec<Placement> {
        let mut items = vec![
            (3355, 1, 1, Some(1)),
            (3561, 1, 1, Some(2)),
            (3559, 1, 1, Some(3)),
            (3552, 1, 1, Some(4)),
            (34017, 1, 1, Some(10)),
            (self.weapon, 1, 1, Some(5)),
        ];
        if let Some(offhand) = self.offhand {
            items.push((offhand, 1, 1, Some(6)));
        }
        items.extend([
            (268, self.mana, 2, None),
            (266, self.health, 2, None),
            (3031, 50, 2, None),
            (3578, 1, 2, None),
        ]);
        if self.rune {
            items.push((21351, 1, 2, None));
        }
        if self.vocation == "paladin" {
            items.extend([(3447, 100, 3, None); 2]);
        }
        items
    }
}

async fn durable_grants(
    database: &mut sqlx::PgConnection,
    character: &[u8; 16],
) -> TestResult<Vec<(String, i64, i16, Option<i16>, String, String, String, bool)>> {
    Ok(sqlx::query_as(
        "SELECT g.definition_production_key, g.quantity, g.kit_destination, g.kit_slot,
                g.item_instance_id::text, g.transaction_id::text, g.event_id::text,
                coalesce(g.outcome = 1 AND i.lifecycle = 1 AND i.quantity = g.quantity
                AND i.definition_family = g.definition_family
                AND i.definition_production_key = g.definition_production_key
                AND i.definition_revision_ref = g.definition_revision_ref
                AND i.minted_transaction_id = g.transaction_id AND CASE g.kit_destination
                  WHEN 1 THEN EXISTS (SELECT 1 FROM game_character_equipment_slots e
                    WHERE e.character_id=g.character_id AND e.world_id=g.world_id AND e.slot=g.kit_slot AND e.item_instance_id=g.item_instance_id)
                  WHEN 2 THEN EXISTS (SELECT 1 FROM game_item_container_entries e
                    JOIN game_item_container_slots b ON b.character_id=e.character_id AND b.world_id=e.world_id AND b.item_instance_id=e.parent_item_instance_id
                    WHERE e.character_id=g.character_id AND e.world_id=g.world_id AND e.item_instance_id=g.item_instance_id
                      AND e.parent_item_instance_id=g.kit_parent AND e.placement_ordinal=g.kit_ordinal)
                  WHEN 3 THEN EXISTS (SELECT 1 FROM game_item_nested_entries e
                    JOIN game_character_equipment_slots q ON q.item_instance_id=e.parent_item_instance_id AND q.world_id=e.world_id
                    WHERE q.character_id=g.character_id AND q.slot=6 AND e.world_id=g.world_id AND e.item_instance_id=g.item_instance_id
                      AND e.parent_item_instance_id=g.kit_parent AND e.placement_ordinal=g.kit_ordinal)
                  ELSE false END, false)
         FROM game_character_starter_grants g LEFT JOIN game_item_instances i USING (world_id,item_instance_id)
         WHERE g.character_id=encode($1,'hex')::uuid AND g.template_key LIKE 'oteryn:starter.newhaven.%'
         ORDER BY g.template_key LIMIT 32",
    )
    .bind(character.as_slice())
    .fetch_all(database)
    .await?)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let index = provisioning::item_index()?;
    let reference = |id| provisioning::item_reference(&index, id);
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    for (ordinal, kit) in KITS.iter().enumerate() {
        let fixture = character_prep::dedicated_character(clients, kit.account).await?;
        let scoped = fixture.clients(clients);
        let character = &scoped.characters[0];
        let grants = kit.grants();
        let mut expected = starter_inventory::StarterLoadout {
            backpack: reference(2854)?,
            entries: vec![(reference(3003)?, 1), (reference(3457)?, 1)],
            equipment: Vec::new(),
        };
        for &(id, count, destination, slot) in &grants {
            match destination {
                1 => expected.equipment.push((
                    wire_slot(u8::try_from(slot.ok_or("missing slot")?)?).ok_or("invalid slot")?,
                    reference(id)?,
                    count,
                )),
                2 => expected.entries.push((reference(id)?, count)),
                _ => {}
            }
        }
        if !durable_grants(&mut database, character).await?.is_empty() {
            return Err(format!(
                "{} starter grant exists before first admission",
                kit.vocation
            )
            .into());
        }
        let tag = 0xc9 + u8::try_from(ordinal)?;
        let capture = oteryn_dev_client::WireCapture::default();
        let mut first =
            connect_character_with_capture(&scoped, tag, 0, Some(capture.clone())).await?;
        let prior = first.join_snapshot().game_session_id;
        let (vocation, level) = build(&mut database, character).await?;
        if vocation != kit.vocation || level != 1 {
            return Err(format!(
                "expected level-one {}, observed {vocation} level {level}",
                kit.vocation
            )
            .into());
        }
        let arrows = (kit.vocation == "paladin")
            .then(|| reference(3447))
            .transpose()?;
        let baseline = capacity_baseline(&first, kit)?;
        let open_boundary = verify_and_release(&mut first, &expected, arrows, clients.url).await?;
        drop(first);
        let capture = capture.into_bytes()?;
        verify_capacity(&capture.0, baseline).await?;
        if let Some(boundary) = open_boundary {
            super::client_row_c19b::write_capture(character, prior.as_bytes(), capture, boundary)?;
        }
        let custody = durable_custody(&mut database, character).await?;
        assert_durable_custody(&custody, &grants)?;
        let receipts = durable_grants(&mut database, character).await?;
        let mut actual = receipts
            .iter()
            .map(|row| (&row.0, row.1, row.2, row.3))
            .collect::<Vec<_>>();
        let oracle = grants
            .iter()
            .map(|&(id, count, destination, slot)| {
                (
                    format!("oteryn:item.tibia.i{id}"),
                    i64::from(count),
                    destination,
                    slot,
                )
            })
            .collect::<Vec<_>>();
        let mut oracle = oracle
            .iter()
            .map(|row| (&row.0, row.1, row.2, row.3))
            .collect::<Vec<_>>();
        actual.sort_unstable();
        oracle.sort_unstable();
        if actual != oracle || receipts.iter().any(|row| !row.7) {
            return Err(format!(
                "{} durable grant or placement mismatch: {receipts:?}",
                kit.vocation
            )
            .into());
        }
        let capture = oteryn_dev_client::WireCapture::default();
        let mut fresh =
            connect_character_with_capture(&scoped, tag, 0, Some(capture.clone())).await?;
        if fresh.join_snapshot().game_session_id == prior {
            return Err("C19b reused the first admission".into());
        }
        let baseline = capacity_baseline(&fresh, kit)?;
        verify_and_release(&mut fresh, &expected, arrows, clients.url).await?;
        drop(fresh);
        let (server_wire, _) = capture.into_bytes()?;
        verify_capacity(&server_wire, baseline).await?;
        if build(&mut database, character).await? != (vocation, level) {
            return Err(format!("{} character build changed after relog", kit.vocation).into());
        }
        if durable_grants(&mut database, character).await? != receipts
            || durable_custody(&mut database, character).await? != custody
        {
            return Err(format!("{} starter receipt changed after relog", kit.vocation).into());
        }
        evidence(&format!(
            "C19B_VOCATION name={} receipts={} relog=exact",
            kit.vocation,
            receipts.len()
        ));
    }
    Ok(())
}

async fn verify_and_release(
    client: &mut oteryn_dev_client::DevClientSession,
    expected: &starter_inventory::StarterLoadout,
    arrows: Option<std::num::NonZeroU32>,
    url: &str,
) -> TestResult<Option<[u64; 2]>> {
    let inventory = client
        .inventory()
        .ok_or("C19b inventory snapshot absent")?
        .clone();
    starter_inventory::check_starter(&inventory, expected)?;
    let closed = oteryn_dev_client::OpenContainer::default();
    if client.open_container() != Some(&closed) {
        return Err(format!(
            "C19b nonempty admission corpse view: {:?}",
            client.open_container()
        )
        .into());
    }
    let mut handles = std::collections::BTreeSet::new();
    if inventory
        .main_backpack
        .iter()
        .chain(&inventory.entries)
        .chain(inventory.equipment.iter().map(|equipped| &equipped.item))
        .any(|item| !handles.insert(item.handle))
    {
        return Err("C19b starter inventory reused a handle".into());
    }
    let mut open_boundary = None;
    let expected_views = if let Some(arrows) = arrows {
        let session = client.session_mut();
        let snapshot_sequence = session.last_server_sequence();
        let until = tokio::time::Instant::now() + Duration::from_secs(5);
        let mut frames = 0;
        loop {
            let remaining = until
                .checked_duration_since(tokio::time::Instant::now())
                .ok_or("C19b admission stream did not become idle")?;
            if !session
                .service_one_idle_frame(remaining.min(Duration::from_millis(100)))
                .await?
            {
                if remaining < Duration::from_millis(100) {
                    return Err("C19b admission stream did not become idle".into());
                }
                break;
            }
            frames += 1;
            check_pre_open_events(session)?;
        }
        let applied_sequence = session.last_server_sequence();
        if applied_sequence <= snapshot_sequence {
            return Err("C19b admission capacity was not applied before quiver open".into());
        }
        evidence(&format!(
            "C19B_ADMISSION_DRAIN snapshot_sequence={snapshot_sequence} applied_sequence={applied_sequence} frames={frames}"
        ));
        open_boundary = Some([frames, applied_sequence]);
        let quiver = inventory
            .equipment
            .iter()
            .find(|equipped| {
                equipped.slot == oteryn_protocol_oteryn::item_view::EquipmentSlot::RightHand
            })
            .ok_or("C19b equipped quiver absent")?;
        Some(assert_quiver(client.session_mut(), quiver.item.handle, arrows).await?)
    } else {
        None
    };
    harness_support::asserted_logout(client, url).await?;
    let late = client
        .take_events()
        .into_iter()
        .filter(custody_change)
        .collect::<Vec<_>>();
    if client.inventory() != Some(&inventory)
        || client.open_container() != Some(&closed)
        || client
            .session_mut()
            .container_views()
            .filter(|views| !views.views.is_empty())
            != expected_views.as_ref()
        || !late.is_empty()
    {
        return Err(format!(
            "C19b custody changed before logout: inventory={:?} corpse={:?} later={late:?}",
            client.inventory(),
            client.open_container()
        )
        .into());
    }
    Ok(open_boundary)
}

pub(super) fn check_pre_open_events<S: oteryn_dev_client::native_session::SessionStream>(
    session: &mut oteryn_dev_client::native_session::Session<S>,
) -> TestResult {
    if session.take_events().iter().any(custody_change) {
        return Err("C19b collateral custody publication before quiver open".into());
    }
    Ok(())
}

pub(super) async fn assert_quiver<S: oteryn_dev_client::native_session::SessionStream>(
    session: &mut oteryn_dev_client::native_session::Session<S>,
    handle: ItemHandle,
    arrows: std::num::NonZeroU32,
) -> TestResult<oteryn_protocol_oteryn::container_tree::ContainerViews> {
    use oteryn_dev_client::client_runtime::container_tree as runtime;
    use oteryn_dev_client::client_ui::container_tree::{
        ContainerPanel, protocol, view::panel_text,
    };
    use oteryn_dev_client::client_ui::house_container_capacity::project;
    let mut panel = ContainerPanel::default();
    project(&mut panel, runtime::initial(session));
    let intent = panel
        .open(handle, None)
        .ok_or("C19b quiver control unavailable")?;
    let command_id = session.next_command_id();
    let reference_sequence = session.last_server_sequence();
    evidence(&format!(
        "C19B_QUIVER_OPEN command_id={command_id} reference_sequence={reference_sequence}"
    ));
    let result = runtime::send(session, intent).await?;
    protocol::apply_result(&mut panel, result);
    if result != Some(ContainerViewOutcome::Opened) {
        return Err(format!(
            "C19b quiver refused: command_id={command_id} reference_sequence={reference_sequence} server_sequence={} result={result:?}",
            session.last_server_sequence()
        )
        .into());
    }
    let expected_sequence = session
        .last_server_sequence()
        .checked_add(1)
        .ok_or("C19b quiver publication sequence overflow")?;
    let views = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let mut publication = None;
            for event in session.wait_for_events(Duration::from_secs(5)).await? {
                match event {
                    oteryn_dev_client::SessionEvent::ContainerViews(delta) => {
                        if delta.server_sequence != expected_sequence {
                            return Err(format!(
                                "C19b quiver publication at {}, expected {expected_sequence}",
                                delta.server_sequence
                            )
                            .into());
                        }
                        if publication.replace(delta.value).is_some() {
                            return Err("C19b duplicate quiver publication".into());
                        }
                    }
                    event if custody_change(&event) => {
                        return Err("C19b collateral item publication before quiver view".into());
                    }
                    _ => {}
                }
            }
            if let Some(views) = publication {
                return Ok::<_, Box<dyn std::error::Error>>(views);
            }
        }
    })
    .await??;
    let [view] = views.views.as_slice() else {
        return Err(format!("C19b expected only quiver view: {views:?}").into());
    };
    if view.container_handle != handle
        || view.parent_handle.is_some()
        || view.capacity != 6 // Tibia Fandom, Quiver infobox volume.
        || view.entries.len() != 2
        || view.entries[0].handle == view.entries[1].handle
        || view.entries.iter().any(|item| {
            item.item_definition_ref != arrows || item.count.get() != 100 || item.sub_type != 0 || item.appearance_id != 3447
        })
    {
        return Err(format!("C19b quiver custody mismatch: {view:?}").into());
    }
    project(&mut panel, Some(views.clone()));
    if panel.pending
        || panel.current() != Some(view)
        || panel.rows() != view.entries
        || panel_text(&panel) != format!("Container {handle} — 2 / 6 items — Opened")
    {
        return Err(format!("C19b quiver panel mismatch: {}", panel_text(&panel)).into());
    }
    Ok(views)
}

fn custody_change(event: &oteryn_dev_client::SessionEvent) -> bool {
    matches!(
        event,
        oteryn_dev_client::SessionEvent::Inventory(_)
            | oteryn_dev_client::SessionEvent::OpenContainer(_)
            | oteryn_dev_client::SessionEvent::ContainerViews(_)
    )
}

async fn build(
    database: &mut sqlx::PgConnection,
    character: &[u8; 16],
) -> TestResult<(String, i64)> {
    Ok(sqlx::query_as(
        "SELECT b.vocation, p.level FROM game_character_build_state b
         JOIN game_character_progression_state p USING (character_id)
         WHERE b.character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(database)
    .await?)
}

fn capacity_baseline(
    client: &oteryn_dev_client::DevClientSession,
    kit: &VocationKit,
) -> TestResult<harness_support::CapacityAssertions> {
    // Centi-ounces, summing the cited Fandom weights for the exact quantities in
    // the independently specified kit. The 600 oz Newhaven level-one baseline
    // is documented in ITEM-LOOP-1 (D1199) from the Global admission evidence.
    let carried = match kit.vocation {
        "sorcerer" | "druid" => 21_820,
        "paladin" => 37_510,
        "knight" => 24_210,
        "monk" => 20_410,
        _ => return Err("C19b missing vocation weight oracle".into()),
    };
    harness_support::capacity_baseline(
        client.selected_capabilities(),
        60_000,
        carried,
        client
            .last_server_sequence()
            .checked_add(1)
            .ok_or("C19b sequence overflow")?,
    )
}

async fn verify_capacity(
    mut wire: &[u8],
    mut baseline: harness_support::CapacityAssertions,
) -> TestResult {
    use oteryn_dev_client::native_session::read_frame;
    use oteryn_protocol_oteryn::decode_state_delta;
    while !wire.is_empty() {
        let frame = read_frame(&mut wire).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::StateDelta {
            baseline.observe_delta(
                decode_state_delta(envelope.payload())?,
                envelope.server_sequence(),
                &mut None,
            )?;
        }
    }
    baseline.require_publication()
}

type DurableItem = (String, String, i64, bool, String, Option<String>);

async fn durable_custody(
    database: &mut sqlx::PgConnection,
    character: &[u8; 16],
) -> TestResult<Vec<DurableItem>> {
    Ok(sqlx::query_as(
        "WITH RECURSIVE roots AS (
           SELECT item_instance_id, world_id, 'backpack'::text AS location
             FROM game_item_container_slots WHERE character_id=encode($1,'hex')::uuid
           UNION ALL
           SELECT item_instance_id, world_id, 'slot/' || slot::text
             FROM game_character_equipment_slots WHERE character_id=encode($1,'hex')::uuid
         ), held(item_instance_id,world_id,location,parent,depth) AS (
           SELECT item_instance_id,world_id,location,NULL::uuid,0 FROM roots
           UNION ALL
           SELECT child.item_instance_id, h.world_id, h.location || '/entry', h.item_instance_id, h.depth+1
             FROM held h
             CROSS JOIN LATERAL (
               SELECT item_instance_id FROM game_item_container_entries e
                WHERE e.character_id=encode($1,'hex')::uuid AND e.world_id=h.world_id
                  AND e.parent_item_instance_id=h.item_instance_id
               UNION ALL
               SELECT item_instance_id FROM game_item_nested_entries e
                WHERE e.world_id=h.world_id AND e.parent_item_instance_id=h.item_instance_id
             ) child
            WHERE h.depth < 3
         )
         SELECT h.location,i.definition_production_key,i.quantity,i.lifecycle=1,
                i.item_instance_id::text,h.parent::text
           FROM held h JOIN game_item_instances i USING (item_instance_id,world_id)
          ORDER BY h.location,i.item_instance_id LIMIT 501",
    )
    .bind(character.as_slice())
    .fetch_all(database)
    .await?)
}

fn assert_durable_custody(custody: &[DurableItem], grants: &[Placement]) -> TestResult {
    let mut expected = vec![
        (
            "backpack".to_owned(),
            "oteryn:item.tibia.i2854".to_owned(),
            1,
        ),
        (
            "backpack/entry".to_owned(),
            "oteryn:item.tibia.i3003".to_owned(),
            1,
        ),
        (
            "backpack/entry".to_owned(),
            "oteryn:item.tibia.i3457".to_owned(),
            1,
        ),
    ];
    for &(id, count, destination, slot) in grants {
        let location = match destination {
            1 => format!("slot/{}", slot.ok_or("C19b slot absent")?),
            2 => "backpack/entry".to_owned(),
            3 => "slot/6/entry".to_owned(),
            _ => return Err("C19b unexpected oracle placement".into()),
        };
        expected.push((
            location,
            format!("oteryn:item.tibia.i{id}"),
            i64::from(count),
        ));
    }
    let mut actual = custody
        .iter()
        .map(|row| (row.0.as_str(), row.1.as_str(), row.2))
        .collect::<Vec<_>>();
    let mut expected = expected
        .iter()
        .map(|row| (row.0.as_str(), row.1.as_str(), row.2))
        .collect::<Vec<_>>();
    actual.sort_unstable();
    expected.sort_unstable();
    if actual != expected || custody.iter().any(|row| !row.3) {
        return Err(format!("C19b durable inventory differs: {custody:?}").into());
    }
    Ok(())
}
