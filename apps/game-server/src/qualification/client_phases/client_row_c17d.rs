//! CLIENT-C17d capture: cast the real Challenge spell beside a rat which is attacking a second
//! player, then save decoded ACTOR_VITALS and WORLD_PRESENTATION payloads consumed by
//! `Session::exchange_cast` (`crates/session/src/session_exchange.rs`) and
//! `presentation::apply` (`crates/session/src/presentation.rs`).
use super::*;
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, encode_actor_vitals};
use oteryn_protocol_oteryn::presentation::{PresentationEventKind, encode_presentation_batch};

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let result = verdict::indexed_timeout(Duration::from_secs(240), verdict::observe(journey(clients))).await;
    match result {
        Ok(Ok(())) => evidence("C17D_CAPTURE_READY"),
        Ok(Err(error)) => evidence(&format!("SEAM_EVIDENCE e2e_all scenario=C17d.client status=FAIL evidence={error}")),
        Err(_) => evidence("SEAM_EVIDENCE e2e_all scenario=C17d.client status=FAIL evidence=journey-timeout"),
    }
}

// Global: https://tibia.fandom.com/wiki/Challenge
pub(super) const CHALLENGE_MANA: u32 = 40;
pub(super) const CHALLENGE_COOLDOWN_MS: u64 = 2_000;
pub(super) const CHALLENGE_DURATION: Duration = Duration::from_secs(6);

pub(super) fn challenge_index(client: &mut DevClientSession) -> TestResult<std::num::NonZeroU32> {
    let session = client.session_mut();
    let catalog = session.spell_catalog()?.ok_or_else(|| {
        format!("Challenge catalogue missing: session={:?} sequence={} capabilities={:?}",
            session.join_snapshot().game_session_id, session.last_server_sequence(),
            session.selected_capabilities())
    })?;
    let mut entries = catalog.entries.iter().filter(|entry| entry.words == "exeta res");
    let entry = entries.next().ok_or_else(|| format!(
        "Challenge absent from native catalogue revision={} sequence={}",
        catalog.revision, session.last_server_sequence()))?;
    if entries.next().is_some()
        || !entry.available
        || entry.name != "Challenge"
        || entry.level != 20
        || entry.mana != CHALLENGE_MANA
        || entry.mana_percent
        || entry.soul != 0
    {
        return Err(format!(
            "Unexpected Challenge catalogue entry revision={} sequence={}: {entry:?}",
            catalog.revision, session.last_server_sequence()).into());
    }
    std::num::NonZeroU32::new(entry.cast_index).ok_or_else(|| "zero Challenge cast index".into())
}

/// Each route step is a single wire request with its original outcome.
pub(super) async fn walk_challenge(
    client: &mut DevClientSession,
    world: &BundleWorld,
    steps: &[StepDirection],
) -> TestResult {
    for &direction in steps {
        let before = tile(client.world_spatial().actor_position)?;
        let expected = destination(world, before, direction).ok_or("Challenge route leaves the map")?;
        let outcome = client.step(direction).await?;
        let actual = tile(client.world_spatial().actor_position)?;
        if outcome.status != CommandStatus::Accepted
            || outcome.disposition != StepDisposition::Moved
            || outcome.world_spatial_delta.is_none()
            || actual != expected
        {
            let occupant = client.world_entities().and_then(|entities| {
                entities.iter().find(|entity| tile(entity.position).ok() == Some(expected))
                    .map(|entity| entity.entity)
            });
            return Err(format!(
                "Challenge step {direction:?} expected={expected:?} actual={actual:?} occupant={occupant:?} outcome={outcome:?}"
            ).into());
        }
        verdict::Harness::global().progress("Challenge route step");
        if outcome.step_wait_ms != 0 {
            tokio::time::sleep(Duration::from_millis(u64::from(outcome.step_wait_ms))).await;
        }
    }
    Ok(())
}

