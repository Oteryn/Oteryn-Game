//! Capture the fresh equipped admission and its actual spell exchange for the client replay.

use super::*;
use oteryn_dev_client::native_session::{Admission, Session, SessionStream};
use oteryn_dev_client::{EntityKind, EntityRef, SessionEvent};
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::actor_spell::ActorVitals;
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellTarget};
use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
use oteryn_protocol_oteryn::item_view::{
    EquipmentSlot, ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome,
};
use oteryn_protocol_oteryn::weapon_proficiency as proficiency;
use oteryn_protocol_oteryn::world_spatial::ActorPosition;
use std::io::{self, Write};
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

// The whole qualification tree is test-only (lib.rs); the D295 gate needs the load gated too.
#[cfg(test)]
#[path = "../../../../../tools/qualification/c12_frame_capture.rs"]
pub(super) mod frame_capture;

const COMMAND_BUDGET: Duration = Duration::from_secs(8);

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let received = Arc::new(Mutex::new(Vec::new()));
    let result = verdict::indexed_timeout(
        Duration::from_secs(1100),
        verdict::observe(capture(clients, Arc::clone(&received))),
    )
    .await
    .unwrap_or_else(|_| Err("C12.client capture deadline=1100s".into()));
    match result {
        Ok(()) => evidence("e2e_capture scenario=C12.client status=CAPTURED"),
        Err(error) => {
            if let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
                let saved = received
                    .lock()
                    .map_err(|_| "C12 failure capture lock unavailable".into())
                    .and_then(|bytes| {
                        write_failed_capture(Path::new(&root), &bytes, &error.to_string())
                    });
                match saved {
                    Ok(()) => evidence(
                        "C12_FAILED_CAPTURE file=c12-capture-status.json wire=c12-failed-wire.bin",
                    ),
                    Err(save_error) => {
                        evidence(&format!("C12_FAILED_CAPTURE save_error={save_error}"))
                    }
                }
            }
            evidence(&format!(
                "e2e_all scenario=C12.client status=FAIL evidence={error}"
            ));
        }
    }
}

fn require_purchase_balance(purchase: u64, reloaded: u64) -> TestResult {
    if purchase != reloaded {
        return Err(format!(
            "C12 purchase balance changed after relog: purchased={purchase} reloaded={reloaded}"
        )
        .into());
    }
    Ok(())
}

#[test]
fn c12_purchase_balance_rejects_a_refunded_debit() -> TestResult {
    require_purchase_balance(100, 100)?;
    assert!(require_purchase_balance(100, 20_100).is_err());
    Ok(())
}

async fn capture(clients: &SeamClients<'_>, received: Arc<Mutex<Vec<u8>>>) -> TestResult {
    let setup = full_row_c12::prepare_client_capture(clients).await?;
    capture_cast(clients, received, setup, None, "C12.client").await
}

pub(super) async fn capture_full(
    clients: &SeamClients<'_>,
    setup: full_row_c12::ClientCaptureSetup,
    target: EntityRef,
) -> TestResult {
    capture_cast(
        clients,
        Arc::new(Mutex::new(Vec::new())),
        setup,
        Some(target),
        "C12.full",
    )
    .await
}

