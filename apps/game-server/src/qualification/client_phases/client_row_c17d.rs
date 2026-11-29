//! Challenge qualification and offline replay of the captured native cast exchange.
use super::*;
use oteryn_dev_client::{DevClientSession, native_session::{Session, SessionStream, WireCapture}};
use oteryn_protocol_oteryn::actor_spell::{ActorVitals, SpellCastDisposition};
use sha2::{Digest, Sha256};
use std::num::NonZeroU32;

const CAPTURE_FILES: [&str; 3] = ["c17d-server.bin", "c17d-commands.bin", "c17d-manifest.json"];

#[derive(serde::Serialize, serde::Deserialize)]
struct CaptureManifest {
    run: String,
    character: [u8; 16],
    session: [u8; 16],
    rat: [u8; 16],
    rat_generation: u64,
    caster: [u8; 16],
    caster_generation: u64,
    command_id: u64,
    result_sequence: u64,
    last_sequence: u64,
    server_digest: [u8; 32],
    commands_digest: [u8; 32],
}

fn capture_digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

async fn cast_and_assert<S: SessionStream>(
    session: &mut Session<S>, index: NonZeroU32,
) -> TestResult<(u64, u64, ActorVitals)> {
    use oteryn_dev_client::client_runtime::spell::{SpellFeedback, cast_selected};
    let before = session.actor_vitals().copied().ok_or("Challenge caster vitals absent")?;
    let mut feedback = SpellFeedback::default();
    let cast = cast_selected(session, &mut feedback, index, false).await?;
    if cast.status != CommandStatus::Accepted || cast.disposition != SpellCastDisposition::Cast
        || feedback.text() != Some("Spell cast")
    {
        return Err(format!("Challenge refused: {cast:?}").into());
    }
    let paid = cast.actor_vitals_delta.as_ref().ok_or("Challenge payment frame absent")?;
    if paid.server_sequence <= cast.result_server_sequence
        || before.mana.checked_sub(CHALLENGE_MANA) != Some(paid.value.mana)
        || paid.value.soul != before.soul || paid.value.health != before.health
    {
        return Err(format!("Challenge cast payment or pre-hit health mismatch: before={before:?} outcome={cast:?}").into());
    }
    let duplicate = cast_selected(session, &mut feedback, index, false).await?;
    if duplicate.status != CommandStatus::Accepted
        || duplicate.disposition != SpellCastDisposition::CoolingDown
        || duplicate.actor_vitals_delta.is_some()
        || feedback.text() != Some("Spell is cooling down")
        || session.actor_vitals().is_none_or(|v| v.mana != paid.value.mana || v.soul != paid.value.soul)
    {
        return Err(format!("Challenge cooldown did not give a resource-free typed refusal: {duplicate:?}").into());
    }
    Ok((cast.command_id, cast.result_server_sequence, paid.value))
}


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
    challenge_index_for_session(client.session_mut())
}

