//! W13 player scenario, derived from the matrix/re-audit and the daily-boost,
//! kill-reward, spawn-realization, and world-respawn owners:
//! 1. Admit the provisioned character and send DAILY_BOOST_QUERY; expect an
//!    accepted view naming the day's creature, boss, and reset epoch.
//! 2. Send the query again; expect the identical selection (the stable-day path).
//! 3. Send a malformed DAILY_BOOST_QUERY payload; expect a rejected reply and no view.
//! 4. Spawn the selected creature beside the declared hunter, kill it and move its loot; the
//!    settled XP must be exactly twice the authored amount and the served loot line must name
//!    the boosted loot.
//! 5. Do the same with a creature that is not selected; its XP must be the authored amount and
//!    its loot line must not name the boosted loot.
//! 6. The boss's extra equipment rolls and its unique drop are draws of one death, proven by
//!    `kill_reward`'s PostgreSQL cases; this row proves the boss selection the player sees.
//! 7. Log out, obtain a fresh admission, query again, and expect the same durable
//!    reset epoch and creature/boss selection.
//!
//! A runtime failure records the first uncompleted step and the actual reply or
//! missing delta. The journey never substitutes a source-only verdict for an attempt.
use super::*;
use oteryn_dev_client::client_runtime::raw_feature;
use oteryn_dev_client::client_ui::daily_boost::{self, DailyBoostPanel, Intent};
use oteryn_protocol_oteryn::daily_boost as wire;

pub(super) async fn query(
    client: &mut oteryn_dev_client::DevClientSession,
    step: u8,
) -> TestResult<wire::DailyBoostView> {
    let mut panel = DailyBoostPanel {
        selected: true,
        ..Default::default()
    };
    let command = daily_boost::request(
        &mut panel,
        Intent {
            command: wire::COMMAND_TYPE_DAILY_BOOST_QUERY,
            payload: Vec::new(),
        },
    )
    .ok_or_else(|| format!("step-{step}: client did not encode DAILY_BOOST_QUERY"))?;
    let reply = raw_feature::send(client.session_mut(), &command).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("step-{step}: DAILY_BOOST_QUERY observed reply {reply:?}").into());
    }
    daily_boost::apply_result(&mut panel, &reply);
    panel
        .boost
        .ok_or_else(|| format!("step-{step}: accepted query had no decoded view delta").into())
}

/// Kill one spawned `key` and compare its settled XP and loot line with the day's selection.
async fn checked_hunt(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    selected: &wire::DailyBoostView,
    key: &str,
    step: u8,
) -> TestResult {
    const WORDS: &str = "boosted loot";
    let boosted = key == selected.creature_key;
    let name = creature_sweep::display_name(key)?;
    let expected =
        client_daily_boost::boosted_xp(creature_sweep::authored_experience(key)?, key, selected)?;
    let target = full_row_p05::spawn_beside(client, world, key, "W13.full").await?;
    let mut texts = Vec::new();
    let sample = full_row_p05::hunt_target_reported(client, key, target, &mut texts)
        .await
        .map_err(|error| {
            verdict::record_error(verdict::IndexedError::as_error(&error));
            verdict::context(format!("step-{step}: {key} hunt observed {error}"), error)
        })?;
    if sample.raw_xp != expected || sample.gained_xp < expected {
        return Err(format!(
            "step-{step}: {key} raw_xp={} gained_xp={} need raw={expected} boosted={boosted}",
            sample.raw_xp, sample.gained_xp
        )
        .into());
    }
    // A long loot line is served in several texts; the last one ends with a full stop.
    let line = loot_line(&texts, name)
        .ok_or_else(|| format!("step-{step}: {key} had no loot line in {texts:?}"))?;
    if line.contains(WORDS) != boosted {
        return Err(format!("step-{step}: {key} boosted={boosted} loot line={line:?}").into());
    }
    evidence(&format!(
        "W13_CHECK step={step} race={key} boosted={boosted} raw_xp={} gained_xp={} loot={line:?}",
        sample.raw_xp, sample.gained_xp
    ));
    Ok(())
}

fn loot_line(texts: &[String], name: &str) -> Option<String> {
    let start = texts
        .iter()
        .position(|text| full_row_w22a::names_loot_of(text, name))?;
    let mut line = String::new();
    for text in &texts[start..] {
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(text);
        if line.ends_with('.') {
            return Some(line);
        }
    }
    None
}