async fn capture_cast(
    clients: &SeamClients<'_>,
    received: Arc<Mutex<Vec<u8>>>,
    setup: full_row_c12::ClientCaptureSetup,
    existing_target: Option<EntityRef>,
    scenario: &str,
) -> TestResult {
    use full_row_c12::hex_bytes;

    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("C12 capture directory absent")?;
    let mut root = Path::new(&root).canonicalize()?;
    if scenario == "C12.full" {
        root.push("c12-full");
        std::fs::create_dir(&root)?;
    }
    let full_row_c12::ClientCaptureSetup {
        accounts,
        characters,
        definition,
        route,
        previous,
        position: prior_position,
        purchase_balance,
        purchased_instance,
    } = setup;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let grant = platform_row_grant(clients, 1).await?;
    let stream = connector(clients.certificate, &EXACT)?
        .connect(
            ServerName::try_from("localhost")?,
            TcpStream::connect(clients.address).await?,
        )
        .await?;
    let item_pin = full_row_c12::item_dictionary_pin(clients)?;
    let item_refs = item_pin.sorted_refs()?;
    let sent = Arc::new(Mutex::new(Vec::new()));
    let mut session = Session::admit(
        WireCapture {
            stream,
            received: Arc::clone(&received),
            sent: Arc::clone(&sent),
        },
        Admission {
            appearance_items: Some(oteryn_dev_client::AppearanceItemDictionary {
                content_generation: item_pin.generation,
                definition_refs: &item_refs,
            }),
            schema_revision: 1,
            character_id: CharacterId::decode(&characters[1])?,
            admission_material: grant.as_bytes(),
            client_build_id: "oteryn-dev-client/world-qualification",
            supported_capabilities: oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES,
            deadline: Duration::from_secs(20),
        },
    )
    .await?;
    let id = session.join_snapshot().game_session_id;
    let inventory = session.inventory().ok_or("C12 fresh inventory absent")?;
    if id == previous || !frame_capture::equipped(inventory, definition) {
        return Err("C12 fresh admission requires one equipped Fist and a vacant off hand".into());
    }
    if tile(session.world_spatial().actor_position)? != prior_position {
        return Err("C12.client old position was not retained across relog".into());
    }
    evidence("C12_CLIENT_EQUIPPED item=50271 right_hand_count=1 fresh_session=true");
    full_row_c12::require_current_premium(&mut session).await?;
    full_row_c12::require_fists_damage_perks(clients).await?;
    let spell = spell_index(&session, "exori nia")?;
    let builder = spell_index(&session, "exori infir pug")?;
    let mut traveled = String::new();
    for (direction, expected) in route {
        let before = tile(session.world_spatial().actor_position)?;
        let step = session.step(direction).await.inspect_err(|error| {
            evidence(&format!("C12_CLIENT_STEP_ERROR from={before:?} expected={expected:?} direction={direction:?} error={error}"));
        })?;
        let actual = tile(session.world_spatial().actor_position)?;
        harness_support::route_step_reply(&step, before, expected, actual, || {
            full_row_c12::session_route_occupants(&session, expected)
        })?;
        traveled.push(char::from(b'0' + direction as u8));
        verdict::Harness::global().progress("client-hunt");
        session
            .service_liveness_discarding_events(Duration::from_millis(u64::from(step.step_wait_ms)))
            .await
            .inspect_err(|error| {
                evidence(&format!(
                    "C12_CLIENT_STEP_LIVENESS_ERROR at={actual:?} command={} error={error}",
                    step.command_id
                ));
            })?;
    }
    let position = session.world_spatial().actor_position;
    let target = match existing_target {
        Some(target) => target,
        None => full_row_c12::client_fixture_target(&mut session).await?,
    };
    let own = select_target(&mut session, target, position).await?;
    let attack_id = session.next_command_id() - 1;
    let builder_start = wire_boundary(&received)?;
    let builder_sequence = session.last_server_sequence();
    let builder_damage =
        build_harmony(&mut session, own, target, position, builder, 0, false).await?;
    let before_sequence = session.last_server_sequence();
    let before_bytes = wire_boundary(&received)?;
    let mut cast = cast_checked(
        &mut session,
        own,
        target,
        position,
        spell,
        1,
        full_row_c12::SELECTED_BPS,
    )
    .await?;
    let clear_start = wire_boundary(&received)?;
    let clear_sequence = session.last_server_sequence();
    let (bytes, logout_start, logout_sequence, mut fresh) = verify_post_cast_relog(
        session, clients, id, &received, &mut cast, own, target, spell,
    )
    .await?;

    let CheckedCast {
        command,
        sequence,
        result_sequence,
        vitals,
        mana_before: before,
        damage,
        damage_before,
        damage_augmented,
        damage_critical,
        ..
    } = cast;
    let session_id = hex_bytes(id.as_bytes());
    let target_identity = hex_bytes(&target.identity);
    let earlier = hex_bytes(previous.as_bytes());
    let traveled = if traveled.is_empty() { "-" } else { &traveled };
    let expected = format!(
        "{}\n{session_id} {earlier} {command} {result_sequence} {sequence} {attack_id} {spell} {target_identity} {target_generation} {definition} {before} {health} {max_health} {mana} {max_mana} {soul} {harmony} {serene} {damage} {damage_before} {damage_augmented} {damage_critical} {before_sequence} {before_bytes} {builder} {builder_damage} {builder_start} {builder_sequence} {clear_start} {clear_sequence} {logout_start} {logout_sequence} {traveled} {x} {y} {floor}\n",
        root.display(),
        target_generation = target.generation,
        health = vitals.health,
        max_health = vitals.max_health,
        mana = vitals.mana,
        max_mana = vitals.max_mana,
        soul = vitals.soul,
        harmony = vitals.harmony,
        serene = u8::from(vitals.serene),
        x = position.x,
        y = position.y,
        floor = position.floor,
    );
    let frames = frame_capture::envelopes(&bytes, id)
        .map_err(|error| error as Box<dyn std::error::Error>)?;
    let frames = serde_json::to_vec(&frames)?;
    use sha2::{Digest, Sha256};
    let item_dictionary = serde_json::to_vec(&item_pin)?;
    // Release the capture lock before the awaited durable checks below.
    let commands = {
        let sent = sent
            .lock()
            .map_err(|_| "C12 outgoing capture lock unavailable")?;
        frame_capture::command_frames(&sent)
            .map_err(|error| error as Box<dyn std::error::Error>)?
            .concat()
    };
    let status =
        serde_json::to_vec(&serde_json::json!({"scenario": scenario, "status": "CAPTURED"}))?;
    for (name, data) in [
        ("c12-item-dictionary.json", item_dictionary.as_slice()),
        ("c12-wire.bin", bytes.as_slice()),
        ("c12-client-wire.bin", commands.as_slice()),
        ("c12-frames.json", frames.as_slice()),
        ("c12-expected.txt", expected.as_bytes()),
        ("c12-capture-status.json", status.as_slice()),
    ] {
        write_packet(&root, name, data)?;
        let digest = Sha256::digest(data);
        evidence(&format!(
            "C12_CAPTURE_FILE scenario={scenario} name={name} sha256={}",
            hex_bytes(&digest)
        ));
    }
    evidence(&format!(
        "C12_CAPTURE session={session_id} command={command} result_sequence={result_sequence} delta_sequence={sequence}"
    ));

    evidence("C12_CAPTURE_STAGE durable_controls");
    if !frame_capture::equipped(
        fresh.inventory().ok_or("C12 successor inventory absent")?,
        definition,
    ) {
        return Err("C12 successor lost equipped Fists or has an occupied off hand".into());
    }
    if full_row_c12::durable_purchase(clients, purchase_balance).await? != purchased_instance {
        return Err("C12.client relog changed the purchased Fists item instance".into());
    }
    let reloaded_balance = full_e2ef7::player_gold(&mut fresh).await?;
    require_purchase_balance(purchase_balance, reloaded_balance)?;
    evidence(&format!(
        "C12_CLIENT_PURCHASE_BALANCE purchased={purchase_balance} reloaded={reloaded_balance}"
    ));
    full_row_c12::require_fists_damage_perks(clients).await?;
    let catalyst = provisioning::item_reference(
        &provisioning::item_index()?,
        full_row_c12::GREATER_PROFICIENCY_CATALYST,
    )?;
    require_consumed_catalyst(fresh.session_mut(), catalyst)?;
    require_fists_browse(fresh.session_mut(), definition, SELECTED_DAMAGE_PERKS).await?;
    evidence(
        "C12_CLIENT_PROFICIENCY_BROWSE fresh_session=true level=3 xp=100000 perks=1,3 catalyst=absent",
    );
    let fresh_spell = spell_index(fresh.session_mut(), "exori nia")?;
    let fresh_builder = spell_index(fresh.session_mut(), "exori infir pug")?;
    let fresh_own = select_target(fresh.session_mut(), target, position).await?;
    build_harmony(
        fresh.session_mut(),
        fresh_own,
        target,
        position,
        fresh_builder,
        0,
        true,
    )
    .await?;
    let mut durable_cast = cast_checked(
        fresh.session_mut(),
        fresh_own,
        target,
        position,
        fresh_spell,
        1,
        full_row_c12::SELECTED_BPS,
    )
    .await?;
    // Once the two-second attack group ends, the eight-second spell cooldown still applies.
    fresh
        .service_liveness(cooldown_remaining(durable_cast.accepted_at, 2_000))
        .await?;
    require_cooldown(fresh.session_mut(), fresh_spell).await?;
    fresh
        .service_liveness(cooldown_remaining(durable_cast.accepted_at, 8_000))
        .await?;
    collect_hits(
        &fresh.take_events(),
        fresh_own,
        target,
        fresh_spell,
        &mut durable_cast.hits,
    )?;
    durable_cast.verify_hits()?;
    evidence(&format!(
        "C12_CLIENT_DURABLE_AUGMENT xp=100000 perks=1,3 augment_bps=1600 damage={}",
        durable_cast.damage
    ));
    let handle = fresh
        .inventory()
        .and_then(|inventory| {
            inventory
                .equipment
                .iter()
                .find(|entry| entry.slot == EquipmentSlot::RightHand)
        })
        .ok_or("C12 equipped Fists handle missing")?
        .item
        .handle;
    let moved = fresh
        .move_item(&ItemMoveIntent {
            source: handle,
            destination: ItemMoveDestination::MainBackpack,
        })
        .await?;
    if moved.outcome != ItemMoveOutcome::Moved || moved.status != CommandStatus::Accepted {
        return Err(format!("C12 unequip failed on first attempt: {moved:?}").into());
    }
    let until = tokio::time::Instant::now() + COMMAND_BUDGET;
    while !frame_capture::carried(
        fresh
            .inventory()
            .ok_or("C12 unequipped inventory missing")?,
        definition,
    ) {
        if tokio::time::Instant::now() >= until {
            return Err("C12 control cast requires one copy of the weapon in the backpack".into());
        }
        fresh.service_liveness(Duration::from_millis(25)).await?;
        fresh.take_events();
    }
    // The unequipped control uses the same selected creature in the same session.
    build_harmony(
        fresh.session_mut(),
        fresh_own,
        target,
        position,
        fresh_builder,
        0,
        false,
    )
    .await?;
    let mut baseline = cast_checked(
        fresh.session_mut(),
        fresh_own,
        target,
        position,
        fresh_spell,
        1,
        0,
    )
    .await?;
    fresh
        .service_liveness(cooldown_remaining(baseline.accepted_at, 8_000))
        .await?;
    collect_hits(
        &fresh.take_events(),
        fresh_own,
        target,
        fresh_spell,
        &mut baseline.hits,
    )?;
    baseline.verify_hits()?;
    evidence(&format!(
        "C12_CLIENT_UNEQUIPPED command={} damage={} augment_bps=0 harmony=1->0",
        baseline.command, baseline.damage
    ));

    let world = load_world(
        std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?,
        &serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    full_row_c12::equip_right(&mut fresh, definition).await?;
    let mut fresh = verify_individual_perks(
        fresh, clients, world, definition, catalyst, target, position,
    )
    .await?;
    full_row_c12::logout(&mut fresh, clients.url, false).await?;

    Ok(())
}

pub(super) fn cooldown_remaining(accepted_at: tokio::time::Instant, cooldown_ms: u64) -> Duration {
    // The server owner clock is process-local. Acceptance follows publication, so
    // elapsed time since receipt is a lower bound on elapsed server cooldown time.
    Duration::from_millis(cooldown_ms).saturating_sub(accepted_at.elapsed())
}

fn wire_boundary(received: &Mutex<Vec<u8>>) -> TestResult<usize> {
    Ok(received
        .lock()
        .map_err(|_| "C12 capture lock unavailable")?
        .len())
}

pub(super) async fn verify_individual_perks(
    mut fresh: oteryn_dev_client::DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    definition: NonZeroU32,
    catalyst: NonZeroU32,
    target: EntityRef,
    position: ActorPosition,
) -> TestResult<oteryn_dev_client::DevClientSession> {
    let combat_tile = tile(position)?;
    let target_tile = TilePos {
        y: combat_tile
            .y
            .checked_sub(1)
            .ok_or("C12 target tile overflow")?,
        ..combat_tile
    };
    let is_protection_zone = |at: TilePos| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|tile| tile.protection_zone())
    };
    if is_protection_zone(combat_tile) {
        return Err("C12 refusal must be attempted outside a protection zone".into());
    }
    let mut perks = SELECTED_DAMAGE_PERKS;
    for level in [0, 2] {
        require_perk_reply(
            fresh.session_mut(),
            definition,
            level,
            None,
            proficiency::SelectPerkResult::NotInProtectionZone,
            perks,
        )
        .await?;
    }
    full_row_c12::require_fists_damage_perks(clients).await?;
    evidence("C12_CLIENT_PERK_CLEAR_REFUSED reason=NotInProtectionZone perks=1,3");
    let to_protection_zone = route_avoiding(world, combat_tile, is_protection_zone, |at| {
        at != target_tile
    })
    .ok_or("C12 no authored route to a protection zone")?;
    for (changes, active_level) in [
        (&[(0, None)][..], 3),
        (&[(0, Some(0)), (2, None)][..], 1),
        (&[(0, None)][..], 0),
    ] {
        let clear = fresh.session_mut().attack_target(None).await?;
        require_mechanic_acceptance(clear.status, "C12.client clear target before perk changes")?;
        if clear.disposition != AttackIntentDisposition::Ok {
            return Err(format!("C12.client clear target failed: {clear:?}").into());
        }
        full_row_c12::wait_combat_target(&mut fresh, None).await?;
        full_row_c12::walk_exact_route(&mut fresh, world, &to_protection_zone).await?;
        let protection_tile = tile(fresh.world_spatial().actor_position)?;
        if !is_protection_zone(protection_tile) {
            return Err("C12 perk control did not reach a protection zone".into());
        }
        for &(level, perk) in changes {
            perks[usize::from(level)] = perk;
            require_perk_reply(
                fresh.session_mut(),
                definition,
                level,
                perk,
                proficiency::SelectPerkResult::Accepted,
                perks,
            )
            .await?;
        }
        if active_level == 0 {
            require_fists_browse(fresh.session_mut(), definition, [None; 4]).await?;
            let previous = fresh.join_snapshot().game_session_id;
            full_row_c12::logout(&mut fresh, clients.url, false).await?;
            drop(fresh);
            fresh = full_row_c12::connect_c12_character(clients).await?;
            if fresh.join_snapshot().game_session_id == previous
                || tile(fresh.world_spatial().actor_position)? != protection_tile
            {
                return Err("C12 perk removal requires a fresh admission at the saved tile".into());
            }
            require_fists_browse(fresh.session_mut(), definition, [None; 4]).await?;
            require_consumed_catalyst(fresh.session_mut(), catalyst)?;
            evidence(
                "C12_CLIENT_PERKS_CLEARED fresh_session=true xp=100000 perks=none catalyst=absent",
            );
        }
        let back_to_target = route_avoiding(
            world,
            protection_tile,
            |at| at == combat_tile,
            |at| at != target_tile,
        )
        .ok_or("C12 no authored route back to the same combat tile")?;
        full_row_c12::walk_exact_route(&mut fresh, world, &back_to_target).await?;
        if !frame_capture::equipped(
            fresh
                .inventory()
                .ok_or("C12 equipped control inventory absent")?,
            definition,
        ) {
            return Err(
                "C12 proficiency control requires the Fists equipped and off hand vacant".into(),
            );
        }
        let own = select_target(fresh.session_mut(), target, position).await?;
        let spell = spell_index(fresh.session_mut(), "exori nia")?;
        let builder = spell_index(fresh.session_mut(), "exori infir pug")?;
        // A five-Harmony roll makes each 4% contribution observable after rounding.
        let harmony = if active_level == 0 { 1 } else { 5 };
        for before in 0..harmony {
            build_harmony(
                fresh.session_mut(),
                own,
                target,
                position,
                builder,
                before,
                false,
            )
            .await?;
        }
        // The Fists stay equipped, so their own augment remains without any perk.
        let bps = full_row_c12::AUGMENT_BPS
            + if active_level == 0 {
                0
            } else {
                full_row_c12::PERK_BPS
            };
        let mut control = cast_checked(
            fresh.session_mut(),
            own,
            target,
            position,
            spell,
            harmony,
            bps,
        )
        .await?;
        fresh
            .service_liveness(cooldown_remaining(control.accepted_at, 8_000))
            .await?;
        collect_hits(&fresh.take_events(), own, target, spell, &mut control.hits)?;
        control.verify_hits()?;
        evidence(&format!(
            "C12_CLIENT_PERK_CONTROL active_level={active_level} augment_bps={bps} command={} damage={}",
            control.command, control.damage
        ));
    }

    Ok(fresh)
}