pub(super) async fn wait_out_of_fight(client: &mut DevClientSession) -> TestResult {
    tokio::time::timeout(Duration::from_secs(75), async {
        loop {
            if client.session_mut().combat_state().is_some_and(|state| !state.in_fight) {
                return Ok(());
            }
            client.service_liveness(Duration::from_millis(50)).await?;
        }
    }).await.map_err(|_| "Challenge combat lock did not clear")?
}

async fn await_attack_target(
    victim: &mut DevClientSession,
    caster: &mut DevClientSession,
    target: Option<oteryn_dev_client::EntityRef>,
) -> TestResult {
    full_e2ef5::with_observer_liveness(caster, async {
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if victim.session_mut().combat_state().is_some_and(|state| state.target == target) {
                    return Ok(());
                }
                victim.service_liveness(Duration::from_millis(50)).await?;
            }
        }).await.map_err(|_| format!("Challenge victim did not observe attack target {target:?}"))?
    }).await
}

async fn prepare_unarmored_victim(victim: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::item_view::{
        EquipmentSlot, ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome,
    };
    let defensive_slots = [
        EquipmentSlot::Head, EquipmentSlot::Armor, EquipmentSlot::Legs,
        EquipmentSlot::Feet, EquipmentSlot::LeftHand, EquipmentSlot::RightHand,
    ];
    let equipment: Vec<_> = victim.inventory().ok_or("Challenge victim inventory absent")?
        .equipment.iter().filter(|entry| defensive_slots.contains(&entry.slot))
        .map(|entry| (entry.slot, entry.item.handle)).collect();
    for (slot, handle) in equipment {
        let moved = victim.move_item(&ItemMoveIntent {
            source: handle,
            destination: ItemMoveDestination::MainBackpack,
        }).await?;
        if moved.outcome != ItemMoveOutcome::Moved {
            return Err(format!("Challenge victim unequip {slot:?} refused: {moved:?}").into());
        }
        tokio::time::timeout(Duration::from_secs(3), async {
            while victim.inventory().is_none_or(|inventory| {
                inventory.equipment.iter().any(|entry| entry.slot == slot)
            }) {
                victim.service_liveness(Duration::from_millis(50)).await?;
            }
            TestResult::Ok(())
        }).await.map_err(|_| format!("Challenge victim slot {slot:?} did not clear"))??;
    }
    evidence("C17d.client victim defensive slots clear");
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let directory = std::path::PathBuf::from(std::env::var_os("NODE_BOOT_C17D_CAPTURE_DIR")
        .ok_or("C17d.client requires a fresh capture directory")?);
    let capture_files = ["c17d-vitals.bin", "c17d-presentation.bin", "c17d-expected.txt"];
    if !directory.is_dir() || capture_files.iter().any(|file| directory.join(file).exists()) {
        return Err("C17d.client capture directory is absent or already contains C17d evidence".into());
    }
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(bytes, &pin, WorldId::decode(&clients.world)?, ChannelId::decode(&clients.channel)?)?;
    let fixture = character_prep::dedicated_character(clients, "NODE_BOOT_F5_C17D_ACCOUNT").await?;
    let (accounts, characters) = fixture.replace_slot(clients, 0)?;
    let clients = &SeamClients { accounts: &accounts, characters: &characters, ..*clients };
    character_prep::declare_seeded("C17d.client", "knight,level-20,premium", "spell access inputs");
    let mut caster = character_prep::Seeded {
        profile: "f5-c17d",
        reason: "Challenge tests retargeting rather than leveling",
    }.connect(clients, 0xd5, 0).await?;
    let spell = challenge_index(&mut caster)?;
    let mut victim = connect_character(clients, 0xd4, 1).await?;
    full_e2ef5::with_observer_liveness(&mut caster, prepare_unarmored_victim(&mut victim)).await?;
    let open = |at: TilePos| {
        world.base().tile(at.x, at.y, at.floor)
            .is_some_and(|tile| tile.walkable() && !tile.protection_zone())
    };
    let from = tile(victim.world_spatial().actor_position)?;
    let caster_at = tile(caster.world_spatial().actor_position)?;
    let path = route_avoiding(world, from, |at| {
        at.floor == from.floor && open(at)
            && [StepDirection::North, StepDirection::East, StepDirection::South, StepDirection::West]
                .into_iter()
                .filter(|direction| destination(world, at, *direction)
                    .is_some_and(|next| next.floor == at.floor && open(next)))
                .count() >= 2
    }, |at| at != caster_at).ok_or("no nearby open Challenge staging ground")?;
    evidence(&format!("C17d.client victim staging steps={}", path.len()));
    full_e2ef5::with_observer_liveness(&mut caster, walk_challenge(&mut victim, world, &path)).await?;
    let victim_at = tile(victim.world_spatial().actor_position)?;
    let session = uuid_text(victim.join_snapshot().game_session_id.as_bytes());
    let answer = request_spawn(session, "oteryn:creature.rat".into()).await?;
    let rat = parse_spawned_entity(&answer)?;
    evidence(&format!("C17d.client FIXTURE rat={rat:?} victim_at={victim_at:?}"));
    let rat_at = full_e2ef5::with_observer_liveness(&mut caster, async {
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if let Some(entity) = victim.world_entities().and_then(|entities| entities.get(&rat)) {
                    return tile(entity.position);
                }
                victim.service_liveness(Duration::from_millis(50)).await?;
            }
        }).await.map_err(|_| "fixture rat not visible to victim")?
    }).await?;
    use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
    let before_attack = full_e2ef5::hit_baseline(&victim)?;
    let selected = full_e2ef5::with_observer_liveness(&mut caster, async {
        Ok(victim.session_mut().attack_target(Some(&rat)).await?)
    }).await?;
    evidence(&format!("C17d.client attack target={rat:?} command_id={} server_sequence={} status={:?} disposition={:?}",
        selected.command_id, selected.result_server_sequence, selected.status, selected.disposition));
    if selected.status != CommandStatus::Accepted
        || selected.disposition != AttackIntentDisposition::Ok
    {
        return Err("Challenge victim could not engage the tracked rat".into());
    }
    await_attack_target(&mut victim, &mut caster, Some(rat)).await?;
    let hit = full_e2ef5::monster_hit_since(&mut victim, &mut caster, rat, before_attack, 10).await?;
    evidence(&format!("C17d.client rat-to-victim damage_frames={hit}"));
    let cleared = full_e2ef5::with_observer_liveness(&mut caster, async {
        Ok(victim.session_mut().attack_target(None).await?)
    }).await?;
    evidence(&format!("C17d.client attack clear command_id={} server_sequence={} status={:?} disposition={:?}",
        cleared.command_id, cleared.result_server_sequence, cleared.status, cleared.disposition));
    if cleared.status != CommandStatus::Accepted
        || cleared.disposition != AttackIntentDisposition::Ok
    {
        return Err("Challenge victim could not clear the attack target".into());
    }
    await_attack_target(&mut victim, &mut caster, None).await?;
    let path = route_avoiding(world, caster_at, |at| {
        open(at) && at.floor == rat_at.floor
            && at.x.abs_diff(rat_at.x).max(at.y.abs_diff(rat_at.y)) == 1
    }, |at| at != victim_at && at != rat_at).ok_or("no route for Challenge caster")?;
    evidence(&format!("C17d.client caster staging steps={}", path.len()));
    full_e2ef5::with_observer_liveness(&mut victim, walk_challenge(&mut caster, world, &path)).await?;
    let caster_at = tile(caster.world_spatial().actor_position)?;
    let rat_at = caster.world_entities().and_then(|entities| entities.get(&rat))
        .map(|entity| tile(entity.position)).transpose()?.ok_or("fixture rat absent")?;
    if rat_at.floor != caster_at.floor
        || rat_at.x.abs_diff(caster_at.x).max(rat_at.y.abs_diff(caster_at.y)) != 1
    {
        return Err(format!("fixture rat outside Challenge range: rat={rat_at:?} caster={caster_at:?}").into());
    }
    let caster_ref = full_e2ef5::own_entity(&caster)?;
    full_e2ef5::monster_hit(&mut victim, &mut caster, rat, 10).await?;
    caster.take_events();
    let before = caster.actor_vitals().copied().ok_or("caster vitals absent")?;
    let inventory = caster.inventory().cloned().ok_or("Challenge inventory missing")?;
    let mut feedback = oteryn_dev_client::client_runtime::spell::SpellFeedback::default();
    let cast = oteryn_dev_client::client_runtime::spell::cast_selected(
        caster.session_mut(), &mut feedback, spell, false,
    ).await?;
    if cast.status != CommandStatus::Accepted || cast.disposition != SpellCastDisposition::Cast
        || feedback.text() != Some("Spell cast") {
        return Err(format!("Challenge refused: {cast:?}").into());
    }
    let paid = cast.actor_vitals_delta.as_ref().ok_or("Challenge omitted vitals delta")?.value;
    if before.mana.checked_sub(CHALLENGE_MANA) != Some(paid.mana)
        || paid.soul != before.soul {
        return Err(format!("Challenge must debit 40 mana: before={} after={}", before.mana, paid.mana).into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    let mut captured = None;
    while tokio::time::Instant::now() < deadline && captured.is_none() {
        caster.service_liveness(Duration::from_millis(100)).await?;
        victim.service_liveness(Duration::from_millis(20)).await?;
        for event in caster.take_events() {
            let SessionEvent::Presentation(delta) = event else { continue };
            if delta.server_sequence <= cast.result_server_sequence {
                continue;
            }
            for cue in &delta.value {
                if let PresentationEventKind::ValueText {
                    kind: oteryn_protocol_oteryn::presentation::PresentationValueKind::DamageReceived,
                    attacker, target, primary, secondary, ..
                } = cue.kind
                    && target == caster_ref
                {
                    if attacker != Some(rat) || primary.value == 0 || secondary.is_some()
                        || captured.is_some()
                    {
                        return Err(format!("unexpected Challenge damage cue: {cue:?}").into());
                    }
                    captured = Some((delta.value.clone(), primary.value, delta.server_sequence));
                }
            }
        }
    }
    let (presentation, damage, damage_sequence) =
        captured.ok_or("challenged rat did not damage caster")?;
    evidence(&format!(
        "C17D_CAST session={:?} command_id={} cast_sequence={} damage_sequence={damage_sequence}",
        caster.join_snapshot().game_session_id, cast.command_id, cast.result_server_sequence
    ));
    full_e2ef5::with_observer_liveness(&mut victim, wait_out_of_fight(&mut caster)).await?;
    if caster.inventory() != Some(&inventory) {
        return Err("Challenge unexpectedly changed the caster inventory".into());
    }
    harness_support::asserted_logout(&mut caster, clients.url).await?;
    wait_out_of_fight(&mut victim).await?;
    harness_support::asserted_logout(&mut victim, clients.url).await?;
    use std::io::Write as _;
    let writes = [
        encode_actor_vitals(&paid).map_err(|error| format!("vitals codec: {error:?}"))?,
        encode_presentation_batch(&presentation).map_err(|error| format!("presentation codec: {error:?}"))?,
        format!(
            "before_mana {}\nmana {}\ndamage {}\nattacker {:02x?}:{}\ntarget {:02x?}:{}\n",
            before.mana, paid.mana, damage, rat.identity, rat.generation,
            caster_ref.identity, caster_ref.generation,
        ).into_bytes(),
    ];
    for (name, bytes) in capture_files.into_iter().zip(writes) {
        let mut file = std::fs::File::create_new(directory.join(name))?;
        file.write_all(&bytes)?;
    }
    Ok(())
}