fn challenge_index_for_session<S: SessionStream>(session: &Session<S>) -> TestResult<NonZeroU32> {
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
    let capture_files = CAPTURE_FILES;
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
    challenge_index(&mut caster)?;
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
    // Admit at the cast tile so the tape contains one authentic join and only
    // the two player spell commands needed by the offline replay.
    full_e2ef5::with_observer_liveness(&mut victim, wait_out_of_fight(&mut caster)).await?;
    let staged = caster.world_spatial().actor_position;
    let previous_session = caster.join_snapshot().game_session_id;
    harness_support::asserted_logout(&mut caster, clients.url).await?;
    drop(caster);
    let capture = WireCapture::default();
    let mut caster = full_e2ef5::with_observer_liveness(
        &mut victim, capture.record(connect_character(clients, 0xd6, 0)),
    ).await?;
    if caster.join_snapshot().game_session_id == previous_session
        || caster.world_spatial().actor_position != staged
    {
        return Err("Challenge recording admission did not preserve the staged caster".into());
    }
    full_e2ef5::require_challenge_eligibility(&caster, rat, world)?;
    let rat_at = caster.world_entities().and_then(|entities| entities.get(&rat))
        .ok_or("Challenge recording admission does not see the fixture Rat")?.position;
    if rat_at.x.abs_diff(staged.x).max(rat_at.y.abs_diff(staged.y)) != 1 {
        return Err("Challenge recording admission is outside cast range".into());
    }
    let index = challenge_index(&mut caster)?;
    let caster_ref = full_e2ef5::own_entity(&caster)?;
    let peer_ref = full_e2ef5::own_entity(&victim)?;
    let (peer_sequence, peer_health) = full_e2ef5::hit_baseline(&victim)?;
    let inventory = caster.inventory().cloned().ok_or("Challenge inventory missing")?;
    let end = tokio::time::Instant::now() + CHALLENGE_DURATION;
    let (command_id, result_sequence, paid) = full_e2ef5::with_observer_liveness(
        &mut victim, capture.record(cast_and_assert(caster.session_mut(), index)),
    ).await?;
    let mut hit = 0;
    let mut damage = 0;
    loop {
        if tokio::time::Instant::now() >= end {
            return Err("Challenge caster damage did not reconcile within the forced interval".into());
        }
        let mut competitor_damage = 0;
        let mut competitor_hit = 0;
        full_e2ef5::observe_challenge_damage(
            victim.take_events(), peer_ref, rat, peer_sequence,
            &mut competitor_damage, &mut competitor_hit,
        )?;
        if competitor_hit != 0 || full_e2ef5::hit_baseline(&victim)?.1 != peer_health {
            return Err("Challenge competitor lost HP during the forced interval".into());
        }
        full_e2ef5::observe_challenge_damage(
            caster.take_events(), caster_ref, rat, result_sequence, &mut damage, &mut hit,
        )?;
        if hit != 0 && paid.health.checked_sub(damage) == Some(full_e2ef5::hit_baseline(&caster)?.1) {
            break;
        }
        capture.record(caster.service_liveness(Duration::from_millis(20))).await?;
        victim.service_liveness(Duration::from_millis(20)).await?;
    }
    let last_sequence = caster.last_server_sequence();
    let session = caster.join_snapshot().game_session_id;
    let (server, commands) = capture.finish()?;
    full_e2ef5::challenge_hold(&mut caster, &mut victim, rat, world, end, hit, (peer_sequence, peer_health)).await?;
    full_e2ef5::challenge_expiry(&mut caster, &mut victim, rat, world).await?;
    if caster.inventory() != Some(&inventory) {
        return Err("Challenge unexpectedly changed the caster inventory".into());
    }
    let town = route(world, tile(caster.world_spatial().actor_position)?, |at| at == TOWN)
        .ok_or("Challenge client return to town route absent")?;
    full_e2ef5::with_observer_liveness(&mut victim, walk_challenge(&mut caster, world, &town)).await?;
    full_e2ef5::with_observer_liveness(&mut victim, wait_out_of_fight(&mut caster)).await?;
    let durable_vitals = caster.actor_vitals().copied().ok_or("Challenge pre-logout vitals missing")?;
    harness_support::asserted_logout(&mut caster, clients.url).await?;
    let mut fresh = full_e2ef5::with_observer_liveness(&mut victim, connect_character(clients, 0xd7, 0)).await?;
    if fresh.join_snapshot().game_session_id == session || fresh.actor_vitals() != Some(&durable_vitals)
        || tile(fresh.world_spatial().actor_position)? != TOWN
    {
        return Err("Challenge client fresh admission changed durable vitals or position".into());
    }
    challenge_index(&mut fresh)?;
    harness_support::asserted_logout(&mut fresh, clients.url).await?;
    full_e2ef5::challenge_cleanup(&mut victim, world, clients.url).await?;
    let manifest = CaptureManifest {
        run: directory.file_name().and_then(|name| name.to_str()).ok_or("invalid capture run name")?.to_owned(),
        character: clients.characters[0],
        session: *session.as_bytes(),
        rat: rat.identity, rat_generation: rat.generation,
        caster: caster_ref.identity, caster_generation: caster_ref.generation,
        command_id, result_sequence, last_sequence,
        server_digest: capture_digest(&server), commands_digest: capture_digest(&commands),
    };
    use std::io::Write as _;
    for (name, bytes) in capture_files.into_iter().zip([server, commands, serde_json::to_vec(&manifest)?]) {
        std::fs::File::create_new(directory.join(name))?.write_all(&bytes)?;
    }
    evidence(&format!("C17D_CAST session={session:?} command_id={command_id} cast_sequence={result_sequence} damage_sequence={hit}"));
    Ok(())
}

#[cfg(test)]
mod replay_tests {
    use super::*;
    use oteryn_dev_client::native_session::{Admission, CLIENT_SUPPORTED_CAPABILITIES, read_frame};
    use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