fn spell_index<S: SessionStream>(session: &Session<S>, words: &str) -> TestResult<NonZeroU32> {
    let catalog = session
        .spell_catalog()?
        .ok_or("C12 spell catalogue absent")?;
    catalog
        .entries
        .iter()
        .find(|entry| entry.words == words && entry.available && entry.rune_item.is_none())
        .and_then(|entry| NonZeroU32::new(entry.cast_index))
        .ok_or_else(|| format!("C12 available spell absent: {words}").into())
}

fn check_target<S: SessionStream>(
    session: &Session<S>,
    target: EntityRef,
    position: ActorPosition,
) -> TestResult {
    let origin = session.world_spatial().actor_position;
    let actual = session
        .world_entities()
        .and_then(|entities| entities.get(&target))
        .ok_or("C12 selected target absent immediately before CAST")?
        .position;
    if !frame_capture::exact_target(origin, actual, position)
        || session.combat_state().and_then(|state| state.target) != Some(target)
    {
        return Err(format!("C12 exact north attack target required: origin={origin:?} target={actual:?} expected_origin={position:?}").into());
    }
    Ok(())
}

async fn select_target<S: SessionStream>(
    session: &mut Session<S>,
    target: EntityRef,
    position: ActorPosition,
) -> TestResult<EntityRef> {
    let entities = session
        .world_entities()
        .ok_or("C12 entity projection absent")?;
    let own = entities
        .iter()
        .find(|entry| entry.entity.identity == *entities.own_identity())
        .ok_or("C12 caster entity absent")?
        .entity;
    if session
        .combat_state()
        .ok_or("C12 combat state absent")?
        .target
        .is_some()
    {
        return Err("C12 combat target already set".into());
    }
    let attack = session.attack_target(Some(&target)).await?;
    require_mechanic_acceptance(attack.status, "C12.client ATTACK")?;
    if attack.disposition != AttackIntentDisposition::Ok {
        return Err(format!("C12.client attack reply={attack:?}").into());
    }
    let until = tokio::time::Instant::now() + COMMAND_BUDGET;
    while session.combat_state().and_then(|state| state.target) != Some(target) {
        if tokio::time::Instant::now() >= until {
            return Err("C12 attack target change not served".into());
        }
        session
            .service_liveness_discarding_events(Duration::from_millis(25))
            .await?;
    }
    check_target(session, target, position)?;
    Ok(own)
}

pub(super) fn collect_hits(
    events: &[SessionEvent],
    own: EntityRef,
    target: EntityRef,
    spell: NonZeroU32,
    hits: &mut Vec<u64>,
) -> TestResult {
    for event in events {
        if let SessionEvent::Presentation(delta) = event {
            frame_capture::attributed_hits(&delta.value, own, target, spell.get(), hits)?;
        }
    }
    Ok(())
}