async fn prepare_hunter(
    clients: &SeamClients<'_>,
    mut client: oteryn_dev_client::DevClientSession,
) -> TestResult<oteryn_dev_client::DevClientSession> {
    use oteryn_dev_client::ItemMoveDestination;
    use oteryn_dev_client::client_runtime::inventory::MoveRequest;
    use oteryn_protocol_oteryn::item_view::{EquipmentSlot, ItemMoveOutcome};

    let session = client.join_snapshot().game_session_id;
    request_fixture_control(uuid_text(session.as_bytes()), "--profile", "q_w13".to_owned()).await?;
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("W13 hunter preparation logout refused".into());
    }
    drop(client);
    let mut hunter = connect_world(clients, 0xd5).await?;
    if hunter.join_snapshot().game_session_id == session {
        return Err("W13 hunter preparation reused its original session".into());
    }
    use oteryn_protocol_oteryn::cyclopedia_character as stats;
    let (stats, vocation) = general_stats::query(&mut hunter, 1).await?;
    let level = stats.level;
    let sword = stats.skills[2];
    if level != crate::qualification_w13::W13_HUNTER_LEVEL || vocation != stats::vocation_id("knight")
        || sword != crate::qualification_w13::W13_SWORD_SKILL
    {
        return Err(format!("W13 hunter build differs: vocation={vocation:?} level={level} sword={sword}").into());
    }
    let index = provisioning::item_index()?;
    let definition = provisioning::item_reference(
        &index,
        crate::qualification_w13::W13_HUNTER_SWORD_ID,
    )?;
    let source = hunter.inventory().and_then(|inventory| {
        inventory.entries.iter().find(|entry| entry.item_definition_ref == definition)
    }).ok_or("W13 Relic Sword missing from backpack after readmission")?.handle;
    let moved = hunter.session_mut().move_item_counted(MoveRequest {
        source,
        destination: ItemMoveDestination::Equipment(EquipmentSlot::RightHand),
        count: None,
    }).await?;
    if moved.outcome != ItemMoveOutcome::Moved {
        return Err(format!("W13 fixture sword equip observed {moved:?}").into());
    }
    full_row_p05::wait_for_inventory(&mut hunter, "w13-fixture-sword-equip", |client| {
        client.inventory().is_some_and(|inventory| inventory.equipment.iter().any(|entry| {
            entry.slot == EquipmentSlot::RightHand && entry.item.item_definition_ref == definition
        }))
    }).await?;
    Ok(hunter)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    // The shared core character stands wherever an earlier row left it.
    reset_core_fixture_position(
        clients,
        ActorPosition {
            x: i32::from(TOWN.x),
            y: i32::from(TOWN.y),
            floor: -i16::from(TOWN.floor),
        },
    )
    .await?;
    let mut client = connect_world(clients, 0xd3).await?;
    if !client
        .selected_capabilities()
        .contains(&wire::CAPABILITY_DAILY_BOOST_V1)
    {
        return Err("step-1: admission did not offer daily-boost capability 151".into());
    }
    let selected = query(&mut client, 1).await?;
    evidence(&format!(
        "W13_CHECK step=1 accepted epoch={} creature={} boss={}",
        selected.reset_epoch, selected.creature_key, selected.boss_key
    ));
    let repeated = query(&mut client, 2).await?;
    if repeated != selected {
        return Err(format!(
            "step-2: repeated query changed view from {selected:?} to {repeated:?}"
        )
        .into());
    }
    let refused = client
        .session_mut()
        .settled_reply(
            wire::CAPABILITY_DAILY_BOOST_V1,
            wire::COMMAND_TYPE_DAILY_BOOST_QUERY,
            &[0],
        )
        .await?;
    if refused.status != CommandStatus::Rejected || !refused.payload.is_empty() {
        return Err(format!("step-3: malformed query observed reply {refused:?}").into());
    }
    evidence("W13_CHECK step=3 malformed-query-rejected");
    let mut client = prepare_hunter(clients, client).await?;

    checked_hunt(&mut client, world, &selected, &selected.creature_key, 4).await?;
    let ordinary = ["oteryn:creature.troll", "oteryn:creature.wolf"]
        .into_iter()
        .find(|key| *key != selected.creature_key)
        .ok_or("step-5: no ordinary creature")?;
    checked_hunt(&mut client, world, &selected, ordinary, 5).await?;
    creature_sweep::display_name(&selected.boss_key)?;
    evidence("W13_CHECK step=6 boss-selection-is-an-authored-creature");

    full_row_p05::logout_after_combat(&mut client)
        .await
        .map_err(|error| { verdict::record_error(verdict::IndexedError::as_error(&error)); verdict::context(format!("step-7: {error}"), error) })?;
    let mut fresh = connect_world(clients, 0xd4).await?;
    let durable = query(&mut fresh, 7).await?;
    if durable != selected {
        return Err(format!(
            "step-7: fresh admission changed durable view from {selected:?} to {durable:?}"
        )
        .into());
    }
    if fresh.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("step-7: fresh-admission logout reply was not Accepted".into());
    }
    evidence("W13_CHECK step=7 durable-selection-rechecked");
    Ok(())
}

pub(super) async fn run_packet(row: &'static str, clients: &SeamClients<'_>) {
    character_prep::indexed_with_dedicated_character(
        row,
        clients,
        "NODE_BOOT_W13_ACCOUNT",
        async |clients, _fixture| report(clients).await,
    )
    .await;
}

async fn report(clients: &SeamClients<'_>) {
    character_prep::declare_seeded(
        "W13.full",
        "q_w13-knight",
        "Hunt the day's boosted creature and an ordinary one within the row budget; both are spawned",
    );
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(Duration::from_secs(420), verdict::observe(journey(clients))).await;
    let (status, gap) = match result {
        Ok(Ok(())) => ("PASS", None),
        Ok(Err(error)) => ("FAIL", Some(error.to_string())),
        Err(_) => (
            "FAIL",
            Some("step-timeout: no required reply/delta within 420s".into()),
        ),
    };
    if let Some(gap) = gap {
        evidence(&format!("W13_GAP {gap}"));
    }
    evidence(&format!(
        "e2e_all scenario=W13.full status={status} seconds={:.3}",
        started.elapsed().as_secs_f64()
    ));
}