    // An idle live connection has no EOF immediately after its final captured frame.
    struct Tape<'a>(&'a [u8]);

    impl tokio::io::AsyncRead for Tape<'_> {
        fn poll_read(
            mut self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
            buf: &mut tokio::io::ReadBuf<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            if self.0.is_empty() {
                return std::task::Poll::Pending;
            }
            let count = self.0.len().min(buf.remaining());
            buf.put_slice(&self.0[..count]);
            self.0 = &self.0[count..];
            std::task::Poll::Ready(Ok(()))
        }
    }

    fn authenticate_tape(
        manifest: &CaptureManifest, run: &str, server: &[u8], commands: &[u8],
    ) -> TestResult {
        if run.is_empty() || manifest.run != run
            || server.is_empty() || commands.is_empty()
            || manifest.server_digest != capture_digest(server)
            || manifest.commands_digest != capture_digest(commands)
        {
            return Err("Challenge capture invocation, streams or hashes do not match".into());
        }
        Ok(())
    }

    #[test]
    fn challenge_tape_rejects_stale_mixed_and_edited_inputs() -> TestResult {
        let server = b"server";
        let commands = b"commands";
        let manifest = CaptureManifest {
            run: "c17d-run-a".into(), character: [0; 16], session: [0; 16],
            caster: [0; 16], caster_generation: 1, rat: [1; 16], rat_generation: 1,
            command_id: 1, result_sequence: 1, last_sequence: 2,
            server_digest: capture_digest(server), commands_digest: capture_digest(commands),
        };
        authenticate_tape(&manifest, "c17d-run-a", server, commands)?;
        assert!(authenticate_tape(&manifest, "c17d-run-b", server, commands).is_err());
        assert!(authenticate_tape(&manifest, "c17d-run-a", b"other server", commands).is_err());
        assert!(authenticate_tape(&manifest, "c17d-run-a", server, b"other command").is_err());
        Ok(())
    }

    #[tokio::test]
    #[ignore = "requires the same invocation's live node-boot C17d capture"]
    async fn replays_live_challenge_cast() -> TestResult {
        let directory = std::path::PathBuf::from(std::env::var_os("E2E_ALL_CAPTURE_DIR")
            .ok_or("Challenge replay requires the current live capture directory")?);
        let run = std::env::var("E2E_ALL_C17D_RUN")?;
        if directory.file_name().and_then(|value| value.to_str()) != Some(&run) {
            return Err("Challenge capture directory does not match the invocation".into());
        }
        let [server, commands, manifest] = CAPTURE_FILES.map(|name| std::fs::read(directory.join(name)));
        let (server, commands) = (server?, commands?);
        let manifest: CaptureManifest = serde_json::from_slice(&manifest?)?;
        authenticate_tape(&manifest, &run, &server, &commands)?;

        let mut incoming = Tape(&server);
        let mut outgoing = Vec::new();
        let rat = EntityRef { identity: manifest.rat, generation: manifest.rat_generation };
        let caster = EntityRef { identity: manifest.caster, generation: manifest.caster_generation };
        {
            let stream = tokio::io::join(&mut incoming, &mut outgoing);
            let mut session = Session::admit(stream, Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: crate::foundation::CharacterId::decode(&manifest.character)?,
                admission_material: b"offline Challenge replay",
                client_build_id: "oteryn-dev-client/world-qualification",
                supported_capabilities: CLIENT_SUPPORTED_CAPABILITIES,
                deadline: Duration::from_secs(2),
            }).await?;
            if session.join_snapshot().game_session_id.as_bytes() != &manifest.session {
                return Err("Challenge tape admitted the wrong game session".into());
            }
            let entities = session.world_entities().ok_or("Challenge replay entities absent")?;
            if entities.own_identity() != &caster.identity || entities.get(&caster).is_none()
                || entities.get(&rat).is_none()
            {
                return Err("Challenge tape is missing the admitted caster or exact Rat".into());
            }
            let index = challenge_index_for_session(&session)?;
            let (command_id, result_sequence, paid) = cast_and_assert(&mut session, index).await?;
            if (command_id, result_sequence) != (manifest.command_id, manifest.result_sequence) {
                return Err("Challenge replay cast did not match the captured command".into());
            }
            session.service_liveness(Duration::from_millis(100)).await?;
            let mut damage = 0;
            let mut hit = 0;
            full_e2ef5::observe_challenge_damage(
                session.take_events(), caster, rat, result_sequence, &mut damage, &mut hit,
            )?;
            if hit == 0 || paid.health.checked_sub(damage) != session.actor_vitals().map(|v| v.health)
                || session.last_server_sequence() != manifest.last_sequence
            {
                return Err("Challenge replay damage, health or sequence did not reconcile".into());
            }
        }
        let mut sent = outgoing.as_slice();
        read_frame(&mut sent).await?; // omit the grant-bearing Bootstrap from comparison
        if !incoming.0.is_empty() || sent != commands.as_slice() {
            return Err("Challenge replay did not consume the original stream or produce the original commands".into());
        }
        Ok(())
    }
}