pub(super) async fn build_harmony<S: SessionStream>(
    session: &mut Session<S>,
    own: EntityRef,
    target: EntityRef,
    position: ActorPosition,
    spell: NonZeroU32,
    harmony_before: u32,
    probe_cooldown: bool,
) -> TestResult<u64> {
    check_target(session, target, position)?;
    let before = *session
        .actor_vitals()
        .ok_or("C12 builder pre-state missing")?;
    if before.harmony != harmony_before {
        return Err(format!("C12 Swift Jab requires Harmony {harmony_before} before cast").into());
    }
    let path = PathBuf::from(required("NODE_BOOT_CAST_EVIDENCE_LOG")?);
    let offset = std::fs::metadata(&path)?.len();
    session.take_events();
    let sent_at = tokio::time::Instant::now();
    let reply = session
        .cast_spell(spell, SpellTarget::AttackTarget, true)
        .await?;
    let accepted_at = tokio::time::Instant::now();
    require_mechanic_acceptance(reply.status, "C12.client Swift Jab")?;
    let delta = reply
        .actor_vitals_delta
        .ok_or("C12 Swift Jab vitals missing")?;
    let mut events = session.take_events();
    let mana_before = frame_capture::mana_before_cast(
        events.iter().filter_map(|event| match event {
            SessionEvent::ActorVitals(update) => Some((update.server_sequence, update.value.mana)),
            _ => None,
        }),
        before.mana,
        before.max_mana,
        delta.server_sequence,
    )
    .ok_or("C12 unexpected mana change before Swift Jab")?;
    if reply.disposition != SpellCastDisposition::Cast
        || delta.value.harmony != harmony_before + 1
        || mana_before.checked_sub(3) != Some(delta.value.mana)
    {
        return Err(format!(
            "C12 Swift Jab expected 3 mana and Harmony {harmony_before} -> {}, observed mana={mana_before}->{} Harmony={}",
            harmony_before + 1, delta.value.mana, delta.value.harmony
        ).into());
    }
    // Swift Jab's authored attack-group cooldown is two seconds.
    let cast_clock = owner_cast_clock(session, &mut events, spell, 2_000, sent_at).await?;
    let mut hits = Vec::new();
    collect_hits(&events, own, target, spell, &mut hits)?;
    if probe_cooldown {
        require_cooldown(session, spell).await?;
    }
    session
        .service_liveness(cooldown_remaining(accepted_at, 2_000))
        .await?;
    let trailing = session.take_events();
    collect_hits(&trailing, own, target, spell, &mut hits)?;
    events.extend(trailing);
    if !validate_client_cast_timers(session, &events, spell, 2_000, cast_clock)? {
        return Err("C12 Swift Jab cooldown projection missing".into());
    }
    let damage = committed_damage(session, target, reply.command_id, &path, offset, 0)?.committed;
    if !frame_capture::exact_hit(&hits, damage) {
        return Err(format!(
            "C12 Swift Jab expected one unaugmented hit of {damage}, observed {hits:?}"
        )
        .into());
    }
    Ok(damage)
}

/// Exercise the original authored hunt before the isolated damage controls.
pub(super) async fn cast_at_authored_spawn<S: SessionStream>(
    session: &mut Session<S>,
    bps: u64,
    spawn_wait: Duration,
) -> TestResult {
    // The authored route just descended a floor. STEP pacing does not cover stairhop exhaust.
    let floor_exhaust = Duration::from_micros(oteryn_gameplay_spell_rules::cast::STAIRHOP_MICROS);
    evidence(&format!(
        "C12_CLIENT_AUTHORED_CAST_WAIT reason=stairhop wait_ms={}",
        floor_exhaust.as_millis()
    ));
    session
        .service_liveness_discarding_events(floor_exhaust)
        .await?;
    let deadline = tokio::time::Instant::now() + spawn_wait;
    evidence(&format!(
        "C12_AUTHORED_SPAWN_WAIT tile=32294,32333,8 budget_ms={}",
        spawn_wait.as_millis()
    ));
    let target = loop {
        let visible = session
            .world_entities()
            .ok_or("C12 authored entity projection absent")?;
        // A creature respawns beside an occupied point and steps while it hunts, so the authored
        // Tarantula is the one within melee reach of the cast tile 32295,32334, nearest its spawn.
        let nearest = visible
            .iter()
            .filter(|entry| {
                entry.kind == EntityKind::Creature
                    && entry.position.x.abs_diff(32295) <= 1
                    && entry.position.y.abs_diff(32334) <= 1
                    && entry.position.floor == 8
                    && entry.display_name.is_some_and(|name| {
                        name.as_str()
                            .is_ok_and(|n| n == full_row_c12::CLIENT_TARGET_NAME)
                    })
            })
            .min_by_key(|entry| {
                entry
                    .position
                    .x
                    .abs_diff(32294)
                    .max(entry.position.y.abs_diff(32333))
            })
            .map(|entry| entry.entity);
        if let Some(entity) = nearest {
            break entity;
        }
        if tokio::time::Instant::now() >= deadline {
            let seen = visible
                .iter()
                .filter(|entry| entry.kind == EntityKind::Creature)
                .map(|entry| (entry.position, entry.entity))
                .collect::<Vec<_>>();
            return Err(format!(
                "C12 Tarantula absent beside the original authored spawn after {}ms; creatures={seen:?}",
                spawn_wait.as_millis()
            )
            .into());
        }
        session
            .service_liveness_discarding_events(Duration::from_millis(50))
            .await?;
        verdict::Harness::global().progress("authored-spawn-observation");
    };
    let own = session
        .world_entities()
        .and_then(|entities| {
            entities
                .iter()
                .find(|entry| entry.entity.identity == *entities.own_identity())
        })
        .ok_or("C12 authored caster absent")?
        .entity;
    let spell = spell_index(session, "exori nia")?;
    let attack = session.attack_target(Some(&target)).await?;
    require_mechanic_acceptance(attack.status, "C12 authored Tarantula target")?;
    if attack.disposition != AttackIntentDisposition::Ok {
        return Err(format!("C12 authored Tarantula target failed: {attack:?}").into());
    }
    let before = *session
        .actor_vitals()
        .ok_or("C12 authored cast pre-state missing")?;
    let path = PathBuf::from(required("NODE_BOOT_CAST_EVIDENCE_LOG")?);
    let offset = std::fs::metadata(&path)?.len();
    session.take_events();
    let command = session.next_command_id();
    let sent_at = tokio::time::Instant::now();
    let outcome = tokio::time::timeout(
        COMMAND_BUDGET,
        session.cast_spell(spell, SpellTarget::AttackTarget, true),
    )
    .await
    .map_err(|_| format!("C12 authored Tarantula cast exchange timed out: command={command}"))?
    .map_err(|error| {
        format!("C12 authored Tarantula cast exchange failed: command={command} error={error:?}")
    })?;
    evidence(&format!(
        "C12_CLIENT_AUTHORED_CAST_RECEIPT command={command} status={:?} disposition={:?} mana_before={}",
        outcome.status, outcome.disposition, before.mana
    ));
    if outcome.status != CommandStatus::Accepted
        || outcome.disposition != SpellCastDisposition::Cast
    {
        let target_position = session
            .world_entities()
            .and_then(|entities| entities.get(&target))
            .map(|entry| entry.position);
        return Err(format!(
            "C12 authored Tarantula cast failed: {outcome:?}; target={target:?} projected_position={target_position:?} before={before:?}"
        )
        .into());
    }
    let update = outcome
        .actor_vitals_delta
        .as_ref()
        .ok_or("C12 authored cast vitals missing")?;
    let mut events = session.take_events();
    let mana = frame_capture::mana_before_cast(
        events.iter().filter_map(|event| match event {
            SessionEvent::ActorVitals(update) => Some((update.server_sequence, update.value.mana)),
            _ => None,
        }),
        before.mana,
        before.max_mana,
        update.server_sequence,
    );
    if mana.and_then(|mana| mana.checked_sub(50)) != Some(update.value.mana)
        || update.value.harmony != 0
    {
        return Err(
            format!("C12 authored cast did not commit its 50 mana debit: {outcome:?}").into(),
        );
    }
    let marker = damage_marker(session, target, outcome.command_id);
    let damage = full_row_c12::committed_authored_damage(
        &path,
        offset,
        &marker,
        bps,
        full_row_c12::held_element(session.inventory())?,
    )?;
    let id = full_row_c12::hex_bytes(session.join_snapshot().game_session_id.as_bytes());
    full_row_c12::verify_harmony_evidence(
        &path,
        offset,
        &id,
        outcome.command_id,
        &target,
        before.harmony,
        &damage,
    )?;
    let clock = owner_cast_clock(session, &mut events, spell, 8_000, sent_at).await?;
    let mut hits = Vec::new();
    collect_authored_hits(&events, own, target, spell, &mut hits)?;
    let mut timers = validate_client_cast_timers(session, &events, spell, 8_000, clock)?;
    let until = tokio::time::Instant::now() + COMMAND_BUDGET;
    while let Some(remaining) = until.checked_duration_since(tokio::time::Instant::now()) {
        session
            .service_liveness(remaining.min(Duration::from_millis(100)))
            .await?;
        let trailing = session.take_events();
        timers |= validate_client_cast_timers(session, &trailing, spell, 8_000, clock)?;
        collect_authored_hits(&trailing, own, target, spell, &mut hits)?;
    }
    if !timers {
        return Err("C12 authored cast cooldown projection missing".into());
    }
    let publication =
        format!("SEAM_EVIDENCE c12_cast_publication session={id} command={command} after=");
    use std::io::{BufRead, Seek, SeekFrom};
    let mut log = std::fs::File::open(&path)?;
    log.seek(SeekFrom::Start(offset))?;
    let mut window = None;
    for line in std::io::BufReader::new(log).lines() {
        let line = line?;
        if let Some(fields) = line.strip_prefix(&publication) {
            let (after, through) = fields
                .split_once(" through=")
                .ok_or("invalid cast publication range")?;
            if window
                .replace((after.parse::<u64>()?, through.parse::<u64>()?))
                .is_some()
            {
                return Err("duplicate C12 cast publication receipt".into());
            }
        }
    }
    let (after, through) = window.ok_or("missing C12 cast publication receipt")?;
    let [(sequence, hit)] = hits.as_slice() else {
        return Err(
            format!("C12 command {command} expected one attributed frame, got {hits:?}").into(),
        );
    };
    if *sequence <= after || *sequence > through || after < outcome.result_server_sequence {
        return Err(format!("C12 command {command} presentation sequence={sequence} outside its publication ({after}, {through}]").into());
    }
    full_row_c12::verify_cast_hits(target, command, *sequence, &[*hit], damage.committed)?;
    evidence("C12_CLIENT_AUTHORED_CAST spawn=32294,32333,-8 cast=32295,32334,-8 mana_debit=50");
    Ok(())
}

