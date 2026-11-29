//! C20b client inventory capture for the separate session replay.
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
    ) -> TestResult {
        use oteryn_protocol_oteryn::{CommandStatus, cyclopedia_character as stats};
        character_prep::declare_seeded(
            "C20b.client",
            "sorcerer level 9",
            "eligible for death item loss",
        );
        let mut client = character_prep::Seeded {
            profile: "magic-rope",
            reason: "eligible for death item loss",
        }
        .connect(clients, 0xcb, 0)
        .await?;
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
            || stats_reply.payload.get(9..13) != Some(9_u32.to_le_bytes().as_slice())
        {
            return Err(format!(
                "C20b level-9 fixture was not observed: status={:?} level_bytes={:?}",
                stats_reply.status,
                stats_reply.payload.get(9..13)
            )
            .into());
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
        let effects = |inventory: &oteryn_dev_client::CharacterInventory| {
            inventory.entries.is_empty()
                && inventory.main_backpack.as_ref().is_some_and(|bag| {
                    bag.item_definition_ref == replacement && bag.count.get() == 1
                })
        };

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
        let attacker = approach_poison_spider(&mut client, world, spawns).await?;
        let encounter = client.world_spatial().actor_position;
        if encounter == temple {
            return Err("C20b lethal encounter coincides with temple".into());
        }
        let health = client
            .actor_vitals()
            .ok_or("C20b encounter vitals missing")?
            .health;
        client.take_events();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(180);
        verdict::Harness::global().bounded_wait(deadline, "C20b lethal encounter");
        let mut damaged = false;
        let mut encounter_creatures: std::collections::BTreeSet<_> = client
            .world_entities()
            .ok_or("C20b encounter entity projection missing")?
            .iter()
            .filter(|entity| entity.kind == oteryn_dev_client::EntityKind::Creature)
            .map(|entity| entity.entity)
            .collect();
        let mut attributed = false;
        let mut replacement_seen = false;
        loop {
            client.service_liveness(Duration::from_millis(100)).await?;
            for event in client.take_events() {
                match event {
                    oteryn_dev_client::SessionEvent::ActorVitals(delta) => {
                        if delta.value.health < health || damaged {
                            evidence(&format!(
                                "C20b vitals sequence={} revision={} health={} max_health={}",
                                delta.server_sequence,
                                delta.new_revision,
                                delta.value.health,
                                delta.value.max_health
                            ));
                        }
                        damaged |= delta.value.health < health;
                    }
                    oteryn_dev_client::SessionEvent::WorldSpatialEntities(delta) => {
                        encounter_creatures.extend(
                            delta
                                .value
                                .enter
                                .iter()
                                .chain(&delta.value.update)
                                .filter(|entity| {
                                    entity.kind == oteryn_dev_client::EntityKind::Creature
                                })
                                .map(|entity| entity.entity),
                        );
                    }
                    oteryn_dev_client::SessionEvent::AnalyserAttributedFacts(delta) => {
                        for fact in delta.value {
                            if let Some(source) = fact.attacker {
                                if !encounter_creatures.contains(&source) {
                                    return Err(format!(
                                        "C20b attacker not bound to a visible creature {source:?} at sequence {}",
                                        delta.server_sequence
                                    ).into());
                                }
                                attributed |= source == attacker;
                                evidence(&format!(
                                    "C20b damage sequence={} attacker={source:?} fact={:?}",
                                    delta.server_sequence, fact.fact
                                ));
                            }
                        }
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
            if damaged
                && attributed
                && replacement_seen
                && client.world_spatial().actor_position == temple
                && client
                    .actor_vitals()
                    .is_some_and(|v| v.health > 0 && v.health == v.max_health)
                && client.inventory().is_some_and(effects)
            {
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
                    "C20b death outcome missing: damaged={damaged} attributed={attributed} position={:?} inventory={:?}",
                    client.world_spatial().actor_position,
                    client.inventory()
                )
                .into());
            }
        }

        let settled = client
            .inventory()
            .ok_or("C20b respawn inventory missing")?
            .clone();
        open_empty_replacement(&mut client).await?;
        let previous = client.join_snapshot().game_session_id;
        drain_through_logout(&mut client, &settled).await?;
        drop(client);
        let mut client = super::super::connect_character(clients, 0xcc, 0).await?;
        let session = client.join_snapshot().game_session_id;
        if session == previous || client.world_spatial().actor_position != temple {
            return Err(
                "C20b relog did not establish a fresh session at the respawn temple".into(),
            );
        }
        open_empty_replacement(&mut client).await?;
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
        capture_inventory(
            uuid_text(session.as_bytes()),
            sequence,
            revision,
            payload,
            inventory,
            client_session.selected_capabilities(),
        )
    }

    async fn approach_poison_spider(
        client: &mut oteryn_dev_client::DevClientSession,
        world: &BundleWorld,
        spawns: &oteryn_world_bundle::spawn::Table,
    ) -> TestResult<oteryn_protocol_oteryn::world_spatial_entities::EntityRef> {
        let points: Vec<_> = spawns
            .sources
            .iter()
            .flat_map(|source| source.points.iter().map(move |point| (source.floor, point)))
            .filter(|(_, point)| {
                spawns
                    .creatures
                    .get(point.creature as usize)
                    .is_some_and(|creature| creature.key == "oteryn:creature.poison_spider")
            })
            .collect();
        let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
            world
                .base()
                .tile(at.x, at.y, at.floor)
                .is_some_and(|tile| !tile.protection_zone())
                && points.iter().any(|(floor, point)| {
                    at.floor == *floor && at.x.abs_diff(point.x).max(at.y.abs_diff(point.y)) <= 1
                })
        })
        .ok_or("C20b authored Poison Spider spawn is unreachable")?;
        for direction in path {
            encounter_step(client, world, direction).await?;
        }

        let here = client.world_spatial().actor_position;
        let target = client
            .world_entities()
            .and_then(|entities| {
                entities
                    .iter()
                    .filter(|entity| {
                        entity.kind == oteryn_dev_client::EntityKind::Creature
                            && entity.position.floor == here.floor
                            && entity
                                .display_name
                                .is_some_and(|name| name.as_str() == Ok("Poison Spider"))
                    })
                    .min_by_key(|entity| {
                        entity
                            .position
                            .x
                            .abs_diff(here.x)
                            .max(entity.position.y.abs_diff(here.y))
                    })
            })
            .ok_or("C20b authored encounter has no visible Poison Spider")?
            .entity;
        for _ in 0..32 {
            let from = tile(client.world_spatial().actor_position)?;
            let entities = client
                .world_entities()
                .ok_or("C20b encounter entity projection missing")?;
            let target_position =
                harness_support::exact_visible_actor(entities.iter(), target, "Poison Spider")?
                    .position;
            let target_tile = tile(target_position)?;
            let path = route(world, from, |at| {
                at.floor == target_tile.floor
                    && at
                        .x
                        .abs_diff(target_tile.x)
                        .max(at.y.abs_diff(target_tile.y))
                        <= 1
            })
            .ok_or("C20b bound Poison Spider is unreachable")?;
            let Some(&direction) = path.first() else {
                return Ok(target);
            };
            encounter_step(client, world, direction).await?;
        }
        Err("C20b bound Poison Spider exceeded the approach budget".into())
    }

    async fn encounter_step(
        client: &mut oteryn_dev_client::DevClientSession,
        world: &BundleWorld,
        direction: StepDirection,
    ) -> TestResult {
        let from = tile(client.world_spatial().actor_position)?;
        let expected = destination(world, from, direction).ok_or("C20b invalid route step")?;
        let outcome = client.step(direction).await?;
        if outcome.disposition != StepDisposition::Moved
            || outcome.world_spatial_delta.is_none()
            || tile(client.world_spatial().actor_position)? != expected
        {
            return Err(format!(
                "C20b first route step failed from={from:?} to={expected:?} direction={direction:?}: {outcome:?}"
            ).into());
        }
        verdict::Harness::global().progress("C20b route step");
        if outcome.step_wait_ms != 0 {
            client
                .service_liveness(Duration::from_millis(u64::from(outcome.step_wait_ms)))
                .await?;
        }
        client.take_events();
        Ok(())
    }

    async fn open_empty_replacement(
        client: &mut oteryn_dev_client::DevClientSession,
    ) -> TestResult {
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
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(views) = client.session_mut().container_views()
                && let [view] = views.views.as_slice()
                && view.container_handle == handle
            {
                if view.parent_handle.is_some() || view.browse.is_some() || !view.entries.is_empty()
                {
                    return Err(format!(
                        "C20b replacement tree differs from an empty root: {view:?}"
                    )
                    .into());
                }
                return Ok(());
            }
            if tokio::time::Instant::now() >= deadline {
                return Err("C20b replacement root container view missing".into());
            }
            client.service_liveness(Duration::from_millis(50)).await?;
        }
    }

    async fn drain_through_logout(
        client: &mut oteryn_dev_client::DevClientSession,
        settled: &oteryn_dev_client::CharacterInventory,
    ) -> TestResult {
        use oteryn_dev_client::SessionEvent;
        use oteryn_protocol_oteryn::{CommandStatus, logout::LogoutResult};

        let expected = client
            .session_mut()
            .container_views()
            .ok_or("C20b expected replacement tree missing")?
            .clone();
        let mut root_updates = 0;
        let mut check_frames = |client: &mut oteryn_dev_client::DevClientSession| -> TestResult {
            for event in client.take_events() {
                match event {
                    SessionEvent::ContainerViews(delta)
                        if delta.value == expected && root_updates == 0 =>
                    {
                        root_updates += 1;
                    }
                    SessionEvent::Inventory(_)
                    | SessionEvent::ContainerViews(_)
                    | SessionEvent::OpenContainer(_)
                    | SessionEvent::AchievementEarned(_)
                    | SessionEvent::GatedSnapshotReplaced(_)
                    | SessionEvent::ActivityScope(_) => {
                        return Err(format!("C20b unexpected post-respawn event: {event:?}").into());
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
        let logout = client.session_mut().logout().await?;
        if logout.status != CommandStatus::Accepted || logout.result != Some(LogoutResult::Accepted)
        {
            return Err(format!("C20b first logout refused: {logout:?}").into());
        }
        check_frames(client)?;
        evidence(&format!(
            "C20b drained through logout sequence={}",
            logout.result_server_sequence
        ));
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
        selected: &[u32],
    ) -> TestResult {
        let directory =
            std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("C20b capture directory disappeared")?;
        let directory = std::path::Path::new(&directory);
        use oteryn_protocol_oteryn::item_view;
        let equip_drop = selected.contains(&item_view::CAPABILITY_ITEM_EQUIP_DROP_V1);
        let appearances = selected.contains(&item_view::CAPABILITY_ITEM_APPEARANCE_V1);
        let backpack = inventory
            .main_backpack
            .as_ref()
            .ok_or("C20b backpack missing")?;
        let expected = format!(
            concat!(
                "session={}\nsequence={}\nrevision={}\ndomain={}\nbytes={}\n",
                "equip_drop={}\nappearances={}\nbackpack={}\nentries={}\nequipment={}\n",
            ),
            session,
            sequence,
            revision,
            item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
            payload.len(),
            equip_drop,
            appearances,
            backpack.item_definition_ref,
            inventory.entries.len(),
            inventory.equipment.len()
        );
        for (name, bytes) in [
            ("c20b-inventory.bin", payload),
            ("c20b-expected.txt", expected.as_bytes()),
        ] {
            let path = directory.join(name);
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)?;
            std::io::Write::write_all(&mut file, bytes)?;
        }
        evidence(&format!(
            "C20b inventory capture session={session} sequence={sequence} revision={revision} domain={} bytes={}",
            item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
            payload.len()
        ));
        Ok(())
    }
}

pub(super) async fn run_packet(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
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
        journey::run_and_capture(clients, world, spawns),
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
