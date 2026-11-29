//! C20b live death custody checks and inventory capture for the shipped client replay.
//!
//! A fresh admission supplies the exact inventory snapshot bytes consumed by
//! `crates/session/src/snapshot_state.rs::SnapshotState::install_domains`; subsequent inventory
//! deltas are consumed by `crates/session/src/domain_dispatch.rs::Session::apply_state_delta`,
//! and `crates/session/src/session_access.rs::Session::inventory` exposes the resulting state.

use super::*;

mod journey {
    use super::*;

    pub(super) async fn run_and_capture(
        clients: &SeamClients<'_>,
        world: &BundleWorld,
        spawns: &oteryn_world_bundle::spawn::Table,
        npcs: &oteryn_world_bundle::npc::Table,
    ) -> TestResult {
        use oteryn_protocol_oteryn::CommandStatus;
        character_prep::declare_seeded(
            "C20b.client",
            "sorcerer level 12 and 50,000 gold",
            "eligible for death item loss and the ordinary Amulet of Loss purchase",
        );
        let mut client = connect_character(clients, 0xcb, 0).await?;
        let fixture_session = client.join_snapshot().game_session_id;
        request_fixture_control(
            uuid_text(fixture_session.as_bytes()),
            "--profile",
            "levitate".to_owned(),
        )
        .await?;
        evidence("FIXTURE row=C20b profile=levitate purpose=sorcerer-level-12");
        character_prep::grant_item(&client, 3043, 5).await?;
        evidence("FIXTURE row=C20b item=3043 quantity=5 purpose=50,000-gold-purchase");
        harness_support::asserted_logout(&mut client, clients.url).await?;
        drop(client);
        let mut client = connect_character(clients, 0xcc, 0).await?;
        if client.join_snapshot().game_session_id == fixture_session {
            return Err("C20b setup reused the fixture session".into());
        }
        require_level(&mut client, 12).await?;
        use oteryn_protocol_oteryn::item_view as items;
        let equipment = client.inventory().ok_or("C20b setup inventory absent")?.equipment.clone();
        for item in equipment {
            let outcome = client.move_item(&items::ItemMoveIntent {
                source: item.item.handle,
                destination: items::ItemMoveDestination::MainBackpack,
            }).await?;
            if outcome.status != CommandStatus::Accepted || outcome.outcome != items::ItemMoveOutcome::Moved {
                return Err(format!("C20b setup unequip refused: {outcome:?}").into());
            }
            death_custody::wait_inventory(
                &mut client,
                |inventory| inventory.equipment.iter().all(|entry| entry.slot != item.slot),
                "C20b unequip produced no matching inventory delta",
            ).await?;
        }
        if client.inventory().is_none_or(|inventory| !inventory.equipment.is_empty()) {
            return Err("C20b setup left equipment outside the backpack".into());
        }
        let home = world
            .base()
            .subareas
            .default_town
            .and_then(|id| world.base().subareas.town(id))
            .and_then(|town| town.temple)
            .ok_or("C20b default temple missing")?;
        let temple = spatial_basis::current(&mut client)?.position(TilePos {
            x: home.x,
            y: home.y,
            floor: home.floor,
        });
        let (mut client, protected_encounter) =
            protected_death(client, clients, world, spawns, npcs, temple).await?;
        require_level(&mut client, 10).await?;
        let protected_custody = death_custody::custody(
            client.inventory().ok_or("C20b protected relog inventory missing")?,
        );
        let respawn = tile(client.world_spatial().actor_position)?;
        let path = route_avoiding(
            world,
            respawn,
            |at| at == protected_encounter.return_start,
            |at| at != protected_encounter.site,
        )
        .ok_or_else(|| format!(
            "C20b no route from respawn {respawn:?} to original approach {:?}",
            protected_encounter.return_start,
        ))?;
        for direction in path {
            encounter_step(&mut client, world, direction).await?;
        }
        if client.inventory().is_none_or(|inventory| death_custody::custody(inventory) != protected_custody) {
            return Err("C20b custody changed while returning to the encounter start".into());
        }
        let replacement = provisioning::item_reference(&provisioning::item_index()?, 2853)?;
        let initial = client
            .inventory()
            .ok_or("C20b pre-death inventory absent")?;
        let original = initial
            .main_backpack
            .as_ref()
            .ok_or("C20b requires a pre-death backpack")?;
        if original.item_definition_ref == replacement || initial.entries.is_empty() {
            return Err("C20b pre-state must contain a distinct, nonempty backpack".into());
        }
        let mut database = sqlx::PgConnection::connect(clients.url).await?;
        let original_reference = original.item_definition_ref;
        let original_bag = current_bag(&mut database, clients).await?;
        let contents = bag_contents(&mut database, &original_bag).await?;
        let index = provisioning::item_index()?;
        let wire_facts = |item: &items::ItemEntry| {
            let (key, revision) = index.definition_at(item.item_definition_ref)
                .ok_or("C20b wire item missing exact definition")?;
            Ok::<_, Box<dyn std::error::Error>>((
                key, revision, i64::from(item.count.get()), i32::try_from(item.sub_type)?,
            ))
        };
        let root: (String, String, i64, i32) = sqlx::query_as(
            "SELECT i.definition_production_key, i.definition_revision_ref, i.quantity,
                    COALESCE(f.fluid_subtype, 0)::integer
             FROM game_item_instances i LEFT JOIN game_item_fluid_states f USING(item_instance_id)
             WHERE i.item_instance_id=$1::uuid AND i.lifecycle=1",
        ).bind(&original_bag).fetch_one(&mut database).await?;
        require_same_entries(
            &[wire_facts(original)?],
            &[(root.0.as_str(), root.1.as_str(), root.2, root.3)],
        )?;
        // The carried wire surface lists direct entries by descending placement ordinal.
        let durable = contents.iter().rev().filter(|entry| entry.1 == original_bag)
            .map(|entry| (entry.3.as_str(), entry.4.as_str(), entry.5, entry.8))
            .collect::<Vec<_>>();
        let wire = initial.entries.iter().map(wire_facts).collect::<Result<Vec<_>, _>>()?;
        require_same_entries(&wire, &durable)?;
        let effects = |inventory: &oteryn_dev_client::CharacterInventory| {
            inventory.entries.is_empty()
                && inventory.equipment.is_empty()
                && inventory.main_backpack.as_ref().is_some_and(|bag| {
                    bag.item_definition_ref == replacement && bag.count.get() == 1
                })
        };

        let (_, lethal_tile) = observe_death(
            &mut client, clients, world, spawns, temple, Some(protected_encounter), effects,
        ).await?;
        let custody = verify_live_corpse(&mut database, clients, &original_bag, &contents, lethal_tile).await?;
        let observation_done = std::cell::Cell::new(false);
        // Both sessions remain live during observation. Finish any started
        // primary frame before handing the connection back to the row.
        let (observation, liveness) = tokio::join!(
            async {
                let result = observe_corpse_on_wire(
                    &mut database, clients, &custody.corpse, lethal_tile,
                    protected_encounter.return_start, original_reference,
                ).await;
                observation_done.set(true);
                result
            },
            async {
                while !observation_done.get() {
                    client.service_liveness(Duration::from_millis(100)).await?;
                }
                Ok::<(), oteryn_dev_client::DevClientError>(())
            },
        );
        liveness?;
        observation?;
        let settled = client
            .inventory()
            .ok_or("C20b respawn inventory missing")?
            .clone();
        let pending = open_backpack(&mut client, &[]).await?;
        let previous = client.join_snapshot().game_session_id;
        drain_through_logout(&mut client, clients.url, &settled, pending, None).await?;
        drop(client);
        use oteryn_protocol_oteryn::{
            attack::CAPABILITY_ATTACK_V1,
            capability_tables::CAPABILITY_WORLD_SPATIAL_FIELDS,
            container_tree::CAPABILITY_CONTAINER_TREE_V1,
            inventory_capacity::CAPABILITY_INVENTORY_CAPACITY_V1,
            item_view::{
                CAPABILITY_ITEM_APPEARANCE_V1, CAPABILITY_ITEM_EQUIP_DROP_V1,
                CAPABILITY_ITEM_VIEW_MOVE_V1,
            },
            logout::CAPABILITY_LOGOUT_V1,
            world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
            world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
            world_object::CAPABILITY_ITEM_USE_V1,
            world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
        };
        // The inventory relog needs the World admission floor, the inventory
        // panel, and the combat and capacity observations used before logout.
        let capabilities = [
            CAPABILITY_ITEM_VIEW_MOVE_V1,
            CAPABILITY_WORLD_SPATIAL_ENTITIES,
            CAPABILITY_WORLD_INTERACTION_V1,
            CAPABILITY_ITEM_EQUIP_DROP_V1,
            CAPABILITY_CONTAINER_TREE_V1,
            CAPABILITY_ITEM_USE_V1,
            CAPABILITY_ATTACK_V1,
            CAPABILITY_WORLD_MAP_VIEW_V1,
            CAPABILITY_LOGOUT_V1,
            CAPABILITY_WORLD_SPATIAL_FIELDS,
            CAPABILITY_ITEM_APPEARANCE_V1,
            CAPABILITY_INVENTORY_CAPACITY_V1,
        ];
        let mut admission_frames = Vec::new();
        let mut client = super::super::connect_character_recording(
            clients, 0xcc, 0, &capabilities, Some(&mut admission_frames),
        ).await?;
        let session = client.join_snapshot().game_session_id;
        if session == previous || client.world_spatial().actor_position != temple {
            return Err(
                "C20b relog did not establish a fresh session at the respawn temple".into(),
            );
        }
        verify_corpse_after_relog(&mut database, clients, &custody, &original_bag, &contents, lethal_tile).await?;
        let level: i64 = sqlx::query_scalar(
            "SELECT level FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(clients.characters[0].as_slice())
        .fetch_one(&mut database)
        .await?;
        database.close().await?;
        client.session_mut().begin_replay_exchange();
        let pending = open_backpack(&mut client, &[]).await?;
        let exchange = client.session_mut().finish_replay_exchange()
            .filter(|frames| !frames.is_empty())
            .ok_or("C20b live backpack exchange missing")?;
        let mut capacity = relog_capacity_baseline(&client, level)?;
        if !pending.iter().any(|event| matches!(
            event, oteryn_dev_client::SessionEvent::InventoryCapacity(_)
        )) {
            return Err("C20b relog omitted the first capacity publication".into());
        }
        let client_session = client.session_mut();
        let (sequence, revision, payload) = client_session
            .raw_inventory_snapshot()
            .ok_or("C20b fresh admission omitted the inventory snapshot")?;
        let inventory = client_session
            .inventory()
            .ok_or("C20b fresh admission did not install inventory")?;
        if !effects(inventory) {
            return Err("C20b fresh admission did not retain the empty replacement bag".into());
        }
        let equipment_facts = |equipped: &oteryn_protocol_oteryn::item_view::EquippedItem| {
            let item = equipped.item;
            (
                equipped.slot,
                item.item_definition_ref,
                item.appearance_id,
                item.count,
                item.sub_type,
            )
        };
        if !inventory
            .equipment
            .iter()
            .map(equipment_facts)
            .eq(settled.equipment.iter().map(equipment_facts))
        {
            return Err("C20b fresh admission changed settled equipment".into());
        }
        let payload = payload.to_vec();
        let inventory = inventory.clone();
        drain_through_logout(&mut client, clients.url, &inventory, pending, Some(&mut capacity)).await?;
        capture_inventory(
            uuid_text(session.as_bytes()),
            sequence,
            revision,
            &payload,
            &inventory,
            &admission_frames,
            &exchange,
            clients.characters[0],
        )
    }

    fn relog_capacity_baseline(
        client: &oteryn_dev_client::DevClientSession,
        level: i64,
    ) -> TestResult<harness_support::CapacityAssertions> {
        use oteryn_protocol_oteryn::inventory_capacity::{
            CAPABILITY_INVENTORY_CAPACITY_V1, InventoryCapacity,
        };
        let capabilities = client.selected_capabilities();
        if !capabilities.contains(&CAPABILITY_INVENTORY_CAPACITY_V1) {
            return Err("C20b relog did not negotiate inventory capacity".into());
        }
        // Formulae revision 1205374: sorcerer capacity is 390 + 10 × level oz.
        // D1199 adds 200 oz for Newhaven. The empty Bag (2853) weighs 8 oz.
        let capacity = u64::try_from(level)?
            .checked_mul(1_000)
            .and_then(|gain| gain.checked_add(59_000))
            .ok_or("C20b relog capacity overflow")?;
        let carried = 800;
        let expected = InventoryCapacity::from_carried(capacity, carried)
            .ok_or("C20b relog capacity outside wire range")?;
        evidence(&format!("C20b relog capacity level={level} expected={expected:?}"));
        harness_support::CapacityAssertions::new(capabilities, expected, carried, 1)
    }

    async fn require_level(
        client: &mut oteryn_dev_client::DevClientSession,
        level: u32,
    ) -> TestResult {
        use oteryn_protocol_oteryn::{CommandStatus, cyclopedia_character as stats};
        let stats_reply = client
            .session_mut()
            .gated_command(
                stats::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
                stats::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
                &[stats::CharacterTab::GeneralStats as u8, 0, 0, 1],
            )
            .await?;
        evidence(&format!("C20b general stats result={stats_reply:?}"));
        if stats_reply.status != CommandStatus::Accepted
            || stats_reply.payload.get(9..13) != Some(level.to_le_bytes().as_slice())
        {
            return Err(format!(
                "C20b expected level {level}: status={:?} level_bytes={:?}",
                stats_reply.status,
                stats_reply.payload.get(9..13)
            )
            .into());
        }
        Ok(())
    }

    async fn protected_death(
        mut client: oteryn_dev_client::DevClientSession,
        clients: &SeamClients<'_>,
        world: &BundleWorld,
        spawns: &oteryn_world_bundle::spawn::Table,
        npcs: &oteryn_world_bundle::npc::Table,
        temple: ActorPosition,
    ) -> TestResult<(oteryn_dev_client::DevClientSession, Encounter)> {
        use oteryn_protocol_oteryn::item_view as items;

        let seller = npcs.npcs.iter().find(|npc| npc.key == "oteryn:npc.eremo")
            .and_then(|npc| npc.placements.first())
            .ok_or("C20b authored Eremo placement missing")?;
        let adjacent = [(0, -1), (1, 0), (0, 1), (-1, 0)]
            .into_iter()
            .filter_map(|(dx, dy)| Some(TilePos {
                x: seller.x.checked_add_signed(dx)?,
                y: seller.y.checked_add_signed(dy)?,
                floor: seller.floor,
            }))
            .find(|at| world.enterable(*at))
            .ok_or("C20b Eremo has no walkable adjacent tile")?;
        client = relocate_setup(client, clients, adjacent, 0xd8, "eremo").await?;
        let npc = {
            let actors = client.world_entities().ok_or("C20b Eremo visibility missing")?;
            let mut matches = actors.iter().filter(|actor| {
                actor.kind == oteryn_dev_client::EntityKind::Npc
                    && actor.display_name.is_some_and(|name| name.as_str() == Ok("Eremo"))
            });
            let npc = matches.next().ok_or("C20b exact Eremo actor missing")?.entity;
            if matches.next().is_some() {
                return Err("C20b Eremo actor is ambiguous".into());
            }
            harness_support::exact_visible_actor(actors.iter(), npc, "Eremo")?;
            npc
        };

        let index = provisioning::item_index()?;
        let amulet = provisioning::item_reference(&index, 3057)?;
        let mut database = sqlx::PgConnection::connect(clients.url).await?;
        assert_purchase_balance(&mut database, clients, &client, [50, 0, 5]).await?;
        let actor = harness_support::exact_visible_actor(
            client.world_entities().ok_or("C20b Eremo visibility missing before greeting")?.iter(),
            npc,
            "Eremo",
        )?;
        let speaker = tile(client.world_spatial().actor_position)?;
        let target = tile(actor.position)?;
        if speaker != adjacent || actor.kind != oteryn_dev_client::EntityKind::Npc
            || speaker.floor != target.floor
            || u32::from(speaker.x.abs_diff(target.x).max(speaker.y.abs_diff(target.y)))
                > oteryn_protocol_oteryn::npc_service::TALK_RANGE_TILES
        {
            return Err(format!("C20b exact Eremo {npc:?} outside greeting geometry: speaker={speaker:?} target={target:?}").into());
        }
        evidence(&format!("C20b greeting target={npc:?} speaker={speaker:?} target_tile={target:?}"));
        death_custody::buy_amulet(&mut client, npc, amulet).await?;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        let source = loop {
            let inventory = client.inventory().ok_or("C20b purchase inventory absent")?;
            let mut amulets = inventory.entries.iter().filter(|item| item.item_definition_ref == amulet);
            if let Some(item) = amulets.next() {
                if item.count.get() != 1 || amulets.next().is_some() {
                    return Err("C20b purchase did not deliver exactly one amulet".into());
                }
                break item.handle;
            }
            if tokio::time::Instant::now() >= deadline {
                return Err("C20b purchased Amulet of Loss never arrived".into());
            }
            client.service_liveness(Duration::from_millis(50)).await?;
        };
        assert_purchase_balance(&mut database, clients, &client, [50, 0, 0]).await?;
        use oteryn_dev_client::client_runtime::inventory as inventory_action;
        let equip = inventory_action::send(
            client.session_mut(),
            inventory_action::MoveRequest {
                source,
                destination: items::ItemMoveDestination::Equipment(items::EquipmentSlot::Necklace),
                count: None,
            },
        )
        .await?;
        if equip != Some(inventory_action::MoveResponse {
            outcome: items::ItemMoveOutcome::Moved,
            detail: None,
        }) {
            return Err(format!("C20b Amulet of Loss equip refused: {equip:?}").into());
        }
        let equipped_once = |inventory: &oteryn_dev_client::CharacterInventory| {
            matches!(inventory.equipment.as_slice(), [entry]
                if entry.slot == items::EquipmentSlot::Necklace
                    && entry.item.item_definition_ref == amulet
                    && entry.item.count.get() == 1)
        };
        let mut expected = death_custody::wait_inventory(
            &mut client,
            equipped_once,
            "C20b necklace slot did not receive the purchased Amulet of Loss",
        ).await?;
        let equipped_custody = death_custody::custody(&expected);
        client = relocate_setup(client, clients, tile(temple)?, 0xd9, "encounter-temple").await?;
        if client.inventory().is_none_or(|inventory| death_custody::custody(inventory) != equipped_custody) {
            return Err("C20b equipped custody changed on encounter admission".into());
        }
        expected.equipment.retain(|item| item.slot != items::EquipmentSlot::Necklace);
        let expected = death_custody::custody(&expected);
        let effects = |inventory: &oteryn_dev_client::CharacterInventory| {
            death_custody::custody(inventory) == expected
        };
        assert_purchase_balance(&mut database, clients, &client, [50, 0, 0]).await?;
        let protected_bag = current_bag(&mut database, clients).await?;
        let protected_contents = bag_contents(&mut database, &protected_bag).await?;
        let amulet_instance: String = sqlx::query_scalar(
            "SELECT s.item_instance_id::text FROM game_character_equipment_slots s
             JOIN game_item_instances i USING (item_instance_id)
             WHERE s.character_id = encode($1, 'hex')::uuid AND s.slot = 7
                AND i.definition_production_key = 'oteryn:item.tibia.i3057'
                AND i.lifecycle = 1 AND i.quantity = 1",
        )
        .bind(clients.characters[0].as_slice())
        .fetch_one(&mut database)
        .await?;
        let (encounter, lethal_tile) = observe_death(&mut client, clients, world, spawns, temple, None, effects).await?;
        let settled = client.inventory().ok_or("C20b protected respawn inventory missing")?.clone();
        let pending = open_backpack(&mut client, &settled.entries).await?;
        let previous = client.join_snapshot().game_session_id;
        drain_through_logout(&mut client, clients.url, &settled, pending, None).await?;
        drop(client);
        let mut fresh = connect_character(clients, 0xcd, 0).await?;
        if fresh.join_snapshot().game_session_id == previous
            || fresh.world_spatial().actor_position != temple
            || !fresh.inventory().is_some_and(&effects)
        {
            return Err("C20b protected relog did not preserve custody after amulet consumption".into());
        }
        let burned: Vec<String> = sqlx::query_scalar(
            "SELECT r.item_instance_id::text FROM game_player_death_item_records r
             JOIN game_item_instances i USING (item_instance_id)
             JOIN game_character_death_receipts d USING (death_occurrence_id)
             WHERE r.character_id=encode($2, 'hex')::uuid AND d.death_spatial_position=$3
               AND r.death_occurrence_id = (
                SELECT death_occurrence_id FROM game_player_death_item_records
                WHERE item_instance_id = $1::uuid AND operation = 2 AND source_slot = 7
             ) AND r.operation = 2 AND r.destination_corpse_id IS NULL
                AND i.lifecycle = 2 AND i.quantity = 0
                AND NOT EXISTS (
                    SELECT 1 FROM game_player_death_item_records sibling
                    WHERE sibling.death_occurrence_id = r.death_occurrence_id
                       AND sibling.item_instance_id <> r.item_instance_id
                )
             LIMIT 2",
        )
        .bind(&amulet_instance)
        .bind(clients.characters[0].as_slice())
        .bind(death_address(lethal_tile).as_slice())
        .fetch_all(&mut database)
        .await?;
        if burned.as_slice() != [amulet_instance.as_str()] {
            return Err("C20b protected death did not durably burn only the exact worn amulet".into());
        }
        if current_bag(&mut database, clients).await? != protected_bag
            || bag_contents(&mut database, &protected_bag).await? != protected_contents
        {
            return Err("C20b protected death changed durable backpack identity or contents".into());
        }
        assert_purchase_balance(&mut database, clients, &fresh, [50, 0, 0]).await?;
        database.close().await?;
        let entries = fresh.inventory().ok_or("C20b protected relog inventory missing")?.entries.clone();
        open_backpack(&mut fresh, &entries).await?;
        evidence(&format!("C20b protected death consumed the equipped amulet and retained {expected:?}"));
        Ok((fresh, encounter))
    }

    async fn relocate_setup(
        mut client: oteryn_dev_client::DevClientSession,
        clients: &SeamClients<'_>,
        at: TilePos,
        tag: u8,
        purpose: &str,
    ) -> TestResult<oteryn_dev_client::DevClientSession> {
        let previous = client.join_snapshot().game_session_id;
        harness_support::asserted_logout(&mut client, clients.url).await?;
        drop(client);
        client_row_c16c::place_released_character(clients, 0, at, "C20b", purpose).await?;
        let fresh = connect_character(clients, tag, 0).await?;
        if fresh.join_snapshot().game_session_id == previous
            || tile(fresh.world_spatial().actor_position)? != at
        {
            return Err(format!("C20b fresh admission did not restore the {purpose} placement").into());
        }
        Ok(fresh)
    }

    #[derive(Clone, Copy)]
    struct Encounter {
        site: TilePos,
        return_start: TilePos,
        return_step: StepDirection,
        attacker: oteryn_dev_client::EntityRef,
    }

    async fn observe_death(
        client: &mut oteryn_dev_client::DevClientSession,
        clients: &SeamClients<'_>,
        world: &BundleWorld,
        spawns: &oteryn_world_bundle::spawn::Table,
        temple: ActorPosition,
        previous: Option<Encounter>,
        effects: impl Fn(&oteryn_dev_client::CharacterInventory) -> bool,
    ) -> TestResult<(Encounter, ActorPosition)> {
        let vitals = client
            .actor_vitals()
            .ok_or("C20b encounter vitals missing")?;
        let health = vitals.health;
        let combat_max_health = vitals.max_health;
        client.take_events();
        let encounter = if let Some(previous) = previous {
            return_to_attacker(client, world, previous).await?;
            previous
        } else {
            let site = approach_encounter(client, world, spawns).await?;
            if client.actor_vitals().is_none_or(|vitals| vitals.health != health) {
                return Err("C20b health changed before the isolated creature spawned".into());
            }
            client.take_events();
            let attacker = parse_spawned_entity(
                &request_spawn(
                    uuid_text(client.join_snapshot().game_session_id.as_bytes()),
                    "oteryn:creature.cyclops".to_owned(),
                ).await?,
            )?;
            evidence(&format!("FIXTURE_PLACEMENT row=C20b creature=oteryn:creature.cyclops actor={attacker:?} adjacent_to={site:?}"));
            let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
            let occupied = loop {
                if let Some(entities) = client.world_entities()
                    && entities.get(&attacker).is_some()
                {
                    let creature = harness_support::exact_visible_actor(entities.iter(), attacker, "Cyclops")?;
                    break tile(creature.position)?;
                }
                if tokio::time::Instant::now() >= deadline {
                    return Err("C20b staged Cyclops did not enter the wire projection".into());
                }
                client.service_liveness(Duration::from_millis(50)).await?;
            };
            let respawn = tile(temple)?;
            let (return_start, return_step) = encounter_ingress(world, site)
                .filter(|&(candidate, _)| {
                    candidate != occupied
                        && route_avoiding(world, respawn, |at| at == candidate, |at| at != site).is_some()
                })
                .max_by_key(|(candidate, _)| candidate.x.abs_diff(occupied.x).max(candidate.y.abs_diff(occupied.y)))
                .ok_or("C20b original encounter has no free return step")?;
            evidence(&format!(
                "C20b return precondition tile={return_start:?} exact_target={site:?} attacker_tile={occupied:?}"
            ));
            Encounter { site, return_start, return_step, attacker }
        };
        let lethal_tile = client.world_spatial().actor_position;
        if lethal_tile == temple {
            return Err("C20b lethal encounter coincides with temple".into());
        }
        let attacker = encounter.attacker;
        let mut visible_attacker = false;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(180);
        verdict::Harness::global().bounded_wait(deadline, "C20b lethal encounter");
        let mut last_health = health;
        let entities = client.world_entities().ok_or("C20b own entity projection missing")?;
        let target = entities.iter()
            .find(|entry| &entry.entity.identity == entities.own_identity())
            .ok_or("C20b own entity missing")?.entity;
        let mut health_losses = Vec::new();
        let mut hits = Vec::new();
        let mut replacement_seen = false;
        let mut map_replaced = false;
        loop {
            client.service_liveness(Duration::from_millis(100)).await?;
            if let Some(entities) = client.world_entities()
                && entities.get(&attacker).is_some()
            {
                harness_support::exact_visible_actor(entities.iter(), attacker, "Cyclops")?;
                visible_attacker = true;
            }
            for event in client.take_events() {
                match event {
                    oteryn_dev_client::SessionEvent::WorldSpatial(delta)
                        if delta.value.actor_position != lethal_tile && delta.value.actor_position != temple =>
                    {
                        return Err("C20b actor moved away from the witnessed encounter tile".into());
                    }
                    oteryn_dev_client::SessionEvent::ActorVitals(delta) => {
                        if delta.value.health != last_health || !health_losses.is_empty() {
                            evidence(&format!(
                                "C20b vitals sequence={} revision={} health={} max_health={}",
                                delta.server_sequence,
                                delta.new_revision,
                                delta.value.health,
                                delta.value.max_health
                            ));
                        }
                        if last_health != 0 {
                            if delta.value.max_health != combat_max_health {
                                return Err(format!("C20b respawn vitals arrived before a published zero-HP death at sequence {}",
                                    delta.server_sequence).into());
                            }
                            let current = delta.value.health;
                            if current.saturating_sub(last_health) > 1 {
                                return Err(format!("C20b unexpected healing at sequence {}: {last_health} -> {current}",
                                    delta.server_sequence).into());
                            }
                            if current < last_health {
                                health_losses.push((delta.server_sequence, last_health - current));
                            }
                            last_health = current;
                        }
                    }
                    oteryn_dev_client::SessionEvent::AnalyserAttributedFacts(delta) => {
                        use oteryn_protocol_oteryn::analyser::{AnalyserDamageSource, AnalyserFact};
                        for fact in delta.value {
                            match fact.fact {
                                AnalyserFact::DamageInput {
                                    value,
                                    element: oteryn_protocol_oteryn::damage_element::DamageElement::Physical,
                                    source,
                                }
                                    if fact.attacker == Some(attacker)
                                        && matches!(source, AnalyserDamageSource::Creature(_)) =>
                                {
                                    hits.push((delta.server_sequence, value.get()));
                                    evidence(&format!(
                                        "C20b damage sequence={} attacker={attacker:?} value={value} element=Physical",
                                        delta.server_sequence
                                    ));
                                }
                                AnalyserFact::DamageInput { .. } | AnalyserFact::Dropped(_) => {
                                    return Err(format!("C20b unexpected damage attribution: {fact:?}").into());
                                }
                                _ => {}
                            }
                        }
                    }
                    oteryn_dev_client::SessionEvent::GatedSnapshotReplaced(delta)
                        if delta.value.domain_id == oteryn_protocol_oteryn::world_map::STATE_DOMAIN_WORLD_MAP_VIEW =>
                    {
                        use oteryn_protocol_oteryn::world_map;
                        let map = world_map::decode_world_map_snapshot(&delta.value.payload)
                            .map_err(|error| format!("C20b map replacement: {error:?}"))?;
                        if map_replaced
                            || delta.value.snapshot_type != world_map::SNAPSHOT_TYPE_WORLD_MAP_VIEW_SNAPSHOT_V1
                            || map.header.origin != temple
                        {
                            return Err("C20b unexpected temple map replacement".into());
                        }
                        map_replaced = true;
                        evidence(&format!("C20b temple map replacement sequence={}", delta.server_sequence));
                    }
                    oteryn_dev_client::SessionEvent::Inventory(delta) => {
                        if replacement_seen || !effects(&delta.value) {
                            return Err(format!(
                                "C20b unexpected death inventory delta: {delta:?}"
                            )
                            .into());
                        }
                        replacement_seen = true;
                        evidence(&format!(
                            "C20b inventory sequence={} revision={} backpack={:?} entries={}",
                            delta.server_sequence,
                            delta.new_revision,
                            delta.value.main_backpack,
                            delta.value.entries.len()
                        ));
                    }
                    _ => {}
                }
            }
            if last_health == 0
                && visible_attacker
                && hits.len() == health_losses.len()
                && respawn_publications_complete(replacement_seen, map_replaced)
                && client.world_spatial().actor_position == temple
                && client
                    .actor_vitals()
                    .is_some_and(|v| v.health > 0 && v.health == v.max_health)
                && client.inventory().is_some_and(&effects)
            {
                if hits.is_empty() {
                    return Err("C20b has no attributed damage".into());
                }
                let records = health_losses.iter().map(|&(server_sequence, loss)| {
                    harness_support::ServerDamageEvidence {
                        key: harness_support::DamageKey { target, command_id: None, server_sequence },
                        value: harness_support::DamageValue::Hit(u64::from(loss)),
                    }
                }).collect::<Vec<_>>();
                for ((_, amount), (server_sequence, _)) in hits.into_iter().zip(health_losses) {
                    harness_support::server_damage_oracle(
                        harness_support::DamageKey { target, command_id: None, server_sequence },
                        harness_support::DamageValue::Hit(u64::from(amount)),
                        &records,
                    )?;
                }
                break;
            }
            if tokio::time::Instant::now() >= deadline {
                match tokio::time::timeout(Duration::from_secs(5), report_durable_death(clients))
                    .await
                {
                    Ok(Ok(())) => {}
                    Ok(Err(error)) => evidence(&format!("C20b death diagnostic failed: {error}")),
                    Err(_) => evidence("C20b death diagnostic timed out"),
                }
                return Err(format!(
                    "C20b death outcome missing: last_combat_health={last_health} hits={hits:?} health_losses={health_losses:?} position={:?} inventory={:?}",
                    client.world_spatial().actor_position,
                    client.inventory()
                )
                .into());
            }
        }

        Ok((encounter, lethal_tile))
    }

    async fn return_to_attacker(
        client: &mut oteryn_dev_client::DevClientSession,
        world: &BundleWorld,
        previous: Encounter,
    ) -> TestResult {
        if tile(client.world_spatial().actor_position)? != previous.return_start
            || destination(world, previous.return_start, previous.return_step) != Some(previous.site)
        {
            return Err("C20b return step does not lead to the exact original encounter tile".into());
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
        loop {
            let entities = client.world_entities().ok_or("C20b encounter entity projection missing")?;
            let attacker = harness_support::exact_visible_actor(entities.iter(), previous.attacker, "Cyclops")?;
            if tile(attacker.position)? != previous.site {
                break;
            }
            if tokio::time::Instant::now() >= deadline {
                return Err("C20b original encounter tile remains occupied by the bound Cyclops".into());
            }
            client.service_liveness(Duration::from_millis(100)).await?;
        }
        encounter_step(client, world, previous.return_step).await?;
        if tile(client.world_spatial().actor_position)? != previous.site {
            return Err("C20b return did not reach the exact original encounter tile".into());
        }
        evidence(&format!(
            "C20b returned to Cyclops {:?} on exact original tile {:?}", previous.attacker, previous.site
        ));
        Ok(())
    }

    async fn approach_encounter(
        client: &mut oteryn_dev_client::DevClientSession,
        world: &BundleWorld,
        spawns: &oteryn_world_bundle::spawn::Table,
    ) -> TestResult<TilePos> {
        let start = tile(client.world_spatial().actor_position)?;
        let outside_protection = |at: TilePos| {
            world.base().tile(at.x, at.y, at.floor).is_some_and(|tile| !tile.protection_zone())
        };
        let near = |a: TilePos, b: TilePos| {
            a.floor == b.floor && a.x.abs_diff(b.x).max(a.y.abs_diff(b.y)) <= 18
        };
        let path = route(world, start, |at| {
            at != start
                && outside_protection(at)
                && !spawns.sources.iter().any(|source| {
                    source.points.iter().any(|point| {
                        near(at, TilePos { x: point.x, y: point.y, floor: source.floor })
                    })
                })
                && encounter_ingress(world, at)
                    .filter(|&(ingress, _)| {
                        route_avoiding(world, start, |tile| tile == ingress, |tile| tile != at)
                            .is_some()
                    })
                    .take(2)
                    .count() == 2
        }).ok_or("C20b no isolated walkable encounter tile")?;
        for direction in path {
            encounter_step(client, world, direction).await?;
        }
        let site = tile(client.world_spatial().actor_position)?;
        if client.world_entities().is_none_or(|entities| {
            entities.iter().any(|actor| actor.kind == oteryn_dev_client::EntityKind::Creature)
        }) {
            return Err("C20b encounter site already has a visible creature".into());
        }
        evidence(&format!("FIXTURE_PLACEMENT row=C20b purpose=single-melee-attacker tile={site:?}"));
        Ok(site)
    }

    fn encounter_ingress(world: &BundleWorld, site: TilePos) -> impl Iterator<Item = (TilePos, StepDirection)> + '_ {
        [
            (0, 1, StepDirection::North),
            (-1, 0, StepDirection::East),
            (0, -1, StepDirection::South),
            (1, 0, StepDirection::West),
        ]
        .into_iter()
        .filter_map(move |(dx, dy, direction)| {
            let ingress = TilePos {
                x: site.x.checked_add_signed(dx)?,
                y: site.y.checked_add_signed(dy)?,
                floor: site.floor,
            };
            (world.enterable(ingress) && destination(world, ingress, direction) == Some(site))
                .then_some((ingress, direction))
        })
    }

    async fn encounter_step(
        client: &mut oteryn_dev_client::DevClientSession,
        world: &BundleWorld,
        direction: StepDirection,
    ) -> TestResult {
        let from = tile(client.world_spatial().actor_position)?;
        let expected = destination(world, from, direction).ok_or("C20b invalid route step")?;
        harness_support::route_step(client, direction, expected).await
    }

    fn fresh_publication(command_boundary: u64, publication: u64) -> bool {
        publication > command_boundary
    }

    #[test]
    fn c20b_rejects_cached_root_and_requires_respawn_map() {
        assert!(!fresh_publication(44, 44));
        assert!(!fresh_publication(44, 43));
        assert!(fresh_publication(44, 45));
        assert!(!respawn_publications_complete(true, false));
        assert!(!respawn_publications_complete(false, true));
        assert!(respawn_publications_complete(true, true));
    }

    fn respawn_publications_complete(inventory: bool, temple_map: bool) -> bool {
        inventory && temple_map
    }

    async fn open_backpack(
        client: &mut oteryn_dev_client::DevClientSession,
        entries: &[oteryn_protocol_oteryn::item_view::ItemEntry],
    ) -> TestResult<Vec<oteryn_dev_client::SessionEvent>> {
        use oteryn_protocol_oteryn::container_tree::{ContainerViewIntent, ContainerViewOutcome};
        let handle = client
            .inventory()
            .and_then(|inventory| inventory.main_backpack)
            .ok_or("C20b replacement bag missing")?
            .handle;
        let outcome = client
            .session_mut()
            .container_view(ContainerViewIntent::Open {
                handle,
                replace_view: None,
            })
            .await?;
        if outcome != Some(ContainerViewOutcome::Opened) {
            return Err(format!("C20b replacement bag open refused: {outcome:?}").into());
        }
        let boundary = client.last_server_sequence();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        let mut pending = Vec::new();
        loop {
            pending.extend(client.take_events());
            let publication = pending.iter().enumerate().find_map(|(offset, event)| {
                let oteryn_dev_client::SessionEvent::ContainerViews(delta) = event else { return None };
                fresh_publication(boundary, delta.server_sequence).then_some((offset, &delta.value))
            });
            if let Some((offset, views)) = publication {
                let [view] = views.views.as_slice() else {
                    return Err("C20b backpack publication did not contain one root".into());
                };
                if view.container_handle != handle || view.parent_handle.is_some()
                    || view.browse.is_some() || view.entries != entries
                {
                    return Err(format!("C20b backpack publication differs from the expected root: {view:?}").into());
                }
                pending.remove(offset);
                return Ok(pending);
            }
            if tokio::time::Instant::now() >= deadline {
                return Err("C20b replacement root container view missing".into());
            }
            client.service_liveness(Duration::from_millis(50)).await?;
        }
    }

    async fn drain_through_logout(
        client: &mut oteryn_dev_client::DevClientSession,
        url: &str,
        settled: &oteryn_dev_client::CharacterInventory,
        mut pending: Vec<oteryn_dev_client::SessionEvent>,
        mut capacity: Option<&mut harness_support::CapacityAssertions>,
    ) -> TestResult {
        use oteryn_dev_client::SessionEvent;

        let mut check_frames = |client: &mut oteryn_dev_client::DevClientSession| -> TestResult {
            pending.extend(client.take_events());
            for event in pending.drain(..) {
                match event {
                    SessionEvent::Inventory(_)
                    | SessionEvent::ContainerViews(_)
                    | SessionEvent::OpenContainer(_)
                    | SessionEvent::AchievementEarned(_)
                    | SessionEvent::GatedSnapshotReplaced(_)
                    | SessionEvent::ActivityScope(_) => {
                        return Err(format!("C20b unexpected post-respawn event: {event:?}").into());
                    }
                    SessionEvent::InventoryCapacity(delta) => {
                        if let Some(assertions) = &mut capacity {
                            assertions.observe_capacity(delta.value, delta.server_sequence, &mut None)?;
                        }
                    }
                    _ => {}
                }
            }
            let duplicates = client.session_mut().take_duplicate_outcomes();
            if !duplicates.is_empty() {
                return Err(format!("C20b late command results: {duplicates:?}").into());
            }
            if client.inventory() != Some(settled) {
                return Err("C20b post-respawn inventory changed".into());
            }
            Ok(())
        };

        let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
        loop {
            check_frames(client)?;
            if client
                .session_mut()
                .combat_state()
                .is_some_and(|state| !state.in_fight)
            {
                break;
            }
            if tokio::time::Instant::now() >= deadline {
                return Err("C20b combat lock did not clear after temple respawn".into());
            }
            client.service_liveness(Duration::from_millis(100)).await?;
        }
        harness_support::asserted_logout(client, url).await?;
        check_frames(client)?;
        Ok(())
    }

    async fn assert_purchase_balance(
        database: &mut sqlx::PgConnection,
        clients: &SeamClients<'_>,
        client: &oteryn_dev_client::DevClientSession,
        expected: [i64; 3],
    ) -> TestResult {
        let bag = current_bag(database, clients).await?;
        let durable = bag_contents(database, &bag).await?;
        let wire = client.inventory().ok_or("C20b balance inventory missing")?;
        let index = provisioning::item_index()?;
        for (id, count) in [3031, 3035, 3043].into_iter().zip(expected) {
            let reference = provisioning::item_reference(&index, id)?;
            let key = format!("oteryn:item.tibia.i{id}");
            let wire_count: i64 = wire.entries.iter()
                .filter(|entry| entry.item_definition_ref == reference)
                .map(|entry| i64::from(entry.count.get()))
                .sum();
            let stored_count: i64 = durable.iter()
                .filter(|entry| entry.3 == key)
                .map(|entry| entry.5)
                .sum();
            if wire_count != count || stored_count != count {
                return Err(format!(
                    "C20b balance item={id} expected={count} wire={wire_count} postgres={stored_count}"
                ).into());
            }
        }
        evidence(&format!(
            "C20b purchase balance session={:?} wire_and_postgres={expected:?}",
            client.join_snapshot().game_session_id
        ));
        Ok(())
    }

    async fn current_bag(database: &mut sqlx::PgConnection, clients: &SeamClients<'_>) -> TestResult<String> {
        Ok(sqlx::query_scalar(
            "SELECT item_instance_id::text FROM game_item_container_slots
             WHERE character_id = encode($1, 'hex')::uuid",
        ).bind(clients.characters[0].as_slice()).fetch_one(database).await?)
    }

    type BagContent = (String, String, String, String, String, i64, i32, bool, i32);

    async fn bag_contents(
        database: &mut sqlx::PgConnection,
        bag: &str,
    ) -> TestResult<Vec<BagContent>> {
        use crate::durability::item_loop_move::{ITEM_LOOP_DEPTH_MAX, ITEM_LOOP_TREE_ITEMS_MAX};

        let entries: Vec<BagContent> = sqlx::query_as(
            "SELECT i.item_instance_id::text, t.parent_item_instance_id::text,
                    t.placement_ordinal::text, i.definition_production_key,
                    i.definition_revision_ref, i.quantity, t.depth,
                    t.cyclic OR i.lifecycle <> 1 OR t.world_id IS DISTINCT FROM i.world_id,
                    COALESCE(f.fluid_subtype, 0)::integer
             FROM game_item_loop_subtree_edges($1::uuid) t
             JOIN game_item_instances i USING (item_instance_id)
             LEFT JOIN game_item_fluid_states f USING (item_instance_id)
             WHERE t.depth > 0
             ORDER BY t.parent_item_instance_id, t.placement_ordinal, t.item_instance_id",
        )
        .bind(bag)
        .fetch_all(database)
        .await?;
        let mut instances = std::collections::BTreeSet::new();
        if entries.len() as i64 > ITEM_LOOP_TREE_ITEMS_MAX
            || entries.iter().any(|entry| {
                entry.7 || entry.6 > ITEM_LOOP_DEPTH_MAX || !instances.insert(&entry.0)
            })
        {
            return Err("C20b backpack has an invalid or oversized custody tree".into());
        }
        Ok(entries)
    }

    #[derive(Debug, PartialEq, Eq)]
    struct CorpseCustody {
        corpse: String,
        replacement: String,
    }

    async fn verify_live_corpse(
        database: &mut sqlx::PgConnection,
        clients: &SeamClients<'_>,
        bag: &str,
        expected: &[BagContent],
        lethal_tile: ActorPosition,
    ) -> TestResult<CorpseCustody> {
        let records: Vec<(String, String)> = sqlx::query_as(
            "SELECT r.destination_corpse_id::text, r.replacement_bag_id::text
             FROM game_player_death_item_records r
             JOIN game_item_corpse_container_entries c
               ON c.item_instance_id = r.item_instance_id
              AND c.parent_item_instance_id = r.destination_corpse_id
              AND c.placement_ordinal = r.destination_ordinal
             JOIN game_item_ground_locations g ON g.item_instance_id = c.parent_item_instance_id
             JOIN game_character_death_receipts d USING (death_occurrence_id)
             JOIN game_item_container_slots s ON s.character_id = r.character_id
                AND s.item_instance_id = r.replacement_bag_id
             WHERE r.character_id = encode($1, 'hex')::uuid
               AND r.world_id = encode($2, 'hex')::uuid
               AND r.channel_id = encode($3, 'hex')::uuid
               AND g.world_id = r.world_id AND g.channel_id = r.channel_id
               AND g.spatial_position = d.death_spatial_position
               AND d.death_spatial_position = $5
               AND r.item_instance_id = $4::uuid AND r.source_slot = 9 AND r.operation = 1
             LIMIT 2",
        )
        .bind(clients.characters[0].as_slice())
        .bind(clients.world.as_slice())
        .bind(clients.channel.as_slice())
        .bind(bag)
        .bind(death_address(lethal_tile).as_slice())
        .fetch_all(&mut *database)
        .await?;
        let [(corpse, replacement)] = records.as_slice() else {
            return Err("C20b exact live corpse and replacement bag custody missing".into());
        };
        let children: Vec<String> = sqlx::query_scalar(
            "SELECT item_instance_id::text FROM game_item_corpse_container_entries
             WHERE parent_item_instance_id = $1::uuid ORDER BY placement_ordinal LIMIT 2",
        )
        .bind(corpse)
        .fetch_all(&mut *database)
        .await?;
        if children.as_slice() != [bag] {
            return Err(format!("C20b corpse contained unexpected direct children: {children:?}").into());
        }
        let actual = bag_contents(database, bag).await?;
        if actual != expected {
            return Err(format!("C20b nested corpse custody differs: {actual:?} != {expected:?}").into());
        }
        evidence(&format!(
            "C20b durable corpse={corpse} original_bag={bag} replacement_bag={replacement} contents={actual:?}"
        ));
        Ok(CorpseCustody { corpse: corpse.clone(), replacement: replacement.clone() })
    }

    fn death_address(position: ActorPosition) -> [u8; 10] {
        let mut address = [0; 10];
        address[..4].copy_from_slice(&position.x.to_be_bytes());
        address[4..8].copy_from_slice(&position.y.to_be_bytes());
        address[8..].copy_from_slice(&position.floor.to_be_bytes());
        address
    }

    fn require_same_entries<T: PartialEq + std::fmt::Debug>(wire: &[T], durable: &[T]) -> TestResult {
        if wire != durable {
            return Err(format!("C20b wire and durable backpack entries disagree: wire={wire:?} durable={durable:?}").into());
        }
        Ok(())
    }

    #[test]
    fn c20b_rejects_equal_count_wrong_contents_and_wrong_tile() {
        assert!(require_same_entries(&[(42, 1, 0)], &[(43, 1, 0)]).is_err());
        assert!(require_same_entries(&[(42, 1, 0), (43, 1, 0)], &[(43, 1, 0), (42, 1, 0)]).is_err());
        let actual = ActorPosition { x: 100, y: 200, floor: 7 };
        let incorrect = ActorPosition { x: 101, ..actual };
        assert_ne!(death_address(actual), death_address(incorrect));
    }

    async fn observe_corpse_on_wire(
        database: &mut sqlx::PgConnection,
        clients: &SeamClients<'_>,
        corpse: &str,
        lethal_tile: ActorPosition,
        observer_tile: TilePos,
        original_reference: std::num::NonZeroU32,
    ) -> TestResult {
        use oteryn_protocol_oteryn::world_map::MapOrigin;
        let key: String = sqlx::query_scalar(
            "SELECT definition_production_key FROM game_item_instances WHERE item_instance_id=$1::uuid",
        ).bind(corpse).fetch_one(database).await?;
        // Crystal 201189f8 data/items/items.xml:13237 identifies native Dead Human.
        const CORPSE_APPEARANCE: u16 = 4240;
        if key != "oteryn:item.tibia.i4240" {
            return Err(format!("C20b corpse {corpse} has definition {key}, expected Dead Human 4240").into());
        }
        // Ensure the observer has a saved position before assigning its observation placement.
        let mut observer = connect_character(clients, 0xdb, 1).await?;
        harness_support::asserted_logout(&mut observer, clients.url).await?;
        drop(observer);
        client_row_c16c::place_released_character(clients, 1, observer_tile, "C20b", "corpse observation").await?;
        let mut observer = connect_character(clients, 0xdc, 1).await?;
        if tile(observer.world_spatial().actor_position)? != observer_tile {
            return Err("C20b observer did not enter its assigned observation tile".into());
        }
        // The idle reader applies complete frames and retains their events, including
        // map replacements. Require a quiet interval before resolving the target.
        let drain_started_sequence = observer.last_server_sequence();
        let drain_deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        let boundary = loop {
            let before = observer.last_server_sequence();
            observer.service_liveness(Duration::from_millis(100)).await?;
            let applied = observer.last_server_sequence();
            if applied == before {
                break applied;
            }
            if tokio::time::Instant::now() >= drain_deadline {
                return Err(format!("C20b pre-USE frame drain did not settle through sequence {applied}").into());
            }
        };
        let map_revision = observer.session_mut()
            .gated_snapshot(oteryn_protocol_oteryn::world_map::STATE_DOMAIN_WORLD_MAP_VIEW)
            .ok_or("C20b observer map revision missing")?.revision;
        let map = observer.session_mut().world_map_snapshot().ok_or("C20b observer map missing")?;
        let definition = provisioning::item_reference(&provisioning::item_index()?, u32::from(CORPSE_APPEARANCE))?;
        let mut targets = map.tiles.iter().filter(|entry| entry.position == lethal_tile)
            .flat_map(|entry| entry.items.iter().map(move |item| (entry.position, item)))
            .filter(|(_, item)| item.appearance_id == CORPSE_APPEARANCE && item.count == 1
                && item.definition == oteryn_protocol_oteryn::world_map::MapDefinition::Item(definition))
            .filter_map(|(position, item)| match item.origin {
                MapOrigin::Handle(handle) => Some((position, handle)),
                _ => None,
            });
        let (position, handle) = targets.next().ok_or("C20b corpse handle missing at lethal tile")?;
        if targets.next().is_some() {
            return Err("C20b corpse handle ambiguous at lethal tile".into());
        }
        let actor = observer.world_spatial().actor_position;
        if actor.floor != position.floor
            || actor.x.abs_diff(position.x).max(actor.y.abs_diff(position.y)) > 1
        {
            return Err(format!("C20b corpse {corpse} is out of reach: actor={actor:?} corpse={position:?}").into());
        }
        let command_id = observer.next_command_id();
        evidence(&format!(
            "C20b corpse target id={corpse} position={position:?} handle={handle} map_revision={map_revision} command_id={command_id} drain_started_sequence={drain_started_sequence} applied_sequence={boundary}"
        ));
        let used = observer.use_item(handle).await?;
        evidence(&format!(
            "C20b corpse USE id={corpse} applied_sequence={boundary} reply={used:?}"
        ));
        if used.status != oteryn_protocol_oteryn::CommandStatus::Accepted
            || used.disposition != oteryn_protocol_oteryn::world_object::UseDisposition::Committed
        {
            return Err(format!("C20b exact corpse {corpse} use refused: {used:?}").into());
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        let publication = loop {
            let mut publication = None;
            for event in observer.take_events() {
                if let oteryn_dev_client::SessionEvent::OpenContainer(delta) = event {
                    let view = delta.value;
                    if publication.is_some()
                        || !fresh_publication(boundary, delta.server_sequence)
                        || view.container_handle != Some(handle)
                        || !matches!(view.entries.as_slice(), [bag]
                            if bag.item_definition_ref == original_reference && bag.count.get() == 1)
                    {
                        return Err(format!("C20b exact corpse {corpse} opened with wrong custody: {view:?}").into());
                    }
                    publication = Some(delta.server_sequence);
                }
            }
            if let Some(sequence) = publication {
                break sequence;
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(format!("C20b exact corpse {corpse} use omitted container publication").into());
            }
            observer.service_liveness(Duration::from_millis(50)).await?;
        };
        evidence(&format!(
            "C20b opened corpse={corpse} handle={handle:?} at {lethal_tile:?} sequence={publication}"
        ));
        harness_support::asserted_logout(&mut observer, clients.url).await?;
        Ok(())
    }

    async fn verify_corpse_after_relog(
        database: &mut sqlx::PgConnection,
        clients: &SeamClients<'_>,
        custody: &CorpseCustody,
        bag: &str,
        contents: &[BagContent],
        lethal_tile: ActorPosition,
    ) -> TestResult {
        let mut db = database.begin().await?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *db)
            .await?;
        let lifecycle: i16 = sqlx::query_scalar(
            "SELECT i.lifecycle FROM game_player_death_item_records r
             JOIN game_item_container_slots s ON s.character_id = r.character_id
                AND s.item_instance_id = r.replacement_bag_id
             JOIN game_item_instances i ON i.item_instance_id = r.destination_corpse_id
             WHERE r.character_id = encode($1, 'hex')::uuid AND r.item_instance_id = $2::uuid
                AND r.destination_corpse_id = $3::uuid AND r.replacement_bag_id = $4::uuid
                AND r.source_slot = 9 AND r.operation = 1",
        )
        .bind(clients.characters[0].as_slice())
        .bind(bag)
        .bind(&custody.corpse)
        .bind(&custody.replacement)
        .fetch_one(&mut *db)
        .await?;
        match lifecycle {
            1 => {
                if &verify_live_corpse(&mut db, clients, bag, contents, lethal_tile).await? != custody {
                    return Err("C20b the exact live corpse changed across relog".into());
                }
            }
            2 => {
                // Crystal 201189f8 data/items/items.xml:13237–13252, the
                // 4240 → 4241 → 4242 chain retains the body for three 1,200 s stages.
                const HUMAN_CORPSE_RETIREMENT_MS: i64 = 3_600_000;
                let retired: Vec<(String, i64)> = sqlx::query_as(
                    "SELECT r.item_instance_id::text, r.quantity_before
                     FROM game_item_decay_retire_receipts r
                     JOIN game_item_mint_receipts m ON m.item_instance_id = r.corpse_item_instance_id
                     JOIN game_item_instances i ON i.item_instance_id = r.item_instance_id
                     WHERE r.corpse_item_instance_id = $1::uuid
                        AND r.deadline = m.materialized_at + $2 AND r.occurred_at >= r.deadline
                        AND r.cause_kind = 'CORPSE_DECAY' AND i.lifecycle = 2 AND i.quantity = 0
                     ORDER BY r.item_instance_id",
                )
                .bind(&custody.corpse)
                .bind(HUMAN_CORPSE_RETIREMENT_MS)
                .fetch_all(&mut *db)
                .await?;
                let mut expected: Vec<_> = contents.iter().map(|item| (item.0.clone(), item.5)).collect();
                expected.extend([(bag.to_owned(), 1), (custody.corpse.clone(), 1)]);
                expected.sort_unstable();
                if retired != expected {
                    return Err(format!("C20b expired corpse has incorrect retirement receipts: {retired:?}").into());
                }
                evidence(&format!("C20b verified exact corpse decay and {} retired items after relog", retired.len()));
            }
            _ => return Err(format!("C20b unexpected corpse lifecycle after relog: {lifecycle}").into()),
        }
        db.commit().await?;
        Ok(())
    }

    async fn report_durable_death(clients: &SeamClients<'_>) -> TestResult {
        let mut database = sqlx::PgConnection::connect(clients.url).await?;
        let records: Vec<(String, bool, Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT r.death_occurrence_id::text, p.death_occurrence_id IS NOT NULL, \
                    i.destination_corpse_id::text, i.replacement_bag_id::text \
             FROM game_character_death_receipts r \
             LEFT JOIN game_character_pending_respawns p USING (death_occurrence_id) \
             LEFT JOIN game_player_death_item_records i USING (death_occurrence_id) \
             WHERE r.character_id = encode($1, 'hex')::uuid \
               AND r.death_world_id = encode($2, 'hex')::uuid \
               AND r.death_channel_id = encode($3, 'hex')::uuid \
             ORDER BY r.committed_at DESC, r.death_occurrence_id, i.item_instance_id LIMIT 16",
        )
        .bind(clients.characters[0].as_slice())
        .bind(clients.world.as_slice())
        .bind(clients.channel.as_slice())
        .fetch_all(&mut database)
        .await?;
        database.close().await?;
        evidence(&format!(
            "C20b durable death (receipt, pending_respawn, corpse, replacement_bag)={records:?}"
        ));
        Ok(())
    }

    fn capture_inventory(
        session: String,
        sequence: u64,
        revision: u64,
        payload: &[u8],
        inventory: &oteryn_dev_client::CharacterInventory,
        admission_frames: &[Vec<u8>],
        exchange: &[(bool, Vec<u8>)],
        character: [u8; 16],
    ) -> TestResult {
        let directory =
            std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("C20b capture directory disappeared")?;
        let directory = std::path::Path::new(&directory);
        use oteryn_protocol_oteryn::item_view;

        let backpack = inventory
            .main_backpack
            .as_ref()
            .ok_or("C20b backpack missing")?;
        let expected = format!(
            concat!(
                "session={}\nsequence={}\nrevision={}\ndomain={}\nbytes={}\n",
                "character={}\nbackpack={}\nentries={}\nequipment={}\n",
            ),
            session,
            sequence,
            revision,
            item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
            payload.len(),
            uuid_text(&character),
            backpack.item_definition_ref,
            inventory.entries.len(),
            inventory.equipment.len()
        );
        let admission = serde_json::to_vec(admission_frames)?;
        let exchange = serde_json::to_vec(exchange)?;
        use sha2::{Digest, Sha256};
        let mut hashes = Vec::new();
        for (name, bytes) in [
            ("c20b-admission.json", admission.as_slice()),
            ("c20b-exchange.json", exchange.as_slice()),
            ("c20b-inventory.bin", payload),
            ("c20b-expected.txt", expected.as_bytes()),
        ] {
            let path = directory.join(name);
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)?;
            std::io::Write::write_all(&mut file, bytes)?;
            let sha256: String = Sha256::digest(bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            hashes.push(format!("{name}={sha256}"));
        }
        evidence(&format!(
            "C20b inventory capture session={session} sequence={sequence} revision={revision} domain={} bytes={} {}",
            item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
            payload.len(),
            hashes.join(" ")
        ));
        Ok(())
    }
}

pub(super) async fn run_packet(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    npcs: &oteryn_world_bundle::npc::Table,
) {
    if std::env::var_os("E2E_ALL_CAPTURE_DIR").is_none() {
        evidence(
            "SEAM_EVIDENCE e2e_all scenario=C20b.client status=FAIL seconds=0.000 evidence=capture-directory-required",
        );
        return;
    }
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(
        Duration::from_secs(480),
        journey::run_and_capture(clients, world, spawns, npcs),
    )
    .await
    .map_err(|_| "C20b client capture timed out".into())
    .and_then(|result| result);
    evidence(&format!(
        "SEAM_EVIDENCE e2e_all scenario=C20b.client status={} seconds={:.3} evidence=fresh-inventory-snapshot",
        if result.is_ok() { "CAPTURED" } else { "FAIL" },
        started.elapsed().as_secs_f64()
    ));
    if let Err(error) = result {
        evidence(&format!("C20b client capture error={error}"));
    }
}