fn collect_authored_hits(
    events: &[SessionEvent],
    own: EntityRef,
    target: EntityRef,
    spell: NonZeroU32,
    hits: &mut Vec<(u64, u64)>,
) -> TestResult {
    use oteryn_protocol_oteryn::presentation::PresentationEventKind;
    for event in events {
        let SessionEvent::Presentation(delta) = event else {
            continue;
        };
        let attributed_batch = delta.value.iter().any(|event| {
            matches!(
                event.kind, PresentationEventKind::SpellWords { caster, spell: cue, .. }
                    if caster == own && cue == spell.get()
            )
        });
        let relevant: Vec<_> = delta
            .value
            .iter()
            .filter(|event| match event.kind {
                PresentationEventKind::ValueText {
                    target: victim,
                    attacker,
                    ..
                } => {
                    // The weapon swing of the attack order hits the same target without a spell cue.
                    // It is not the cast; a cast without its cue still fails, as no hit is left.
                    attributed_batch || (victim == target && attacker != Some(own))
                }
                _ => true,
            })
            .copied()
            .collect();
        let mut values = Vec::new();
        frame_capture::attributed_hits(&relevant, own, target, spell.get(), &mut values)?;
        hits.extend(
            values
                .into_iter()
                .map(|value| (delta.server_sequence, value)),
        );
    }
    Ok(())
}

// Attack is the first entry in the authored cooldown group registry, whose wire IDs are 1-based.
const ATTACK_GROUP_ID: u32 = 1;

fn require_attack_group(groups: &[u32]) -> TestResult {
    if groups != [ATTACK_GROUP_ID] {
        return Err(format!(
            "C12 expected attack cooldown group {ATTACK_GROUP_ID}, got {groups:?}"
        )
        .into());
    }
    Ok(())
}

#[test]
fn c12_cooldown_rejects_wrong_attack_group() -> TestResult {
    require_attack_group(&[1])?;
    assert!(require_attack_group(&[2]).is_err());
    Ok(())
}

/// When a cast committed. A sparse cooldown delta carries remaining times only (its clock is 0),
/// so it bounds the cast by the client's own wait instead of naming the server clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct CastClock {
    at_us: Option<u64>,
    sent_at: tokio::time::Instant,
}

impl CastClock {
    fn waited_ms(self) -> u64 {
        u64::try_from(self.sent_at.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}

/// The remaining time `remaining_ms` of a cooldown of `duration_ms` started within `waited_ms`.
/// Remaining times round up to a millisecond.
fn started_within(remaining_ms: u64, duration_ms: u64, waited_ms: u64) -> bool {
    duration_ms
        .checked_sub(remaining_ms)
        .is_some_and(|age_ms| age_ms <= waited_ms)
}

/// The server clock of the cast sent at `sent_at`, read from the cooldown frame it published.
/// The spell deadline gives the clock; it may not lie further back than the client's own wait,
/// so a deadline of the wrong length is refused, and the group deadline must agree with it.
pub(super) async fn owner_cast_clock<S: SessionStream>(
    session: &mut Session<S>,
    events: &mut Vec<SessionEvent>,
    spell: NonZeroU32,
    spell_ms: u64,
    sent_at: tokio::time::Instant,
) -> TestResult<CastClock> {
    let until = tokio::time::Instant::now() + COMMAND_BUDGET;
    loop {
        let waited = u64::try_from(sent_at.elapsed().as_millis())?;
        let clock = events.iter().find_map(|event| match event {
            SessionEvent::ActorCooldowns(update) => {
                projected_cast_clock(&update.value.value, spell.get(), spell_ms, waited)
            }
            _ => None,
        });
        if let Some(clock) = clock {
            let at_us = clock?;
            return Ok(CastClock { at_us, sent_at });
        }
        if tokio::time::Instant::now() >= until {
            return Err("C12 cast published no cooldown frame for its spell".into());
        }
        session.service_liveness(Duration::from_millis(25)).await?;
        events.extend(session.take_events());
    }
}

fn projected_cast_clock(
    frame: &oteryn_protocol_oteryn::presentation::ActorCooldowns,
    spell: u32,
    spell_ms: u64,
    waited_ms: u64,
) -> Option<Result<Option<u64>, String>> {
    use oteryn_protocol_oteryn::presentation::ActorCooldownKind;
    let entry = frame.entries.iter().find(|entry| {
        entry.kind == ActorCooldownKind::Spell && entry.id == spell && entry.expires_at_ms != 0
    })?;
    if frame.server_now_ms == 0 && started_within(entry.expires_at_ms, spell_ms, waited_ms) {
        return Some(Ok(None));
    }
    // Deadlines round up to a millisecond: the cast lies in the millisecond before `cast_ms`.
    let clock = entry
        .expires_at_ms
        .checked_sub(spell_ms)
        .filter(|cast_ms| {
            *cast_ms > 0
                && *cast_ms <= frame.server_now_ms + 1
                && frame.server_now_ms <= cast_ms + waited_ms + 1
        })
        .map(|cast_ms| Some(cast_ms * 1_000 - 999));
    Some(clock.ok_or_else(|| {
        format!("C12 cooldown is not {spell_ms}ms from a cast in the last {waited_ms}ms: {frame:?}")
    }))
}

#[test]
fn c12_cast_clock_refuses_a_deadline_of_the_wrong_length() {
    use oteryn_protocol_oteryn::presentation::{ActorCooldown, ActorCooldownKind, ActorCooldowns};
    let frame = |expires_at_ms| ActorCooldowns {
        server_now_ms: 10_050,
        rtt_ms: None,
        entries: vec![ActorCooldown {
            kind: ActorCooldownKind::Spell,
            id: 9,
            expires_at_ms,
        }],
    };
    let clock = projected_cast_clock(&frame(18_000), 9, 8_000, 100);
    assert_eq!(clock, Some(Ok(Some(9_999_001))));
    for wrong in [16_000, 17_900, 18_100, 20_000] {
        assert!(matches!(
            projected_cast_clock(&frame(wrong), 9, 8_000, 100),
            Some(Err(_))
        ));
    }
    assert_eq!(projected_cast_clock(&frame(18_000), 8, 8_000, 100), None);
    let sparse = |expires_at_ms| ActorCooldowns {
        server_now_ms: 0,
        ..frame(expires_at_ms)
    };
    let clock = projected_cast_clock(&sparse(7_964), 9, 8_000, 100);
    assert_eq!(clock, Some(Ok(None)));
    for wrong in [6_000, 7_899, 8_001] {
        assert!(matches!(
            projected_cast_clock(&sparse(wrong), 9, 8_000, 100),
            Some(Err(_))
        ));
    }
}

pub(super) fn validate_client_cast_timers<S: SessionStream>(
    session: &Session<S>,
    events: &[SessionEvent],
    spell: NonZeroU32,
    spell_ms: u64,
    cast: CastClock,
) -> TestResult<bool> {
    let catalog = session
        .spell_catalog()?
        .ok_or("C12 cooldown catalogue absent")?;
    require_attack_group(
        &catalog
            .entries
            .iter()
            .find(|entry| entry.cast_index == spell.get())
            .ok_or("C12 cooldown spell is missing")?
            .cooldown_groups,
    )?;
    validate_cooldown_projections(
        events.iter().filter_map(|event| match event {
            SessionEvent::ActorCooldowns(update) => Some(&update.value.value),
            _ => None,
        }),
        spell.get(),
        spell_ms,
        cast,
    )
}

fn validate_cooldown_projections<'a>(
    projections: impl IntoIterator<Item = &'a oteryn_protocol_oteryn::presentation::ActorCooldowns>,
    spell: u32,
    spell_ms: u64,
    cast: CastClock,
) -> TestResult<bool> {
    use oteryn_protocol_oteryn::presentation::ActorCooldownKind;
    let mut saw_spell = false;
    let mut saw_group = false;
    let waited_ms = cast.waited_ms();
    for frame in projections {
        let clock = cast.at_us.filter(|_| frame.server_now_ms != 0);
        let mut started = None;
        for (kind, id, duration, saw) in [
            (
                ActorCooldownKind::Group,
                ATTACK_GROUP_ID,
                2_000,
                &mut saw_group,
            ),
            (ActorCooldownKind::Spell, spell, spell_ms, &mut saw_spell),
        ] {
            let mut entries = frame
                .entries
                .iter()
                .filter(|entry| entry.kind == kind && entry.id == id);
            let Some(entry) = entries.next() else {
                continue;
            };
            let (expired, authored) = if let Some(at_us) = clock {
                (
                    entry.expires_at_ms == 0
                        && frame.server_now_ms >= at_us.div_ceil(1_000) + duration,
                    full_row_c12::authored_cooldown(
                        entry.expires_at_ms,
                        frame.server_now_ms,
                        at_us,
                        duration,
                    ),
                )
            } else {
                let remaining = entry.expires_at_ms.saturating_sub(frame.server_now_ms);
                let expired = remaining == 0 && waited_ms >= duration;
                // Both cooldowns of one cast start together.
                let age = duration.checked_sub(remaining);
                let together = expired || started.is_none_or(|earlier| earlier == age);
                if !expired {
                    started = Some(age);
                }
                (
                    expired,
                    together && remaining > 0 && started_within(remaining, duration, waited_ms),
                )
            };
            if entries.next().is_some() || (!expired && !authored) {
                return Err(format!("C12 cooldown deadlines differ from authored durations at {cast:?} after {waited_ms}ms: {frame:?}").into());
            }
            *saw |= !expired;
        }
    }
    Ok(saw_spell && saw_group)
}

#[test]
fn c12_rejects_correct_then_shortened_cooldown_projection() -> TestResult {
    use oteryn_protocol_oteryn::presentation::{ActorCooldown, ActorCooldownKind, ActorCooldowns};
    let frame = ActorCooldowns {
        server_now_ms: 1_100,
        rtt_ms: None,
        entries: vec![
            ActorCooldown {
                kind: ActorCooldownKind::Spell,
                id: 9,
                expires_at_ms: 3_000,
            },
            ActorCooldown {
                kind: ActorCooldownKind::Group,
                id: ATTACK_GROUP_ID,
                expires_at_ms: 3_000,
            },
        ],
    };
    let cast = |at_us| CastClock {
        at_us,
        sent_at: tokio::time::Instant::now() - Duration::from_millis(100),
    };
    let known = cast(Some(1_000_000));
    assert!(validate_cooldown_projections([&frame], 9, 2_000, known)?);
    let mut shortened = frame.clone();
    shortened
        .entries
        .iter_mut()
        .for_each(|entry| entry.expires_at_ms = 2_500);
    assert!(validate_cooldown_projections([&frame, &shortened], 9, 2_000, known).is_err());
    let sparse = |spell, group| {
        let mut sparse = frame.clone();
        sparse.server_now_ms = 0;
        for (entry, remaining) in sparse.entries.iter_mut().zip([spell, group]) {
            entry.expires_at_ms = remaining;
        }
        sparse
    };
    let unknown = cast(None);
    assert!(validate_cooldown_projections(
        [&sparse(1_964, 1_964)],
        9,
        2_000,
        unknown
    )?);
    for (spell, group) in [(1_500, 1_500), (1_964, 1_950), (2_001, 2_001), (0, 1_964)] {
        let wrong = sparse(spell, group);
        assert!(validate_cooldown_projections([&wrong], 9, 2_000, unknown).is_err());
    }
    Ok(())
}

pub(super) async fn require_cooldown<S: SessionStream>(
    session: &mut Session<S>,
    spell: NonZeroU32,
) -> TestResult {
    let before = *session
        .actor_vitals()
        .ok_or("C12 cooldown pre-state missing")?;
    let reply = session
        .cast_spell(spell, SpellTarget::AttackTarget, true)
        .await?;
    evidence(&format!(
        "C12_CLIENT_COOLDOWN spell={spell} command={} server_sequence={} status={:?} disposition={:?}",
        reply.command_id, reply.result_server_sequence, reply.status, reply.disposition
    ));
    require_mechanic_acceptance(reply.status, "C12 cooldown probe")?;
    let after = session
        .actor_vitals()
        .ok_or("C12 cooldown post-state missing")?;
    if reply.disposition != SpellCastDisposition::CoolingDown
        || reply.actor_vitals_delta.is_some()
        || after.harmony != before.harmony
        || after.mana != before.mana
    {
        return Err(format!("C12 CAST during cooldown must refuse without cost: {reply:?}").into());
    }
    Ok(())
}

struct CheckedCast {
    accepted_at: tokio::time::Instant,
    target: EntityRef,
    command: u64,
    result_sequence: u64,
    sequence: u64,
    mana_before: u32,
    vitals: ActorVitals,
    damage: u64,
    damage_before: u64,
    damage_augmented: u64,
    damage_critical: bool,
    hits: Vec<u64>,
}

impl CheckedCast {
    fn verify_hits(&self) -> TestResult {
        full_row_c12::verify_cast_hits(
            self.target,
            self.command,
            self.result_sequence,
            &self.hits,
            self.damage,
        )
    }
}

async fn cast_checked<S: SessionStream>(
    session: &mut Session<S>,
    own: EntityRef,
    target: EntityRef,
    position: ActorPosition,
    spell: NonZeroU32,
    expected_harmony: u32,
    bps: u64,
) -> TestResult<CheckedCast> {
    let path = PathBuf::from(required("NODE_BOOT_CAST_EVIDENCE_LOG")?);
    let offset = std::fs::metadata(&path)?.len();
    check_target(session, target, position)?;
    let before = *session.actor_vitals().ok_or("C12 cast pre-state missing")?;
    if before.harmony != expected_harmony {
        return Err(format!(
            "C12 Greater Tiger Clash requires Harmony {expected_harmony} before CAST"
        )
        .into());
    }
    session.take_events();
    let sent_at = tokio::time::Instant::now();
    let reply = session
        .cast_spell(spell, SpellTarget::AttackTarget, true)
        .await?;
    let accepted_at = tokio::time::Instant::now();
    require_mechanic_acceptance(reply.status, "C12.client CAST")?;
    let delta = reply.actor_vitals_delta.ok_or("C12 cast vitals missing")?;
    let vitals = delta.value;
    let mut events = session.take_events();
    let mana_before = frame_capture::mana_before_cast(
        events.iter().filter_map(|event| match event {
            SessionEvent::ActorVitals(update) => Some((update.server_sequence, update.value.mana)),
            _ => None,
        }),
        before.mana,
        before.max_mana,
        delta.server_sequence,
    )
    .ok_or("C12 unexpected mana change before the cast delta")?;
    if reply.disposition != SpellCastDisposition::Cast
        || mana_before.checked_sub(50) != Some(vitals.mana)
        || vitals.harmony != 0
        || session.actor_vitals() != Some(&vitals)
    {
        return Err(format!("C12 cast must apply exact mana and Harmony debits: before={before:?} mana_at_cast={mana_before} after={vitals:?}").into());
    }
    let damage = committed_damage(session, target, reply.command_id, &path, offset, bps)?;
    let id = full_row_c12::hex_bytes(session.join_snapshot().game_session_id.as_bytes());
    full_row_c12::verify_harmony_evidence(
        &path,
        offset,
        &id,
        reply.command_id,
        &target,
        expected_harmony,
        &damage,
    )?;
    let cast_clock = owner_cast_clock(session, &mut events, spell, 8_000, sent_at).await?;
    let mut hits = Vec::new();
    collect_hits(&events, own, target, spell, &mut hits)?;
    let until = tokio::time::Instant::now() + COMMAND_BUDGET;
    let mut timers = validate_client_cast_timers(session, &events, spell, 8_000, cast_clock)?;
    while hits.is_empty() || !timers {
        if tokio::time::Instant::now() >= until {
            return Err("C12 attributed damage missing after CAST".into());
        }
        session.service_liveness(Duration::from_millis(25)).await?;
        let trailing = session.take_events();
        timers |= validate_client_cast_timers(session, &trailing, spell, 8_000, cast_clock)?;
        collect_hits(&trailing, own, target, spell, &mut hits)?;
    }
    let cast = CheckedCast {
        accepted_at,
        target,
        command: reply.command_id,
        result_sequence: reply.result_server_sequence,
        sequence: delta.server_sequence,
        mana_before,
        vitals,
        damage: damage.committed,
        damage_before: damage.before,
        damage_augmented: damage.augmented,
        damage_critical: damage.critical,
        hits,
    };
    cast.verify_hits()?;
    Ok(cast)
}

fn committed_damage<S: SessionStream>(
    session: &Session<S>,
    target: EntityRef,
    command: u64,
    path: &Path,
    offset: u64,
    bps: u64,
) -> TestResult<full_row_c12::CommittedDamage> {
    full_row_c12::committed_base_damage(
        path,
        offset,
        &damage_marker(session, target, command),
        bps,
        full_row_c12::held_element(session.inventory())?,
    )
}

fn damage_marker<S: SessionStream>(
    session: &Session<S>,
    target: EntityRef,
    command: u64,
) -> String {
    full_row_c12::base_damage_marker(
        session.join_snapshot().game_session_id.as_bytes(),
        command,
        target,
    )
}

const SELECTED_DAMAGE_PERKS: [Option<u8>; 4] = [Some(0), None, Some(0), None];

async fn require_fists_browse<S: SessionStream>(
    session: &mut Session<S>,
    definition: NonZeroU32,
    selections: [Option<u8>; 4],
) -> TestResult {
    let mut offset = 0_u32;
    let mut total = None;
    let mut found = None;
    loop {
        let reply = session
            .settled_reply(
                proficiency::CAPABILITY_WEAPON_PROFICIENCY_V1,
                proficiency::COMMAND_TYPE_PROFICIENCY_BROWSE,
                &offset.to_be_bytes(),
            )
            .await?;
        require_mechanic_acceptance(reply.status, "C12.client proficiency browse")?;
        let page = proficiency::ProficiencyPage::decode(&reply.payload)
            .ok_or("C12 malformed proficiency browse reply")?;
        if page.offset != offset || total.is_some_and(|total| total != page.total) {
            return Err(
                format!("C12 inconsistent proficiency page at offset {offset}: {page:?}").into(),
            );
        }
        total = Some(page.total);
        let count = u32::try_from(page.rows.len())?;
        for row in page
            .rows
            .into_iter()
            .filter(|row| row.definition == definition)
        {
            if found.replace(row).is_some() {
                return Err("C12 duplicate Fists row in proficiency browse".into());
            }
        }
        offset = offset
            .checked_add(count)
            .ok_or("C12 proficiency browse offset overflow")?;
        if offset == page.total {
            break;
        }
        if count == 0 {
            return Err("C12 proficiency browse stopped before its advertised total".into());
        }
    }
    let row = found.ok_or("C12 Fists missing from proficiency browse")?;
    require_fists_browse_row(&row, selections)
}

fn require_fists_browse_row(
    row: &proficiency::ProficiencyRow,
    selections: [Option<u8>; 4],
) -> TestResult {
    if row.name != "fists of enlightenment"
        || row.level != 3
        || row.experience != 100_000
        || row.selections != selections
    {
        return Err(format!(
            "C12 proficiency browse expected fists of enlightenment, level 3, 100000 XP and {selections:?}: {row:?}"
        )
        .into());
    }
    Ok(())
}

fn require_consumed_catalyst<S: SessionStream>(
    session: &Session<S>,
    catalyst: NonZeroU32,
) -> TestResult {
    let inventory = session
        .inventory()
        .ok_or("C12 fresh catalyst inventory absent")?;
    if frame_capture::item_units(inventory, catalyst) != 0 {
        return Err("C12 consumed Greater Proficiency Catalyst reappeared after relog".into());
    }
    Ok(())
}

async fn require_perk_reply<S: SessionStream>(
    session: &mut Session<S>,
    definition: NonZeroU32,
    level: u8,
    perk: Option<u8>,
    expected_result: proficiency::SelectPerkResult,
    expected_selections: [Option<u8>; 4],
) -> TestResult {
    let request = proficiency::SelectPerkRequest {
        definition,
        level,
        perk,
    };
    let reply = session
        .settled_reply(
            proficiency::CAPABILITY_WEAPON_PROFICIENCY_V1,
            proficiency::COMMAND_TYPE_PROFICIENCY_SELECT_PERK,
            &request.encode(),
        )
        .await?;
    require_mechanic_acceptance(reply.status, "C12.client change damage perk")?;
    let reply = proficiency::SelectPerkReply::decode(&reply.payload)
        .ok_or("C12 malformed perk selection reply")?;
    if reply.result != expected_result || reply.selections != expected_selections {
        return Err(format!(
            "C12 perk {} requested {perk:?} expected {expected_result:?} {expected_selections:?}: {reply:?}",
            level + 1
        ).into());
    }
    Ok(())
}

#[test]
fn c12_wire_proficiency_rejects_stale_xp_or_missing_perks() -> TestResult {
    let mut row = proficiency::ProficiencyRow {
        definition: NonZeroU32::new(50271).ok_or("Fists definition is zero")?,
        name: "fists of enlightenment".into(),
        experience: 100_000,
        level: 3,
        selections: SELECTED_DAMAGE_PERKS.to_vec(),
    };
    require_fists_browse_row(&row, SELECTED_DAMAGE_PERKS)?;
    row.level = 4;
    assert!(require_fists_browse_row(&row, SELECTED_DAMAGE_PERKS).is_err());
    row.level = 3;
    row.name = "incorrect weapon".into();
    assert!(require_fists_browse_row(&row, SELECTED_DAMAGE_PERKS).is_err());
    row.name = "fists of enlightenment".into();
    assert!(require_fists_browse_row(&row, [None; 4]).is_err());
    row.experience -= 1;
    assert!(require_fists_browse_row(&row, SELECTED_DAMAGE_PERKS).is_err());
    row.experience += 1;
    row.selections[2] = None;
    assert!(require_fists_browse_row(&row, SELECTED_DAMAGE_PERKS).is_err());
    row.selections.fill(None);
    require_fists_browse_row(&row, [None; 4])
}

pub(super) async fn wait_logout_mana<S: SessionStream>(
    session: &mut Session<S>,
    mut check_events: impl FnMut(&[SessionEvent]) -> TestResult,
) -> TestResult<u32> {
    let prior = session
        .actor_vitals()
        .ok_or("C12 pre-logout vitals absent")?
        .mana;
    let marker = session.last_server_sequence();
    let until = tokio::time::Instant::now() + Duration::from_secs(12);
    loop {
        let remaining = until.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err(format!(
                "C12 fed actor received no mana regeneration after sequence {marker}"
            )
            .into());
        }
        let events = session.wait_for_events(remaining).await?;
        harness_support::reject_logout_collateral(&events)?;
        check_events(&events)?;
        let mut regenerated = None;
        for event in &events {
            let SessionEvent::ActorVitals(delta) = event else {
                continue;
            };
            if delta.server_sequence <= marker || delta.value.mana == prior {
                continue;
            }
            if regenerated.is_some() || !matches!(delta.value.mana.checked_sub(prior), Some(1 | 2))
            {
                return Err(format!(
                    "C12 unexpected mana regeneration after sequence {marker}: {delta:?}"
                )
                .into());
            }
            regenerated = Some((delta.server_sequence, delta.value.mana));
        }
        if let Some((sequence, mana)) = regenerated {
            evidence(&format!(
                "C12_MANA_REGEN sequence={sequence} mana={prior}->{mana}"
            ));
            return Ok(mana);
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn verify_post_cast_relog<S: SessionStream>(
    mut session: Session<S>,
    clients: &SeamClients<'_>,
    old_id: oteryn_protocol_oteryn::GameSessionId,
    received: &Mutex<Vec<u8>>,
    cast: &mut CheckedCast,
    own: EntityRef,
    target: EntityRef,
    spell: NonZeroU32,
) -> TestResult<(Vec<u8>, usize, u64, oteryn_dev_client::DevClientSession)> {
    let clear = session.attack_target(None).await?;
    require_mechanic_acceptance(clear.status, "C12.client clear attack")?;
    if clear.disposition != AttackIntentDisposition::Ok {
        return Err(format!("C12.client clear attack refused: {clear:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(75);
    loop {
        let combat = session
            .combat_state()
            .ok_or("C12.client post-cast combat state absent")?;
        if combat.target.is_none() && !combat.in_fight {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("C12.client post-cast combat lock did not expire".into());
        }
        session.service_liveness(Duration::from_millis(250)).await?;
        collect_hits(&session.take_events(), own, target, spell, &mut cast.hits)?;
    }
    let mana = wait_logout_mana(&mut session, |events| {
        collect_hits(events, own, target, spell, &mut cast.hits)
    })
    .await?;
    let logout_start = wire_boundary(received)?;
    let logout_sequence = session.last_server_sequence();
    harness_support::asserted_session_logout(&mut session, clients.url).await?;
    let tail = session.take_events();
    harness_support::reject_logout_collateral(&tail)?;
    collect_hits(&tail, own, target, spell, &mut cast.hits)?;
    cast.verify_hits()?;
    let bytes = received
        .lock()
        .map_err(|_| "C12 capture lock unavailable")?
        .clone();
    drop(session);
    let saved = full_row_c12::saved_mana(clients).await?;
    let fresh = full_row_c12::connect_c12_character(clients).await?;
    let reloaded = fresh
        .actor_vitals()
        .ok_or("C12 post-relog vitals absent")?
        .mana;
    if fresh.join_snapshot().game_session_id == old_id
        || !frame_capture::exact_saved_mana(cast.mana_before, mana, saved, reloaded)
    {
        return Err(format!("C12 exact mana save mismatch: before_cast={} before_logout={mana} saved={saved} reloaded={reloaded}", cast.mana_before).into());
    }
    evidence(&format!(
        "C12_CLIENT_RELOG mana_before_cast={} before_logout={mana} durable_mana={reloaded} fresh_session=true",
        cast.mana_before
    ));
    Ok((bytes, logout_start, logout_sequence, fresh))
}

fn write_failed_capture(root: &Path, wire: &[u8], error: &str) -> TestResult {
    let failure = serde_json::json!({
        "scenario": "C12.client",
        "status": "FAIL",
        "server_wire_bytes": wire.len(),
        "error": error,
    });
    write_packet(root, "c12-failed-wire.bin", wire)?;
    write_packet(
        root,
        "c12-capture-status.json",
        &serde_json::to_vec(&failure)?,
    )
}

#[test]
fn c12_admission_failure_records_a_zero_frame_capture() -> TestResult {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
    let root = std::env::temp_dir().join(format!(
        "oteryn-c12-{}-{}",
        std::process::id(),
        stamp.as_nanos()
    ));
    std::fs::create_dir(&root)?;
    let result = (|| -> TestResult {
        let error = "Platform-issued row grant unavailable";
        write_failed_capture(&root, &[], error)?;
        let diagnostic: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.join("c12-capture-status.json"))?)?;
        assert_eq!(diagnostic["status"], "FAIL");
        assert_eq!(diagnostic["server_wire_bytes"], 0);
        assert_eq!(diagnostic["error"], error);
        assert_eq!(root.join("c12-failed-wire.bin").metadata()?.len(), 0);
        assert!(!root.join("c12-expected.txt").exists());
        Ok(())
    })();
    std::fs::remove_dir_all(&root)?;
    result
}

fn write_packet(root: &Path, name: &str, bytes: &[u8]) -> TestResult {
    std::fs::File::create_new(root.join(name))?.write_all(bytes)?;
    Ok(())
}

#[test]
fn c12_missing_capture_directory_is_an_error() {
    let directory = Path::new(file!()).join("cannot-create-child-under-source");
    assert!(write_packet(&directory, "capture.bin", b"frame").is_err());
}

struct WireCapture<S> {
    stream: S,
    received: Arc<Mutex<Vec<u8>>>,
    sent: Arc<Mutex<Vec<u8>>>,
}

impl<S: AsyncRead + Unpin> AsyncRead for WireCapture<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let old_len = buffer.filled().len();
        let read = Pin::new(&mut self.stream).poll_read(cx, buffer);
        if matches!(read, Poll::Ready(Ok(()))) {
            let bytes = &buffer.filled()[old_len..];
            let mut received = self
                .received
                .lock()
                .map_err(|_| io::Error::other("C12 capture lock unavailable"))?;
            if bytes.len() > frame_capture::FRAME_LIMIT.saturating_sub(received.len()) {
                return Poll::Ready(Err(io::Error::other("C12 capture exceeds bounds")));
            }
            received.extend_from_slice(bytes);
        }
        read
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for WireCapture<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.stream).poll_write(cx, bytes);
        if let Poll::Ready(Ok(written)) = result {
            let mut sent = self
                .sent
                .lock()
                .map_err(|_| io::Error::other("C12 outgoing capture lock unavailable"))?;
            if written > frame_capture::FRAME_LIMIT.saturating_sub(sent.len()) {
                return Poll::Ready(Err(io::Error::other("C12 outgoing capture exceeds bounds")));
            }
            sent.extend_from_slice(&bytes[..written]);
        }
        result
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}
