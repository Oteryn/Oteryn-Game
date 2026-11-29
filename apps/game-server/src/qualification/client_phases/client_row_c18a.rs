//! Captures the real C18a combat-state and spell-result payloads consumed by
//! `crates/session/src/domain_dispatch.rs::Session::apply_domain_delta` and
//! `crates/client-runtime/src/features/local-spell-action-bar/protocol.rs::run_cast`.

use super::*;
use super::harness_support::{DamageKey, DamageValue, ServerDamageEvidence, asserted_logout, route_occupant, server_damage_oracle};
use oteryn_dev_client::client_runtime::combat::{CombatCommand, CombatReport, run_combat};
use oteryn_dev_client::client_runtime::spell::SpellFeedback;
use oteryn_dev_client::{EntityDetail, SessionEvent};
use oteryn_protocol_oteryn::{
    actor_spell::{self, SpellCastDisposition}, attack,
    item_view as items, presentation, target_move, world_clock,
};

const SCORCH_MANA: u32 = 8;
const MEAT: u32 = 3577;
// Global logout block: docs/reference/tibia-manual/combat.md:210.
const INFIGHT_DURATION_MS: u128 = 60_000;
// Crystal 201189f8 src/creatures/creature.hpp:55 and src/game/game.cpp:7051–7061.
const CONDITION_TICK_US: u128 = 1_000_000;
const MEAT_SATIETY: Duration = Duration::from_secs(180);
const RAT_MAX_HP: u64 = 20;
// Keep the Rat outside melee reach while its attack target is selected.
const CAST_TILE: TilePos = TilePos {
    x: 32405,
    y: 32204,
    floor: -7,
};
const RAT_TILE: TilePos = TilePos { x: CAST_TILE.x + 4, ..CAST_TILE };
const REST_TILE: TilePos = TilePos {
    x: 32394,
    y: 32203,
    ..CAST_TILE
};
const MIN_SPAWN_DISTANCE: u16 = 24;
const WORDS: &str = "exevo infir flam hur";

pub(super) async fn run_packet(clients: &SeamClients<'_>, scenario: &str) {
    let (result, journey) = oteryn_dev_client::capture_qualification_journey(
        verdict::observe(capture(clients, scenario)),
    ).await;
    let result = match result {
        Ok((root, session, command)) => write_live_admission(&root, session, command, &journey).await,
        Err(error) => Err(error),
    };
    match result {
        Ok(()) => evidence(&format!(
            "SEAM_EVIDENCE e2e_capture scenario={scenario} status=CAPTURED evidence=live-client-directional-cast",
        )),
        Err(error) => evidence(&format!(
            "SEAM_EVIDENCE e2e_all scenario={scenario} status=FAIL evidence={error}"
        )),
    }
}

async fn capture(
    clients: &SeamClients<'_>,
    scenario: &str,
) -> TestResult<(std::path::PathBuf, String, u64)> {
    let facing_cast = scenario == "C18a.client";
    let wrapper = oteryn_dev_client::qualification_runner_identity()?;
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let book = native_spell_book()?;
    let spell = client_spell_journey::spell_index(book, WORDS)?;
    let definition = book.indexed(spell).ok_or("C18a served spell absent")?;
    if definition.mana != crate::spell::ManaCost::Fixed(SCORCH_MANA) || definition.soul != 0 {
        return Err("C18a Scorch must cost exactly 8 mana and 0 soul".into());
    }
    let profile = definition
        .authored
        .as_ref()
        .ok_or("C18a Scorch lacks an authored profile")?;
    let ability = profile
        .ability
        .as_ref()
        .ok_or("C18a Scorch lacks an authored ability")?;
    let matrix = &ability
        .area
        .as_ref()
        .ok_or("C18a Scorch lacks a cone")?
        .matrix;
    if matrix.north != ["xxxxx", ".xxx.", ".xxx.", "..C.."]
        || matrix.diagonal.as_deref().is_none_or(|matrix| {
            matrix != ["....x.", "...xx.", "..xxx.", ".xxxx.", "xxxxx.", ".....C"]
        })
        || !profile.dependencies.effects.iter().any(|effect| {
            effect.identity.key == "candidate:ability/spell/scorch/effect"
                && effect.operation == "damage"
                && effect.damage_type.as_deref() == Some("fire")
                && ability.effects.iter().any(|reference| {
                    reference.family == "Effect"
                        && reference.key == effect.identity.key
                        && reference.revision == effect.identity.revision
                })
        })
    {
        return Err(
            "C18a authored Scorch cone or fire effect differs from the expected profile".into(),
        );
    }
    let spawn_cells: std::collections::BTreeSet<TilePos> = metadata
        .spawns
        .sources
        .iter()
        .flat_map(|source| {
            source.points.iter().map(|point| TilePos {
                x: point.x,
                y: point.y,
                floor: source.floor,
            })
        })
        .collect();
    let account = if scenario == "C18a.full" {
        "NODE_BOOT_Q_C18A_FULL_ACCOUNT"
    } else {
        "NODE_BOOT_Q_C18A_ACCOUNT"
    };
    let dedicated = character_prep::dedicated_character(clients, account).await?;
    let scoped = dedicated.clients(clients);
    let clients = &scoped;
    character_prep::declare_seeded(
        scenario,
        "level 15 Sorcerer and 15 gold for NPC purchases",
        "A real soul debit makes the fresh-admission check discriminate a reset",
    );
    let mut client = character_prep::Seeded {
        profile: "q_c18a",
        reason: "Level 15 unlocks a soul-spending conjure without a combat lock",
    }
    .connect(clients, 0xca, 0)
    .await?;
    evidence("FIXTURE C18a vocation=sorcerer level=15");
    let diagnostic_session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let diagnostic_sequence = client.last_server_sequence();
    evidence(&format!(
        "c18a_lock_trace_start at_ms={} session={diagnostic_session} sequence={diagnostic_sequence} combat={:?}",
        lock_trace_time_ms(), client.session_mut().combat_state(),
    ));
    let settled = client.actor_vitals().ok_or("C18a seeded vitals absent")?;
    if (settled.max_health, settled.max_mana, settled.soul) != (220, 300, 100) {
        return Err(format!("C18a expected level-15 Sorcerer stats: {settled:?}").into());
    }
    let item_index = provisioning::item_index()?;
    let blank = provisioning::item_reference(&item_index, 3147)?;
    let missile = provisioning::item_reference(&item_index, 3174)?;

    let conjure = client_spell_journey::spell_index(book, "adori min vis")?;
    let conjure_definition = book
        .indexed(conjure)
        .ok_or("C18a conjure definition absent")?;
    if conjure_definition.mana != crate::spell::ManaCost::Fixed(120)
        || conjure_definition.soul != 1
        || conjure_definition.aggressive
    {
        return Err(
            "C18a soul preparation spell must cost 120 mana and one soul without a combat lock"
                .into(),
        );
    }

    if tile(client.world_spatial().actor_position)? != TOWN {
        return Err("C18a expected the initial town tile".into());
    }
    let gold = provisioning::item_reference(&item_index, 3031)?;
    let meat = provisioning::item_reference(&item_index, MEAT)?;
    // Global NPCs sell a blank rune for 10 gp and meat for 5 gp.
    let gold_before = item_count(&client, gold)?;
    let funding_session = client.join_snapshot().game_session_id;
    character_prep::grant_item(&client, 3031, 15).await?;
    evidence("FIXTURE C18a carried_gold=15 purpose=npc-purchases");
    asserted_logout(&mut client, clients.url).await?;
    drop(client);
    let mut client = connect_character(clients, 0xcc, 0).await?;
    if client.join_snapshot().game_session_id == funding_session
        || item_count(&client, gold)? != gold_before + 15
    {
        return Err("C18a fresh admission did not show the committed gold fixture".into());
    }
    let blank_before_shop = item_count(&client, blank)?;
    super::full_row_c06::acquire(&mut client, world, &metadata.npcs, blank, 3147, 1, walk_to_vendor).await?;
    if item_count(&client, blank)? != blank_before_shop + 1 || item_count(&client, gold)? != gold_before + 5 {
        return Err("C18a blank rune purchase must credit one rune and debit 10 gold".into());
    }
    evidence(&format!("C18a NPC purchase item=3147 units=1 gold_debit=10 server_sequence={}", client.last_server_sequence()));
    let meat_before_shop = item_count(&client, meat)?;
    super::full_row_c09::buy_meat(&mut client, world, meat, 1, walk_to_vendor).await?;
    if item_count(&client, meat)? != meat_before_shop + 1 || item_count(&client, gold)? != gold_before {
        return Err("C18a meat purchase must credit one meat and debit 5 gold".into());
    }
    evidence(&format!("C18a NPC purchase item=3577 units=1 gold_debit=5 server_sequence={}", client.last_server_sequence()));
    let mut clock_before = client
        .session_mut()
        .gated_snapshot(world_clock::STATE_DOMAIN_WORLD_CLOCK)
        .map(|snapshot| (snapshot.revision, snapshot.payload.clone()));
    for at in [CAST_TILE, RAT_TILE, REST_TILE] {
        let distance = spawn_cells.iter().filter(|spawn| spawn.floor == at.floor)
            .map(|spawn| spawn.x.abs_diff(at.x).max(spawn.y.abs_diff(at.y)))
            .min();
        if distance.is_none_or(|distance| distance < MIN_SPAWN_DISTANCE) {
            return Err(format!("C18a fixed outdoor site too close to an authored spawn: tile={at:?} distance={distance:?}").into());
        }
        evidence(&format!("c18a_outdoor_site tile={at:?} nearest_spawn_distance={distance:?}"));
    }
    let path = fixed_cast_route(&client, world, &spawn_cells, CAST_TILE)?;
    let (&last_step, approach) = path
        .split_last()
        .ok_or("C18a cast route has no final step")?;
    let from = tile(client.world_spatial().actor_position)?;
    let approach_goal = approach
        .iter()
        .try_fold(from, |at, &step| destination(world, at, step))
        .ok_or("C18a cast approach has an invalid landing")?;
    let aggressors = walk_path(
        &mut client,
        world,
        &spawn_cells,
        approach,
        approach_goal,
        None,
        clock_before.as_mut(),
    )
    .await?;
    if !aggressors.is_empty() {
        return Err(format!("C18a safe approach took damage from {aggressors:?}").into());
    }
    // Stow the starter wand before selecting the Rat to isolate Scorch damage.
    let wand = provisioning::item_reference(&item_index, 21348)?;
    let inventory = client.inventory().ok_or("C18a starter inventory absent")?;
    let wand_handle = inventory
        .equipment
        .iter()
        .find(|row| {
            row.slot == items::EquipmentSlot::RightHand && row.item.item_definition_ref == wand
        })
        .ok_or("C18a starter wand missing from the right hand")?
        .item
        .handle;
    let wand_count = item_count(&client, wand)?;
    let moved = oteryn_dev_client::qualification_drag_equipped_to_backpack(
        client.session_mut(), wand_handle,
    ).await.map_err(|error| error.to_string())?;
    if moved.outcome != items::ItemMoveOutcome::Moved {
        return Err(format!("C18a first starter wand stow refused: {moved:?}").into());
    }
    let stow_deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    loop {
        let inventory = client
            .inventory()
            .ok_or("C18a inventory absent after stow")?;
        if inventory
            .equipment
            .iter()
            .all(|row| row.slot != items::EquipmentSlot::RightHand)
            && item_count(&client, wand)? == wand_count + 1
        {
            break;
        }
        if tokio::time::Instant::now() >= stow_deadline {
            return Err(
                "C18a starter wand did not move from the right hand into the backpack".into(),
            );
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }

    let meat = provisioning::item_reference(&item_index, MEAT)?;
    if item_count(&client, meat)? != 1 {
        return Err("C18a expected one meat before the combat setup".into());
    }
    let meat_handle = client
        .inventory()
        .and_then(|view| {
            view.entries
                .iter()
                .find(|entry| entry.item_definition_ref == meat)
        })
        .ok_or("C18a missing meat handle")?
        .handle;
    let fed_since = tokio::time::Instant::now();
    collect_events(&mut client, None, clock_before.as_mut())?;
    let food_before = client.last_server_sequence();
    let food_command = client.next_command_id();
    evidence(&format!(
        "c18a_food_send command={food_command} last_frame={}",
        client.last_server_sequence()
    ));
    let (eaten, exchange) =
        oteryn_dev_client::capture_qualification_exchange(client.use_item(meat_handle)).await;
    let eaten = match eaten {
        Ok(eaten) => eaten,
        Err(error) => {
            let last_sent = last_sent_command(&exchange.outbound).await;
            log_client_close(&client, &error, "food", food_command, last_sent, fed_since);
            return Err(error.into());
        }
    };
    if eaten.disposition != oteryn_protocol_oteryn::world_object::UseDisposition::Committed {
        return Err(format!("C18a first meat use refused: {eaten:?}").into());
    }
    first_inventory_publication(&mut client, food_before, &[(meat, 0)], None, clock_before.as_mut()).await?;
    let final_approach_aggressors = walk_path(
        &mut client,
        world,
        &spawn_cells,
        &[last_step],
        CAST_TILE,
        None,
        clock_before.as_mut(),
    )
    .await?;
    if !final_approach_aggressors.is_empty() {
        return Err(format!("C18a final approach took damage from {final_approach_aggressors:?}").into());
    }
    if !world
        .base()
        .tile(CAST_TILE.x, CAST_TILE.y, CAST_TILE.floor)
        .is_some_and(|tile| !tile.protection_zone())
    {
        return Err("C18a fixed cast tile is not outdoors".into());
    }
    let here = client.world_spatial().actor_position;
    let initial_combat = *client
        .session_mut()
        .combat_state()
        .ok_or("C18a missing combat state")?;
    if initial_combat.target.is_some() {
        return Err("C18a directional cast requires no active attack target".into());
    }
    if initial_combat.in_fight {
        return Err(format!("C18a combat lock already present before Rat placement: {initial_combat:?}").into());
    }
    // Finish the turn before the live Rat can engage the caster.
    let facing = if facing_cast { StepDirection::East } else { StepDirection::West };
    let intent =
        target_move::encode_target_move_intent(target_move::TargetMoveIntent::Turn(facing))
            .map_err(|error| format!("C18a turn encoding failed: {error:?}"))?;
    let turn_id = client.next_command_id();
    let turn_before = client.last_server_sequence();
    let (turn, mut turn_capture) = oteryn_dev_client::capture_qualification_exchange(
        client.session_mut().gated_command(
            target_move::CAPABILITY_TARGET_MOVE_V1,
            target_move::COMMAND_TYPE_TARGET_MOVE_INTENT,
            &intent,
        )
    ).await;
    let turn = turn?;
    let turn_reply = turn.server_sequence;
    evidence(&format!("c18a_turn command={turn_id} before={turn_before} reply={turn_reply}"));
    require_mechanic_acceptance(turn.status, "C18a turn before Rat placement")?;
    if turn.payload != [8, 1] {
        return Err("C18a turn before Rat placement was refused".into());
    }
    let turn_deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    let caster = loop {
        let entities = client
            .world_entities()
            .ok_or("C18a has no post-turn entity projection")?;
        let own = entities
            .iter()
            .find(|entry| &entry.entity.identity == entities.own_identity())
            .ok_or("C18a has no own entity projection")?;
        if own.position != here {
            return Err(format!(
                "C18a caster moved during turn: before={here:?} after={:?}", own.position
            ).into());
        }
        if matches!(actor_state(own.detail), Some((direction, _)) if direction == facing)
            && let Some(projected) = trace_turn_frames(
                &turn_capture.inbound, own.entity, client.selected_capabilities(), turn_before, here, facing,
            ).await?
        {
            evidence(&format!("c18a_turn_before_placement command={turn_id} reply={turn_reply} projection={projected} caster={:?}", own.entity));
            break own.entity;
        }
        if tokio::time::Instant::now() >= turn_deadline {
            return Err(format!(
                "C18a TURN direction unobserved: command={turn_id} reply={turn_reply} last_frame={} expected={facing:?} actual={:?}",
                client.last_server_sequence(), actor_state(own.detail)
            ).into());
        }
        let (result, slice) = oteryn_dev_client::capture_qualification_exchange(
            client.service_liveness(Duration::from_millis(20))
        ).await;
        turn_capture.inbound.extend_from_slice(&slice.inbound);
        result?;
    };
    let target = place_exact_rat(&mut client, clock_before.as_mut()).await?;
    let cast_session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let (damage_before, corpse_before) = authoritative_damage(&cast_session, target).await?;
    if damage_before != 0 {
        return Err(format!("C18a placed Rat already has {damage_before} damage from this session").into());
    }
    let view = client.world_entities().ok_or("C18a placement visibility absent")?;
    let other_creatures: Vec<_> = view.iter().filter(|entity|
        entity.kind == oteryn_dev_client::EntityKind::Creature && entity.entity != target
    ).map(|entity| (entity.entity, entity.position)).collect();
    evidence(&format!("c18a_cast_isolation caster={here:?} rat_tile={RAT_TILE:?} target={target:?} other_creatures={other_creatures:?}"));
    if !other_creatures.is_empty() {
        return Err("C18a fixed cast site exposed another creature".into());
    }
    evidence(&format!(
        "c18a_select_send at_ms={} command={} sequence={} caster={here:?} target={target:?}",
        lock_trace_time_ms(), client.next_command_id(), client.last_server_sequence()
    ));
    let selection = client.session_mut().attack_target(Some(&target)).await?;
    require_mechanic_acceptance(selection.status, "C18a first Rat selection")?;
    if selection.disposition != oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok {
        return Err(format!("C18a selection refused: {selection:?}").into());
    }
    let aim_deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    let mut precast_frame = None;
    let (precast_rat_position, health_before, combat_before) = loop {
        if let Some(frame) = collect_events(&mut client, None, clock_before.as_mut())?.combat {
            precast_frame = Some(frame);
        }
        let combat = *client.session_mut().combat_state().ok_or("C18a missing selected combat state")?;
        if combat.in_fight {
            return Err(format!("C18a pre-cast lock must be absent: session={cast_session} frame={precast_frame:?}").into());
        }
        let entities = client.world_entities().ok_or("C18a has no pre-cast entity projection")?;
        let own = entities.get(&caster).ok_or("C18a caster generation left visibility")?;
        if own.position != here || !matches!(actor_state(own.detail), Some((direction, _)) if direction == facing) {
            return Err(format!(
                "C18a caster moved or turned while selecting the Rat: before={here:?} after={:?} detail={:?}",
                own.position, own.detail
            ).into());
        }
        let rat = entities.get(&target).ok_or("C18a selected Rat generation left visibility")?;
        evidence(&format!("c18a_aim caster={here:?} rat={:?} target={target:?}", rat.position));
        if rat_in_scorch_cone(here, rat.position)
            && combat.target == Some(target)
            && precast_frame.is_some_and(|(_, state)| state == combat)
        {
            if rat.position.x.abs_diff(here.x).max(rat.position.y.abs_diff(here.y)) < 3 {
                return Err(format!("C18a Rat approached melee before cast: target={target:?} position={:?}", rat.position).into());
            }
            require_unique_rat_tile(
                entities.iter().map(|entity| (tile(entity.position).ok(), entity.detail)),
                tile(rat.position)?,
            )?;
            let Some((_, 100)) = actor_state(rat.detail) else {
                return Err(format!("C18a selected Rat lacks full pre-cast health: {:?}", rat.detail).into());
            };
            if combat.modes != initial_combat.modes {
                return Err("C18a selecting the exact Rat changed fight modes".into());
            }
            break (rat.position, 100, combat);
        }
        if tokio::time::Instant::now() >= aim_deadline {
            return Err(format!(
                "C18a exact Rat was not held in the Scorch cone at the verified facing: rat={:?} combat={combat:?} frame={precast_frame:?}",
                rat.position
            ).into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    };
    evidence(&format!(
        "c18a_precast_lock session={cast_session} last_frame={} combat_frame={precast_frame:?} state={combat_before:?}",
        client.last_server_sequence()
    ));
    use oteryn_protocol_oteryn::rest_status as rest;
    let food = client.session_mut().gated_command(
        rest::CAPABILITY_REST_STATUS_V1,
        rest::COMMAND_TYPE_REST_STATUS_QUERY,
        &[],
    ).await?;
    require_mechanic_acceptance(food.status, "C18a pre-cast rest status")?;
    let remaining = rest::RestStatus::decode(&food.payload)
        .ok_or("C18a invalid pre-cast rest status")?.food_remaining_ms;
    if remaining <= 0 {
        return Err("C18a must be fed before starting mana history".into());
    }
    evidence(&format!(
        "c18a_fed session={cast_session} server_sequence={} food_remaining_ms={remaining}",
        food.server_sequence
    ));
    let pre_cast_sequence = client.last_server_sequence();
    let before = *client.actor_vitals().ok_or("C18a caster vitals absent")?;
    let mut feedback = SpellFeedback::default();
    let command_id = client.next_command_id();
    let mut lock_trace = CombatLockTrace::open(caster.generation)?;
    let cast_started = tokio::time::Instant::now();
    let (report, mut exchange) = oteryn_dev_client::capture_qualification_exchange(async {
        if facing_cast {
            let cast = oteryn_dev_client::client_runtime::spell::cast_selected(
                client.session_mut(), &mut feedback, spell, false,
            ).await?;
            Ok(CombatReport::Cast(cast.disposition))
        } else {
            run_combat(client.session_mut(), &mut feedback, CombatCommand::Cast(spell)).await
        }
    }).await;
    let report = report?;
    let (result_server_sequence, status, cast_payload) =
        received_cast_payload(&exchange.inbound, command_id).await?;
    require_mechanic_acceptance(status, "C18a aimed Scorch")?;
    if report != CombatReport::Cast(SpellCastDisposition::Cast)
        || feedback.text() != Some("Spell cast")
    {
        return Err(format!("C18a Scorch cast refused: {report:?}").into());
    }
    let (cast_intent, cast_send_offset) = sent_cast_intent(&exchange, command_id).await?;
    let cast_send_sequence = verify_pre_send_frames(
        &exchange.inbound[..cast_send_offset], pre_cast_sequence, before,
    ).await?;
    let vitals_deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    let (vitals_sequence, vitals_payload, after) = loop {
        match first_cast_vitals(&exchange.inbound[cast_send_offset..], cast_send_sequence, before).await {
            Ok(Some((sequence, payload, after))) => break (sequence, payload, after),
            Ok(None) => {}
            Err(error) => {
                for event in client.take_events() {
                    trace_setup_combat(&client, &event);
                }
                let _ = client.service_liveness(Duration::from_millis(500)).await;
                for event in client.take_events() {
                    trace_setup_combat(&client, &event);
                }
                return Err(error);
            }
        }
        if tokio::time::Instant::now() >= vitals_deadline {
            return Err("C18a first cast stats change absent".into());
        }
        let (result, read) = oteryn_dev_client::capture_qualification_exchange(
            client.service_liveness(Duration::from_millis(20)),
        ).await;
        result?;
        exchange.inbound.extend(read.inbound);
    };
    let mut observation = CastObservation {
        started: cast_started,
        preceding_sequence: cast_send_sequence,
        lock_sequence: None,
        last_combat: None,
        charge_sequence: vitals_sequence,
        regeneration: Vec::new(),
        first_unlock: None,
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    let mut health = None;
    let mut damage = None;
    let (health_sequence, health_after, rat_position, damage_sequence, damage_value) = loop {
        for event in client.take_events() {
            observation.record(&event)?;
            match event {
                SessionEvent::WorldSpatialEntities(delta)
                    if delta.server_sequence > result_server_sequence =>
                {
                    if delta.value.leave.contains(&target) {
                        return Err("C18a Rat left visibility after the cast".into());
                    }
                    for entry in delta
                        .value
                        .update
                        .iter()
                        .filter(|entry| entry.entity == target)
                    {
                        if let Some((_, health_percent)) = actor_state(entry.detail)
                            && health_percent != health_before
                            && health.replace((delta.server_sequence, health_percent, entry.position)).is_some()
                        {
                            return Err("C18a observed multiple Rat health changes".into());
                        }
                    }
                }
                SessionEvent::Presentation(batch)
                    if batch.server_sequence > result_server_sequence =>
                {
                    let is_cast = batch.value.iter().any(|event| matches!(
                        event.kind,
                        presentation::PresentationEventKind::SpellWords { caster: actor, spell: index, .. }
                            if actor == caster && index == spell.get()
                    ));
                    if is_cast && damage.replace((batch.server_sequence, batch.value)).is_some() {
                        return Err("C18a observed multiple Scorch decisions for one cast".into());
                    }
                }
                _ => {}
            }
        }
        if let (Some((sequence, remaining, rat_position)), Some((damage_sequence, events))) =
            (health, damage.as_ref())
        {
            let value = oteryn_dev_client::qualification_scorch_impact(
                events, here, caster, rat_position, target, spell.get(),
            )
            .map_err(|error| format!(
                "C18a Scorch impact mismatch: command={command_id} reply={result_server_sequence} damage_frame={damage_sequence} health_frame={sequence} pre_cast_rat={precast_rat_position:?} hit_rat={rat_position:?}: {error}"
            ))?
            .ok_or("C18a Scorch decision has no matching caster and origin")?;
            let key = DamageKey { target, command_id, server_sequence: *damage_sequence };
            let (server_damage, corpse_after) = authoritative_damage(&cast_session, target).await?;
            if corpse_after != corpse_before {
                return Err("C18a authoritative damage receipt changed Rat identity".into());
            }
            server_damage_oracle(key, DamageValue::Hit(value), &[ServerDamageEvidence {
                key, value: DamageValue::Hit(server_damage),
            }])?;
            let loss = u64::from(health_before).checked_sub(u64::from(remaining));
            if remaining == 0 || loss != value.checked_mul(100).map(|percent| percent / RAT_MAX_HP) {
                evidence(&format!(
                    "c18a_damage_mismatch session={cast_session} command={command_id} reply={result_server_sequence} damage_frame={damage_sequence} health_frame={sequence} target={target:?} hit_position={rat_position:?} presentation={events:?}"
                ));
                return Err(format!("C18a fire damage {value} disagrees with Rat health {health_before} -> {remaining}").into());
            }
            break (sequence, remaining, rat_position, *damage_sequence, value);
        }
        if tokio::time::Instant::now() >= deadline {
            log_damage_diagnostic(&mut client, target, result_server_sequence, None).await;
            return Err(format!(
                "C18a missing correlated Scorch damage: command={} reply_sequence={} target={target:?} before={health_before} health={health:?} damage={damage:?}",
                command_id, result_server_sequence
            ).into());
        }
        let (pumped, read) = oteryn_dev_client::capture_qualification_exchange(
            client.service_liveness(Duration::from_millis(20)),
        )
        .await;
        pumped?;
        exchange.inbound.extend(read.inbound);
    };
    let lock_deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    let combat_after = loop {
        let state = *client.session_mut().combat_state()
            .ok_or("C18a missing post-cast combat state")?;
        evidence(&format!(
            "c18a_postcast_lock session={cast_session} command={command_id} reply={result_server_sequence} damage_frame={damage_sequence} last_frame={} lock_frame={:?} state={state:?}",
            client.last_server_sequence(), observation.lock_sequence,
        ));
        if state.target != Some(target) || state.modes != combat_before.modes {
            return Err("C18a aimed cast changed the attack target or fight modes".into());
        }
        if state.in_fight && observation.lock_sequence.is_some() {
            break state;
        }
        if tokio::time::Instant::now() >= lock_deadline {
            return Err(format!(
                "C18a post-cast lock absent: session={cast_session} command={command_id} reply={result_server_sequence} damage_frame={damage_sequence} last_frame={} combat_frame={:?} state={state:?}",
                client.last_server_sequence(), observation.last_combat,
            ).into());
        }
        let (result, read) = oteryn_dev_client::capture_qualification_exchange(
            client.service_liveness(Duration::from_millis(100)),
        ).await;
        result?;
        exchange.inbound.extend(read.inbound);
        collect_events(&mut client, Some(&mut observation), None)?;
    };
    evidence(&format!(
        "SEAM_EVIDENCE c18a_health command={} reply_sequence={} delta_sequence={health_sequence} target={target:?} before={health_before} after={health_after} damage={damage_value}",
        command_id, result_server_sequence
    ));
    let session = client.join_snapshot().game_session_id;
    let capabilities = client.selected_capabilities().to_vec();
    let health_payload = client
        .session_mut()
        .raw_world_entity_deltas()
        .iter()
        .find(|delta| delta.server_sequence == health_sequence)
        .ok_or("C18a original health delta payload absent")?
        .payload
        .clone();
    let damage_payload = received_state_payload(&exchange.inbound, damage_sequence,
        presentation::STATE_DOMAIN_WORLD_PRESENTATION,
        presentation::DELTA_TYPE_WORLD_PRESENTATION_BATCH_V1).await?;
    let lock_sequence = observation.lock_sequence.ok_or("C18a missing combat lock sequence")?;
    let lock_payload = received_state_payload(&exchange.inbound, lock_sequence,
        attack::STATE_DOMAIN_ACTOR_COMBAT_STATE, attack::DELTA_TYPE_ACTOR_COMBAT_STATE_V1).await?;

    if facing_cast {
        let before_refusal = client.actor_vitals().copied().ok_or("C18a refusal vitals absent")?;
        let inventory_before = client.inventory().cloned();
        let refusal = client.session_mut().logout().await?;
        if !matches!(refusal.result, Some(LogoutResult::InFight { .. }))
            || client.actor_vitals() != Some(&before_refusal)
            || client.inventory() != inventory_before.as_ref()
            || client.session_mut().combat_state() != Some(&combat_after)
            || tile(client.world_spatial().actor_position)? != CAST_TILE
        {
            return Err(format!("C18a combat logout did not refuse without changing state: {refusal:?}").into());
        }
        evidence(&format!("c18a_combat_logout_refused {refusal:?}"));
    }

    let clear = client.session_mut().attack_target(None).await?;
    require_mechanic_acceptance(clear.status, "C18a first target clear")?;
    if clear.disposition != oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok {
        return Err(format!("C18a target clear refused: {clear:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while client
        .session_mut()
        .combat_state()
        .is_none_or(|state| state.target.is_some())
    {
        if tokio::time::Instant::now() >= deadline {
            return Err("C18a target clear did not remove the selected Rat".into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
        collect_events(&mut client, Some(&mut observation), None)?;
    }

    let cleared_combat = *client
        .session_mut()
        .combat_state()
        .ok_or("C18a cleared combat absent")?;
    if cleared_combat.modes != combat_before.modes {
        return Err("C18a clearing the Rat changed fight modes".into());
    }
    evidence(&format!(
        "SEAM_EVIDENCE c18a_target_cleared command={} reply_sequence={}",
        clear.command_id, clear.result_server_sequence
    ));

    // Stay outside a protection zone so only expiry can clear the battle sign.
    let rest = REST_TILE;
    let retreat = route_avoiding(
        world,
        CAST_TILE,
        |at| at == rest,
        |at| {
            !spawn_cells.contains(&at)
                && world.base().tile(at.x, at.y, at.floor)
                    .is_some_and(|tile| !tile.protection_zone())
        },
    ).ok_or("C18a fixed outdoor retreat route unavailable")?;
    let mut aggressors = walk_path(
        &mut client,
        world,
        &spawn_cells,
        &retreat,
        rest,
        Some(&mut observation),
        None,
    )
    .await?;
    let mut escape_wait = None;
    let mut expiry_started_out_of_sight = false;
    let require_lost_rat = scenario == "C18a.client";
    loop {
        if require_lost_rat {
            let view = client.world_entities().ok_or("C18a retreat entity view absent")?;
            aggressors.retain(|actor| view.get(actor).is_some());
            // Track the Scorch target even before the server publishes an attributed hit.
            if view.get(&target).is_some() {
                aggressors.insert(target);
            }
            if !aggressors.is_empty() {
                expiry_started_out_of_sight = false;
            }
        }
        let deadline_ms = lock_trace.deadline_ms()?;
        if require_lost_rat && !aggressors.is_empty() {
            let started = escape_wait.get_or_insert_with(|| {
                evidence(&format!(
                    "c18a_escape_wait started last_server_renewal_ms={:?} expiry_ms={deadline_ms} sequence={} aggressors={aggressors:?}",
                    lock_trace.last_server_ms, client.last_server_sequence()
                ));
                tokio::time::Instant::now()
            });
            if started.elapsed() >= Duration::from_secs(12) || fed_since.elapsed() >= MEAT_SATIETY {
                return Err(format!(
                    "C18a bounded outdoor wait expired: last_server_renewal_ms={:?} expiry_ms={deadline_ms} sequence={} aggressors={aggressors:?}",
                    lock_trace.last_server_ms, client.last_server_sequence()
                ).into());
            }
            client.service_liveness(Duration::from_millis(200)).await?;
            aggressors.extend(collect_events(&mut client, Some(&mut observation), None)?.aggressors);
            verdict::Harness::global().progress("wait-for-combat-lock");
            continue;
        }
        if escape_wait.take().is_some() {
            evidence(&format!(
                "c18a_escape_wait cleared last_server_renewal_ms={:?} expiry_ms={deadline_ms} sequence={}",
                lock_trace.last_server_ms, client.last_server_sequence()
            ));
        }
        if require_lost_rat && !expiry_started_out_of_sight {
            evidence(&format!(
                "c18a_retreat_out_of_sight rat={target:?} tile={rest:?} sequence={} last_server_renewal_ms={:?} expiry_ms={deadline_ms}",
                client.last_server_sequence(), lock_trace.last_server_ms,
            ));
            expiry_started_out_of_sight = true;
        }
        let state = client
            .session_mut()
            .combat_state()
            .ok_or("C18a missing outdoor combat state")?;
        if !state.in_fight {
            if observation.first_unlock.is_none() {
                return Err("C18a first outdoor unlock frame absent".into());
            }
            lock_trace.require_unlock_sample()?;
            break;
        }
        if lock_trace_time_ms() >= deadline_ms {
            return Err(format!(
                "C18a delivery watchdog expired at {rest:?}: last_renewal={:?} deadline_ms={deadline_ms} frame={:?}",
                lock_trace.last, observation.last_combat,
            ).into());
        }
        if fed_since.elapsed() >= MEAT_SATIETY {
            return Err(format!("C18a combat lock kept renewing: last_renewal={:?}", lock_trace.last).into());
        }
        client.service_liveness(Duration::from_millis(200)).await?;
        aggressors = collect_events(&mut client, Some(&mut observation), None)?.aggressors;
        verdict::Harness::global().progress("wait-for-combat-lock");
    }
    evidence(&format!(
        "SEAM_EVIDENCE c18a_combat_lock first_unlock={:?}",
        observation.first_unlock
    ));
    if fed_since.elapsed() >= MEAT_SATIETY {
        return Err("C18a food regeneration window expired before conjure".into());
    }
    let nested_before = nested_inventory(&mut client, blank, missile).await?;
    collect_events(&mut client, Some(&mut observation), None)?;
    let mut regeneration = std::mem::take(&mut observation.regeneration);
    let times = server_frame_timestamps(session)?;
    let cast_ms = server_elapsed(&times, vitals_sequence, 0)?;
    stamp_mana_history(&mut regeneration, &times, cast_ms)?;
    let before_conjure = *client
        .actor_vitals()
        .ok_or("C18a pre-conjure vitals absent")?;
    let conjure_sequence = client.last_server_sequence();
    if facing_cast && before_conjure.mana != before_conjure.max_mana {
        return Err("C18a fed Sorcerer did not regain all eight mana before conjure".into());
    }
    if !oteryn_dev_client::qualification_mana_history(
        (vitals_sequence, after.mana, after.soul),
        &regeneration,
        after.max_mana,
        (
            conjure_sequence.saturating_add(1),
            before_conjure.mana,
            before_conjure.soul,
        ),
    ) {
        return Err(
            format!("C18a unexplained mana or soul before conjure: {regeneration:?}").into(),
        );
    }
    let blank_before = item_count(&client, blank)?;
    let missile_before = item_count(&client, missile)?;
    let blank_after = blank_before
        .checked_sub(1)
        .ok_or("C18a prepared blank rune absent")?;
    let missile_after = missile_before
        .checked_add(10)
        .ok_or("C18a missile count overflow")?;
    let inventory_before = client.inventory().cloned().ok_or("C18a pre-conjure inventory absent")?;
    let conjure_command = client.next_command_id();
    let (paid, conjure_exchange) = oteryn_dev_client::capture_qualification_exchange(async {
        let mut feedback = SpellFeedback::default();
        let paid = oteryn_dev_client::client_runtime::spell::cast_selected(
            client.session_mut(), &mut feedback, conjure, false,
        ).await?;
        first_inventory_publication(
            &mut client, conjure_sequence, &[(blank, blank_after), (missile, missile_after)],
            Some(&mut observation), None,
        ).await?;
        Ok::<_, Box<dyn std::error::Error>>(paid)
    }).await;
    let paid = paid?;
    require_mechanic_acceptance(paid.status, "C18a first soul-spending conjure")?;
    let conjure_debit = paid
        .actor_vitals_delta
        .ok_or("C18a conjure has no authoritative debit")?;
    if paid.disposition != SpellCastDisposition::Cast
        || before_conjure.mana.checked_sub(120) != Some(conjure_debit.value.mana)
        || before_conjure.soul.checked_sub(1) != Some(conjure_debit.value.soul)
    {
        return Err(format!("C18a conjure did not charge 120 mana and one soul: {paid_disposition:?}: {conjure_debit:?}", paid_disposition=paid.disposition).into());
    }
    let debit = (conjure_debit.server_sequence, conjure_debit.value.mana, conjure_debit.value.soul,
        server_elapsed(&server_frame_timestamps(session)?, conjure_debit.server_sequence, cast_ms)?);
    let inventory_after = client.inventory().cloned().ok_or("C18a post-conjure inventory absent")?;
    verify_conjure_inventory(&conjure_exchange.inbound, conjure_sequence, conjure_command,
        client.selected_capabilities(), &inventory_after).await?;
    let mut collateral = inventory_before;
    collateral.entries.retain(|item| item.item_definition_ref != blank && item.item_definition_ref != missile);
    let mut observed = inventory_after.clone();
    observed.entries.retain(|item| item.item_definition_ref != blank && item.item_definition_ref != missile);
    if observed != collateral {
        return Err("C18a conjure changed a collateral inventory entry or equipment slot".into());
    }
    let logout_command = client.next_command_id();
    let (result, logout_wire) =
        oteryn_dev_client::capture_qualification_exchange(asserted_logout(&mut client, clients.url)).await;
    let result = result?;
    let mut inbound = logout_wire.inbound.as_slice();
    // The expected rune change was asserted before sending logout. Any further
    // inventory or container publication in this exchange must fail.
    super::harness_support::drain_through_logout(&mut inbound, logout_command, &[]).await?;
    if !inbound.is_empty() {
        return Err("C18a captured bytes after the accepted logout reply".into());
    }
    let logout_vitals = *client
        .actor_vitals()
        .ok_or("C18a missing final logout vitals")?;
    let logout_sequence = client.last_server_sequence();
    let times = server_frame_timestamps(session)?;
    let logout_elapsed_ms = server_elapsed(&times, result.result_server_sequence, cast_ms)?;
    collect_events(&mut client, Some(&mut observation), None)?;
    let mut logout_history = regeneration.clone();
    logout_history.push(debit);
    let mut post_conjure: Vec<_> = observation.regeneration.into_iter().filter(|row| row.0 > debit.0).collect();
    stamp_mana_history(&mut post_conjure, &times, cast_ms)?;
    logout_history.extend(post_conjure);
    if fed_since.elapsed() >= MEAT_SATIETY
        || !oteryn_dev_client::qualification_mana_history_with_conjure(
            (vitals_sequence, after.mana, after.soul), &logout_history, after.max_mana,
            (logout_sequence.saturating_add(1), logout_vitals.mana, logout_vitals.soul), debit.0, logout_elapsed_ms,
        )
    {
        return Err(format!("C18a unexplained logout vitals: debit={debit:?} saved={logout_vitals:?} history={logout_history:?}").into());
    }

    drop(client);
    let mut fresh = connect_character(clients, 0xcb, 0).await?;
    if fresh.join_snapshot().game_session_id == session {
        return Err("C18a relog reused the cast session".into());
    }
    if fresh.session_mut().combat_state().is_none_or(|state| state.in_fight) {
        return Err("C18a fresh admission did not preserve the unlocked combat state".into());
    }
    let saved_tile = rest;
    if tile(fresh.world_spatial().actor_position)? != saved_tile {
        return Err("C18a relog did not retain the fixed outdoor tile".into());
    }
    let fresh_inventory = fresh.inventory().ok_or("C18a relogged inventory absent")?;
    if durable_inventory(fresh_inventory) != durable_inventory(&inventory_after) {
        return Err("C18a full visible inventory changed across relog".into());
    }
    let fresh_vitals = *fresh.actor_vitals().ok_or("C18a missing relogged vitals")?;
    if (fresh_vitals.mana, fresh_vitals.soul) != (logout_vitals.mana, logout_vitals.soul) {
        return Err(format!("C18a relog vitals differ after Scorch: expected mana={} soul={}, observed mana={} soul={}", logout_vitals.mana, logout_vitals.soul, fresh_vitals.mana, fresh_vitals.soul).into());
    }
    let fresh_inventory = fresh_inventory.clone();
    let fresh_nested = nested_inventory(&mut fresh, blank, missile).await?;
    if fresh_nested != nested_before {
        return Err("C18a nested container contents changed across relog".into());
    }
    verify_durable_readback(
        clients, session, conjure_command, saved_tile, &fresh_vitals, conjure_debit.value.soul,
        &item_index, (&fresh_inventory, &fresh_nested),
    ).await?;
    if logout_vitals.mana >= logout_vitals.max_mana || logout_vitals.soul >= 100 {
        return Err(format!(
            "C18a logout mana {} equals capacity {}; a full-mana reset would pass",
            logout_vitals.mana, logout_vitals.max_mana
        )
        .into());
    }
    evidence(&format!(
        "SEAM_EVIDENCE c18a_mana before={} pre_cast_sequence={pre_cast_sequence} cast_sequence={result_server_sequence} charge={} vitals_sequence={vitals_sequence} logout={} logout_sequence={logout_sequence} relog={}",
        before.mana, after.mana, logout_vitals.mana, fresh_vitals.mana
    ));
    walk_once(&mut fresh, world, &spawn_cells, CAST_TILE, None).await?;
    let relogged = fresh
        .world_entities()
        .and_then(|entities| entities.get(&target))
        .ok_or("C18a relog did not observe the same Rat generation")?;
    if !matches!(actor_state(relogged.detail), Some((_, health_percent)) if health_percent == health_after)
    {
        return Err(format!(
            "C18a relog Rat health differs from {health_after}: {:?}",
            relogged.detail
        )
        .into());
    }

    let mut root = std::path::PathBuf::from(required("E2E_ALL_CAPTURE_DIR")?);
    if scenario == "C18a.full" {
        root.push("C18a.full");
        std::fs::create_dir(&root)?;
    }
    std::fs::write(
        root.join("c18a-exchange.bin"),
        &exchange.inbound,
    )?;
    std::fs::write(root.join("c18a-conjure.bin"), &conjure_exchange.inbound)?;
    std::fs::write(root.join("c18a-logout.bin"), &logout_wire.inbound)?;
    std::fs::write(root.join("c18a-intent.bin"), cast_intent)?;
    use std::os::unix::fs::MetadataExt;
    let capture_dir = std::fs::metadata(&root)?;
    let session = uuid_text(session.as_bytes());
    for (name, sequence, payload) in [
        (
            "c18a-cast.json",
            result_server_sequence,
            cast_payload.as_slice(),
        ),
        (
            "c18a-vitals.json",
            vitals_sequence,
            vitals_payload.as_slice(),
        ),
        ("c18a-health.json", health_sequence, health_payload.as_ref()),
        ("c18a-lock.json", lock_sequence, lock_payload.as_slice()),
        (
            "c18a-damage.json",
            damage_sequence,
            damage_payload.as_slice(),
        ),
    ] {
        std::fs::write(
            root.join(name),
            serde_json::to_vec(&serde_json::json!({
                "command_id": command_id,
                "game_session_id": session,
                "payload": payload,
                "server_sequence": sequence,
                "status": status as u32,
            }))?,
        )?;
    }
    let mut proof = serde_json::json!({
            "game_session_id": session,
            "capture_device": capture_dir.dev(),
            "scenario": scenario,
            "capture_inode": capture_dir.ino(),
            "spell": spell.get(),
            "damage": damage_value,
            "damage_sequence": damage_sequence,
            "caster_identity": caster.identity,
            "rat_position": [rat_position.x, rat_position.y, i32::from(rat_position.floor)],
            "caster_generation": caster.generation,
            "mana_before": before.mana,
            "vitals_before": actor_spell::encode_actor_vitals(&before).map_err(|error| format!("{error:?}"))?,
            "mana_after": after.mana,
            "pre_cast_sequence": pre_cast_sequence,
            "vitals_sequence": vitals_sequence,
            "logout_sequence": logout_sequence,
            "wrapper": wrapper,
            "regeneration": regeneration,
            "conjure_sequence": conjure_sequence,
            "mana_before_conjure": before_conjure.mana,
            "soul_before_conjure": before_conjure.soul,
            "mana_logout": logout_vitals.mana,
            "soul_logout": logout_vitals.soul,
            "mana_relog": fresh_vitals.mana,
            "soul_before": before.soul,
            "soul_after": after.soul,
            "soul_relog": fresh_vitals.soul,
            "clear_sequence": clear.result_server_sequence,
            "cleared_combat": oteryn_protocol_oteryn::attack::encode_actor_combat_state(&cleared_combat).map_err(|error| format!("{error:?}"))?,
            "clock_before": clock_before,
            "combat_before": oteryn_protocol_oteryn::attack::encode_actor_combat_state(&combat_before).map_err(|error| format!("{error:?}"))?,
            "combat_after": oteryn_protocol_oteryn::attack::encode_actor_combat_state(&combat_after).map_err(|error| format!("{error:?}"))?,
            "relog_session_id": uuid_text(fresh.join_snapshot().game_session_id.as_bytes()),
            "command_id": command_id,
            "cast_sequence": result_server_sequence,
            "health_sequence": health_sequence,
            "identity": target.identity,
            "generation": target.generation,
            "before": health_before,
            "after": health_after,
            "capabilities": capabilities,
    });
    proof["cast_send_offset"] = serde_json::json!(cast_send_offset);
    proof["logout_elapsed_ms"] = serde_json::json!(logout_elapsed_ms);
    proof["logout_history"] = serde_json::json!(logout_history);
    proof["conjure_debit_sequence"] = serde_json::json!(debit.0);
    std::fs::write(root.join("c18a-proof.json"), serde_json::to_vec(&proof)?)?;
    let capture_name = root
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .ok_or("C18a capture directory lacks a run name")?;
    evidence(&format!(
        "SEAM_EVIDENCE c18a_capture_binding directory={capture_name} session={session}"
    ));
    Ok((root, session, command_id))
}

async fn verify_durable_readback(
    clients: &SeamClients<'_>,
    cast_session: oteryn_protocol_oteryn::GameSessionId,
    conjure_command: u64,
    saved_tile: TilePos,
    vitals: &actor_spell::ActorVitals,
    conjure_soul: u32,
    index: &crate::content::item_ref::ItemDefinitionIndex,
    carried: (&items::CharacterInventory, &[(Vec<usize>, Vec<items::ItemEntry>)]),
) -> TestResult {
    use sqlx::Connection;
    let (inventory, nested) = carried;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let character = clients.characters[0].as_slice();
    let saved: (i32, i32, i16, Option<i32>, Option<i32>) = sqlx::query_as(
        "SELECT tile_x, tile_y, tile_floor, health, mana FROM game_character_last_positions
         WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid",
    )
    .bind(character)
    .bind(clients.world.as_slice())
    .fetch_one(&mut database)
    .await?;
    if saved != (
        i32::from(saved_tile.x), i32::from(saved_tile.y), i16::from(-saved_tile.floor),
        Some(i32::try_from(vitals.health)?), Some(i32::try_from(vitals.mana)?),
    ) {
        return Err(format!("C18a durable position or vitals disagree with relog: {saved:?}").into());
    }
    let soul: i64 = sqlx::query_scalar(
        "SELECT (convert_from(cost, 'UTF8')::jsonb->>'soul_after')::bigint
         FROM game_spell_item_receipts
         WHERE character_id=encode($1,'hex')::uuid AND game_session_id=encode($2,'hex')::uuid
           AND command_id=$3::text::numeric",
    )
    .bind(character)
    .bind(cast_session.as_bytes().as_slice())
    .bind(conjure_command.to_string())
    .fetch_one(&mut database)
    .await?;
    if soul != i64::from(conjure_soul) || soul != i64::from(vitals.soul) {
        return Err(format!("C18a durable conjure soul {soul} disagrees with relog {}", vitals.soul).into());
    }
    let stored: Vec<(i16, String, String, String, i64)> = sqlx::query_as(
        "SELECT location, definition_family, definition_production_key, definition_revision_ref, quantity
         FROM (
           SELECT 0::smallint AS location, 0::numeric AS ordinal, item_instance_id
           FROM game_item_container_slots
           WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid
           UNION ALL
           SELECT 1, placement_ordinal, item_instance_id
           FROM game_item_container_entries
           WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid
           UNION ALL
           SELECT (slot+1)::smallint, 0, item_instance_id FROM game_character_equipment_slots
           WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid
         ) AS custody JOIN game_item_instances USING (item_instance_id)
         ORDER BY location, ordinal DESC",
    )
    .bind(character)
    .bind(clients.world.as_slice())
    .fetch_all(&mut database)
    .await?;
    let mut persisted = stored.into_iter().map(|(location, family, key, revision, quantity)| {
        let location = if location >= 2 {
            let slot = items::wire_slot(u8::try_from(location - 1)?)
                .ok_or("C18a durable equipment slot has no wire identity")?;
            slot as i16 + 1
        } else {
            location
        };
        let reference = index.definition_ref(&family, &key, &revision)
            .ok_or("C18a durable carried definition has no wire identity")?;
        Ok((location, reference, quantity))
    }).collect::<TestResult<Vec<_>>>()?;
    persisted.sort_by_key(|(location, _, _)| *location);
    let visible = inventory.main_backpack.iter().map(|entry| (0, entry))
        .chain(inventory.entries.iter().map(|entry| (1, entry)))
        .chain(inventory.equipment.iter().map(|entry| (entry.slot as i16 + 1, &entry.item)))
        .map(|(location, entry)| (location, entry.item_definition_ref, i64::from(entry.count.get())))
        .collect::<Vec<_>>();
    if persisted != visible {
        return Err(format!("C18a durable carried stacks differ from relog: {persisted:?} != {visible:?}").into());
    }
    let stored_nested: Vec<(Vec<i64>, String, String, String, i64)> = sqlx::query_as(
        "WITH RECURSIVE bag_tree AS (
           SELECT e.item_instance_id,
                  ARRAY[row_number() OVER (ORDER BY e.placement_ordinal DESC) - 1] AS path
           FROM game_item_container_entries e JOIN game_item_instances i USING (item_instance_id)
           WHERE e.character_id=encode($1,'hex')::uuid AND e.world_id=encode($2,'hex')::uuid
             AND i.definition_production_key NOT IN ('oteryn:item.tibia.i3147','oteryn:item.tibia.i3174')
           UNION ALL
           SELECT child.item_instance_id, parent.path || child.position
           FROM bag_tree parent
           CROSS JOIN LATERAL (
             SELECT n.item_instance_id, row_number() OVER (ORDER BY n.placement_ordinal DESC) - 1 AS position
             FROM game_item_nested_entries n WHERE n.parent_item_instance_id=parent.item_instance_id
           ) child
           WHERE cardinality(parent.path) < 9
         )
         SELECT path, definition_family, definition_production_key, definition_revision_ref, quantity
         FROM bag_tree JOIN game_item_instances USING (item_instance_id)
         WHERE cardinality(path) > 1 ORDER BY path",
    )
    .bind(character)
    .bind(clients.world.as_slice())
    .fetch_all(&mut database)
    .await?;
    let persisted_nested = stored_nested.into_iter().map(|(path, family, key, revision, count)| {
        let reference = index.definition_ref(&family, &key, &revision)
            .ok_or("C18a durable nested definition has no wire identity")?;
        let path = path.into_iter().map(usize::try_from).collect::<Result<Vec<_>, _>>()?;
        Ok((path, reference, count))
    }).collect::<TestResult<Vec<_>>>()?;
    let mut visible_nested = nested.iter().flat_map(|(path, entries)| {
        entries.iter().enumerate().map(move |(position, entry)| {
            let mut path = path.clone();
            path.push(position);
            (path, entry.item_definition_ref, i64::from(entry.count.get()))
        })
    }).collect::<Vec<_>>();
    visible_nested.sort_by(|left, right| left.0.cmp(&right.0));
    if persisted_nested != visible_nested {
        return Err(format!("C18a durable nested stacks differ from relog: {persisted_nested:?} != {visible_nested:?}").into());
    }
    Ok(())
}

async fn write_live_admission(
    root: &std::path::Path,
    session: String,
    cast_command: u64,
    capture: &oteryn_dev_client::QualificationExchange,
) -> TestResult {
    use oteryn_protocol_oteryn::{MessageType, decode_server_accepted, decode_wire_envelope};
    let mut incoming = capture.inbound.as_slice();
    let (start, generation) = loop {
        let start = capture.inbound.len() - incoming.len();
        let frame = oteryn_dev_client::native_session::read_frame(&mut incoming).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::ServerAccepted {
            let accepted = decode_server_accepted(envelope.payload())?;
            if uuid_text(accepted.game_session_id.as_bytes()) == session {
                break (start, accepted.connection_generation);
            }
        }
    };

    let mut prior_commands = Vec::new();
    let mut outbound = capture.outbound.as_slice();
    while !outbound.is_empty() {
        let offset = capture.outbound.len() - outbound.len();
        let frame = oteryn_dev_client::native_session::read_frame(&mut outbound).await?;
        let envelope = decode_wire_envelope(&frame)?;
        // Never persist bootstrap admission material or earlier sessions' commands.
        if envelope.message_type() != MessageType::ClientCommand
            || envelope.connection_generation() != generation
        {
            continue;
        }
        let command = envelope.client_command(generation)?;
        let read_offset = capture.write_offsets.iter()
            .find_map(|&(write, read)| (write == offset).then_some(read))
            .ok_or("C18a journey has no write boundary for a command")?;
        if read_offset < start {
            continue;
        }
        if command.command_id == cast_command {
            std::fs::write(root.join("c18a-admission.bin"), &capture.inbound[start..read_offset])?;
            std::fs::write(root.join("c18a-admission-commands.json"), serde_json::to_vec(&prior_commands)?)?;
            seal_capture(root)?;
            return Ok(());
        }
        prior_commands.push((read_offset - start, frame));
    }
    Err("C18a journey ended before the original Scorch command".into())
}

fn seal_capture(root: &std::path::Path) -> TestResult {
    use sha2::{Digest, Sha256};
    let directory = root.file_name().and_then(std::ffi::OsStr::to_str)
        .ok_or("C18a capture directory lacks a run name")?;
    for entry in std::fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str().filter(|name| name.starts_with("c18a-")) else {
            continue;
        };
        let digest = Sha256::digest(std::fs::read(entry.path())?)
            .iter().map(|byte| format!("{byte:02x}")).collect::<String>();
        evidence(&format!("c18a_capture_digest directory={directory} file={name} sha256={digest}"));
    }
    Ok(())
}

async fn trace_turn_frames(
    mut inbound: &[u8],
    caster: oteryn_dev_client::EntityRef,
    capabilities: &[u32],
    preceding: u64,
    position: oteryn_protocol_oteryn::world_spatial::ActorPosition,
    facing: StepDirection,
) -> TestResult<Option<u64>> {
    use oteryn_protocol_oteryn::{MessageType, decode_state_delta, decode_wire_envelope};
    use oteryn_protocol_oteryn::world_spatial_entities as entities;
    let mut observed = None;
    while !inbound.is_empty() {
        let frame = oteryn_dev_client::native_session::read_frame(&mut inbound).await?;
        let envelope = decode_wire_envelope(&frame)?;
        let sequence = envelope.server_sequence();
        let kind = envelope.message_type();
        if kind != MessageType::StateDelta {
            evidence(&format!("c18a_turn_frame sequence={sequence} kind={kind:?}"));
            continue;
        }
        let delta = decode_state_delta(envelope.payload())?;
        evidence(&format!("c18a_turn_frame sequence={sequence} domain={} delta={}", delta.domain_id, delta.delta_type));
        if (delta.domain_id, delta.delta_type) == (
            oteryn_protocol_oteryn::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
            entities::DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
        ) {
            let (changes, _, _) = entities::decode_world_spatial_entities_delta_with_sidecar(
                delta.payload, entities::EntityFields::selected(capabilities),
            ).map_err(|error| format!("C18a TURN entity frame {sequence} cannot decode: {error:?}"))?;
            let own = changes.enter.iter().chain(&changes.update)
                .find(|entry| entry.entity == caster);
            if let Some(own) = own
                && is_fresh_turn(sequence, preceding, own, position, facing)
            {
                observed = Some(sequence);
            }
            evidence(&format!(
                "c18a_turn_entity_frame sequence={sequence} caster={caster:?} own={own:?}"
            ));
        }
    }
    Ok(observed)
}

fn is_fresh_turn(
    sequence: u64,
    preceding: u64,
    own: &oteryn_protocol_oteryn::world_spatial_entities::WorldSpatialEntity,
    position: oteryn_protocol_oteryn::world_spatial::ActorPosition,
    facing: StepDirection,
) -> bool {
    sequence > preceding && own.position == position
        && matches!(actor_state(own.detail), Some((direction, _)) if direction == facing)
}

async fn received_cast_payload(
    mut inbound: &[u8],
    command_id: u64,
) -> TestResult<(u64, CommandStatus, Vec<u8>)> {
    use oteryn_protocol_oteryn::{MessageType, decode_command_result, decode_wire_envelope};
    while !inbound.is_empty() {
        let frame = oteryn_dev_client::native_session::read_frame(&mut inbound).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::CommandResult {
            let received = decode_command_result(envelope.payload())?;
            if received.command_id != command_id {
                return Err("C18a original cast reply does not match the exchange".into());
            }
            return Ok((
                envelope.server_sequence(),
                received.status,
                received.payload.to_vec(),
            ));
        }
    }
    Err("C18a original cast reply absent from inbound capture".into())
}

#[derive(Debug)]
enum RatPlacementRefusal {
    Fixture(String),
    InvalidReceipt,
    ProjectionDeadline,
}

impl std::fmt::Display for RatPlacementRefusal {
    fn fmt(&self, format: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Fixture(reason) => {
                write!(format, "C18a_exact_rat_placement_refused reason={reason}")
            }
            Self::InvalidReceipt => format.write_str("C18a_exact_rat_placement_invalid_receipt"),
            Self::ProjectionDeadline => {
                format.write_str("C18a_exact_rat_placement_projection_deadline")
            }
        }
    }
}

impl std::error::Error for RatPlacementRefusal {}

async fn place_exact_rat(
    client: &mut oteryn_dev_client::DevClientSession,
    mut clock: Option<&mut (u64, Vec<u8>)>,
) -> TestResult<oteryn_dev_client::EntityRef> {
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let request = format!("{},{},{}:oteryn:creature.rat", RAT_TILE.x, RAT_TILE.y, -RAT_TILE.floor);
    let before_spawn = client.last_server_sequence();
    let receipt = request_fixture_control(session, "--spawn-at", request)
        .await
        .map_err(RatPlacementRefusal::Fixture)?;
    let target = parse_spawned_entity(&receipt).map_err(|_| RatPlacementRefusal::InvalidReceipt)?;
    let fields = oteryn_protocol_oteryn::world_spatial_entities::EntityFields::selected(
        client.selected_capabilities(),
    );
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        use oteryn_protocol_oteryn::world_spatial_entities::decode_world_spatial_entities_delta_with_sidecar;
        let frame = client
            .session_mut()
            .raw_world_entity_deltas()
            .iter()
            .filter(|frame| frame.server_sequence > before_spawn)
            .find(|frame| {
                decode_world_spatial_entities_delta_with_sidecar(&frame.payload, fields)
                    .is_ok_and(|(delta, _, _)| {
                        super::harness_support::exact_visible_actor(
                            delta.enter.iter().chain(&delta.update),
                            target,
                            "Rat",
                        )
                        .is_ok_and(|entity| {
                            entity.kind == oteryn_dev_client::EntityKind::Creature
                                && tile(entity.position).ok() == Some(RAT_TILE)
                        })
                    })
            });
        if let Some(frame) = frame {
            evidence(&format!(
                "FIXTURE_PLACEMENT C18a target={target:?} frame_sequence={}",
                frame.server_sequence
            ));
            return Ok(target);
        }
        if tokio::time::Instant::now() >= deadline {
            let current = client.world_entities().and_then(|view| view.get(&target));
            evidence(&format!(
                "c18a_rat_placement_timeout target={target:?} tile={RAT_TILE:?} before={before_spawn} last={} current={current:?}",
                client.last_server_sequence()
            ));
            return Err(RatPlacementRefusal::ProjectionDeadline.into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
        collect_events(client, None, clock.as_deref_mut())?;
    }
}

fn fixed_cast_route(
    client: &oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    spawn_cells: &std::collections::BTreeSet<TilePos>,
    goal: TilePos,
) -> TestResult<Vec<StepDirection>> {
    let start = tile(client.world_spatial().actor_position)?;
    route_avoiding(
        world,
        start,
        |at| at == goal,
        |at| !spawn_cells.contains(&at),
    )
    .ok_or_else(|| format!("C18a fixed route unavailable: {start:?} -> {goal:?}").into())
}

async fn walk_once(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    spawn_cells: &std::collections::BTreeSet<TilePos>,
    goal: TilePos,
    clock: Option<&mut (u64, Vec<u8>)>,
) -> TestResult {
    let path = fixed_cast_route(client, world, spawn_cells, goal)?;
    walk_path(client, world, spawn_cells, &path, goal, None, clock).await.map(drop)
}

async fn walk_to_vendor(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
) -> TestResult {
    let start = tile(client.world_spatial().actor_position)?;
    let goal = path.iter().try_fold(start, |at, &direction| destination(world, at, direction))
        .ok_or("C18a vendor route has an invalid landing")?;
    walk_path(client, world, &Default::default(), path, goal, None, None).await?;
    Ok(())
}

async fn walk_path(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    spawn_cells: &std::collections::BTreeSet<TilePos>,
    path: &[StepDirection],
    goal: TilePos,
    mut vitals: Option<&mut CastObservation>,
    mut clock: Option<&mut (u64, Vec<u8>)>,
) -> TestResult<Aggressors> {
    let mut aggressors = Aggressors::new();
    let started = tokio::time::Instant::now();
    for (index, &direction) in path.iter().enumerate() {
        let from = tile(client.world_spatial().actor_position)?;
        let expected =
            destination(world, from, direction).ok_or("C18a route lost its planned landing")?;
        if spawn_cells.contains(&expected) {
            return Err(format!("C18a planned route crosses a spawn cell: {expected:?}").into());
        }
        wait_for_walk_tile(client, expected, vitals.as_deref_mut(), clock.as_deref_mut()).await?;
        let command = client.next_command_id();
        let frame_before = client.last_server_sequence();
        let trace_boundary = matches!(command, 209 | 210);
        if trace_boundary {
            evidence(&format!(
                "c18a_walk_send command={command} step={} goal={goal:?} from={from:?} to={expected:?} direction={direction:?} last_frame={frame_before} walk_elapsed_ms={}",
                index + 1,
                started.elapsed().as_millis()
            ));
        }
        let (result, exchange) = if trace_boundary {
            let (result, exchange) =
                oteryn_dev_client::capture_qualification_exchange(client.step(direction)).await;
            (result, Some(exchange))
        } else {
            (client.step(direction).await, None)
        };
        let last_sent = match exchange {
            Some(exchange) => last_sent_command(&exchange.outbound).await,
            None => result.as_ref().ok().map(|outcome| outcome.command_id),
        };
        let outcome = match result {
            Ok(outcome) => outcome,
            Err(error) => {
                log_client_close(client, &error, "step", command, last_sent, started);
                return Err(error.into());
            }
        };
        if trace_boundary {
            evidence(&format!(
                "c18a_walk_reply command={command} sent_command={last_sent:?} result_frame={} last_frame={}",
                outcome.result_server_sequence,
                client.last_server_sequence()
            ));
        }
        let actual = tile(client.world_spatial().actor_position)?;
        if outcome.status != CommandStatus::Accepted
            || outcome.disposition != StepDisposition::Moved
            || outcome.world_spatial_delta.is_none()
            || actual != expected
        {
            let occupants: Vec<_> = client
                .world_entities()
                .into_iter()
                .flat_map(|view| view.iter())
                .filter(|entity| tile(entity.position).ok() == Some(expected))
                .map(|entity| (entity.entity, entity.kind, entity.display_name))
                .collect();
            evidence(&format!("C18a first step failed: command={command} sequence={} outcome={outcome:?}", outcome.result_server_sequence));
            if outcome.disposition == StepDisposition::Blocked {
                let blocker = route_occupant(actual == from, occupants.iter().map(|entry| entry.0))?;
                evidence(&format!("C18a blocked planned step command={command} blocker={blocker:?}"));
            }
            return Err(format!("C18a first step failed: from={from:?} direction={direction:?} expected={expected:?} actual={actual:?} outcome={outcome:?} observed_destination_occupants={occupants:?}").into());
        }
        verdict::Harness::global().progress("walk");
        aggressors.extend(collect_events(client, vitals.as_deref_mut(), clock.as_deref_mut())?.aggressors);
        if outcome.step_wait_ms != 0
            && let Err(error) = client
                .service_liveness(Duration::from_millis(u64::from(outcome.step_wait_ms)))
                .await
            {
                log_client_close(
                    client,
                    &error,
                    "pacing",
                    command,
                    Some(outcome.command_id),
                    started,
                );
                return Err(error.into());
        }
    }
    aggressors.extend(collect_events(client, vitals, clock)?.aggressors);
    if tile(client.world_spatial().actor_position)? != goal {
        return Err("C18a fixed route did not reach its goal".into());
    }
    Ok(aggressors)
}

async fn last_sent_command(mut outbound: &[u8]) -> Option<u64> {
    use oteryn_protocol_oteryn::{MessageType, decode_wire_envelope};
    let mut last = None;
    while !outbound.is_empty() {
        let Ok(frame) = oteryn_dev_client::native_session::read_frame(&mut outbound).await else {
            break;
        };
        let Ok(envelope) = decode_wire_envelope(&frame) else {
            break;
        };
        if envelope.message_type() == MessageType::ClientCommand {
            last = Some(
                envelope
                    .client_command(envelope.connection_generation())
                    .ok()?
                    .command_id,
            );
        }
    }
    last
}

fn log_client_close(
    client: &oteryn_dev_client::DevClientSession,
    error: &oteryn_dev_client::DevClientError,
    phase: &str,
    command: u64,
    last_sent: Option<u64>,
    started: tokio::time::Instant,
) {
    use oteryn_dev_client::{DevClientError, SessionError};
    let cause = match error {
        DevClientError::Context { source, .. } => source.as_ref(),
        error => error,
    };
    let (observed_close, timeout) = match cause {
        DevClientError::Session(SessionError::Timeout(phase)) | DevClientError::Timeout(phase) => {
            ("client_deadline", Some(*phase))
        }
        DevClientError::Session(SessionError::ServerProtocolError { .. }) => {
            ("server_protocol_error", None)
        }
        DevClientError::Session(SessionError::Io(error)) | DevClientError::Io(error)
            if error.kind() == std::io::ErrorKind::UnexpectedEof =>
        {
            ("peer_eof", None)
        }
        _ => ("undetermined", None),
    };
    evidence(&format!(
        "c18a_client_close observed_close={observed_close} phase={phase} attempted_command={command} sent_command={last_sent:?} last_frame={} client_timeout={timeout:?} frame_deadline_ms=20000 phase_elapsed_ms={} error={error}",
        client.last_server_sequence(),
        started.elapsed().as_millis()
    ));
}

async fn sent_cast_intent(
    exchange: &oteryn_dev_client::QualificationExchange,
    command_id: u64,
) -> TestResult<(Vec<u8>, usize)> {
    use oteryn_protocol_oteryn::{MessageType, decode_wire_envelope};
    let mut intent = None;
    let mut outbound = exchange.outbound.as_slice();
    while !outbound.is_empty() {
        let offset = exchange.outbound.len() - outbound.len();
        let frame = oteryn_dev_client::native_session::read_frame(&mut outbound).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::ClientCommand {
            let command = envelope.client_command(envelope.connection_generation())?;
            if command.command_id != command_id
                || command.command_type != oteryn_protocol_oteryn::actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT
                || intent.is_some()
            {
                return Err("C18a captured an unexpected outbound command".into());
            }
            let &(_, inbound) = exchange.write_offsets.iter().rev()
                .find(|&&(written, _)| written <= offset)
                .ok_or("C18a cast send missing transport offset")?;
            intent = Some((command.payload.to_vec(), inbound));
        }
    }
    intent.ok_or_else(|| "C18a original outbound cast intent absent".into())
}

async fn log_damage_diagnostic(
    client: &mut oteryn_dev_client::DevClientSession,
    target: oteryn_dev_client::EntityRef,
    after_sequence: u64,
    damage: Option<(u64, u64)>,
) {
    use oteryn_protocol_oteryn::world_spatial_entities as wire;
    let fields = wire::EntityFields::selected(client.selected_capabilities());
    for frame in client.session_mut().raw_world_entity_deltas() {
        if frame.server_sequence <= after_sequence {
            continue;
        }
        let decoded =
            wire::decode_world_spatial_entities_delta_with_sidecar(&frame.payload, fields);
        let detail = decoded.as_ref().ok().and_then(|(delta, _, _)| {
            delta
                .enter
                .iter()
                .chain(&delta.update)
                .find(|entity| entity.entity == target)
        });
        evidence(&format!(
            "SEAM_EVIDENCE c18a_health_frame sequence={} target={detail:?} decoded={}",
            frame.server_sequence,
            decoded.is_ok()
        ));
    }
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let authority = authoritative_damage(&session, target).await;
    evidence(&format!(
        "SEAM_EVIDENCE c18a_damage_diagnostic presentation={damage:?} server={authority:?}"
    ));
}

async fn authoritative_damage(
    session: &str,
    target: oteryn_dev_client::EntityRef,
) -> TestResult<(u64, String)> {
    let identity = target.identity.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
    let reply = tokio::time::timeout(
        Duration::from_secs(2),
        request_fixture_control(
            session.to_owned(),
            "--inspect-damage",
            format!("{identity} {}", target.generation),
        ),
    ).await??;
    let fields = reply.split_whitespace().collect::<Vec<_>>();
    let ["damage", total, corpse] = fields.as_slice() else {
        return Err(format!("C18a invalid authoritative damage reply: {reply:?}").into());
    };
    if corpse.len() != 32 || !corpse.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("C18a invalid authoritative damage target receipt".into());
    }
    Ok((total.parse()?, (*corpse).to_owned()))
}

async fn received_state_payload(mut inbound: &[u8], sequence: u64, domain: u32, kind: u32) -> TestResult<Vec<u8>> {
    use oteryn_protocol_oteryn::{MessageType, decode_state_delta, decode_wire_envelope};
    while !inbound.is_empty() {
        let frame = oteryn_dev_client::native_session::read_frame(&mut inbound).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::StateDelta
            && envelope.server_sequence() == sequence
        {
            let delta = decode_state_delta(envelope.payload())?;
            if (delta.domain_id, delta.delta_type)
                == (domain, kind)
            {
                return Ok(delta.payload.to_vec());
            }
        }
    }
    Err(format!("C18a original state frame absent: sequence={sequence} domain={domain} delta={kind}").into())
}

async fn verify_pre_send_frames(
    mut inbound: &[u8],
    mut sequence: u64,
    vitals: actor_spell::ActorVitals,
) -> TestResult<u64> {
    use oteryn_protocol_oteryn::{MessageType, decode_state_delta, decode_wire_envelope};
    while !inbound.is_empty() {
        let frame = oteryn_dev_client::native_session::read_frame(&mut inbound).await?;
        let envelope = decode_wire_envelope(&frame)?;
        sequence = sequence.max(envelope.server_sequence());
        if envelope.message_type() != MessageType::StateDelta {
            continue;
        }
        let delta = decode_state_delta(envelope.payload())?;
        if delta.domain_id == actor_spell::STATE_DOMAIN_ACTOR_VITALS {
            let observed = actor_spell::decode_actor_vitals(delta.payload)
                .map_err(|error| format!("C18a malformed pre-send stats: {error:?}"))?;
            if observed != vitals {
                return Err(format!("C18a stats changed before cast was sent: frame={sequence} expected={vitals:?} actual={observed:?}").into());
            }
        }
        if delta.domain_id == attack::STATE_DOMAIN_ACTOR_COMBAT_STATE {
            let state = attack::decode_actor_combat_state(delta.payload)
                .map_err(|error| format!("C18a malformed pre-send combat state: {error:?}"))?;
            if state.in_fight {
                return Err(format!("C18a combat lock appeared before cast send: frame={sequence} actual={state:?}").into());
            }
        }
    }
    Ok(sequence)
}

async fn first_cast_vitals(
    mut inbound: &[u8],
    preceding_sequence: u64,
    before: actor_spell::ActorVitals,
) -> TestResult<Option<(u64, Vec<u8>, actor_spell::ActorVitals)>> {
    use oteryn_protocol_oteryn::{MessageType, decode_state_delta, decode_wire_envelope};
    while !inbound.is_empty() {
        let frame = oteryn_dev_client::native_session::read_frame(&mut inbound).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::StateDelta {
            let delta = decode_state_delta(envelope.payload())?;
            if delta.domain_id == actor_spell::STATE_DOMAIN_ACTOR_VITALS {
                if delta.delta_type != actor_spell::DELTA_TYPE_ACTOR_VITALS_V1 {
                    return Err("C18a unexpected stats delta type".into());
                }
                let sequence = envelope.server_sequence();
                let after = actor_spell::decode_actor_vitals(delta.payload)
                    .map_err(|error| format!("C18a malformed cast vitals: {error:?}"))?;
                if sequence <= preceding_sequence || after != before {
                    if !oteryn_dev_client::qualification_scorch_charge(preceding_sequence, sequence, before, after) {
                        return Err(format!("C18a wrong first cast stats change: pre_send={preceding_sequence} frame={sequence} before={before:?} actual={after:?}").into());
                    }
                    return Ok(Some((sequence, delta.payload.to_vec(), after)));
                }
            }
        }
    }
    Ok(None)
}

fn server_frame_timestamps(
    session: crate::foundation::GameSessionId,
) -> TestResult<BTreeMap<u64, u64>> {
    let mut times = BTreeMap::new();
    let session = uuid_text(session.as_bytes());
    let prefix = format!("c18a_server_frame session={session} sequence=");
    let log = std::fs::read_to_string(required("NODE_BOOT_CAST_EVIDENCE_LOG")?)?;
    for line in log.lines().filter(|line| line.contains(&prefix)) {
        let entry = oteryn_error_codes::parse_line(line)
            .map_err(|error| format!("C18a invalid Server frame diagnostic: {error:?}"))?;
        let sequence = entry.detail.as_deref().and_then(|detail| detail.strip_prefix(&prefix))
            .ok_or("C18a missing Server frame sequence")?.parse()?;
        if times.insert(sequence, entry.ts).is_some() {
            return Err(format!("C18a duplicate Server frame timestamp for frame {sequence}").into());
        }
    }
    Ok(times)
}

fn server_elapsed(times: &BTreeMap<u64, u64>, sequence: u64, origin_ms: u64) -> TestResult<u64> {
    times.get(&sequence).and_then(|ms| ms.checked_sub(origin_ms))
        .ok_or_else(|| format!("C18a missing or early Server timestamp for frame {sequence}").into())
}

fn stamp_mana_history(
    history: &mut [(u64, u32, u32, u64)],
    times: &BTreeMap<u64, u64>,
    cast_ms: u64,
) -> TestResult {
    for (sequence, _, _, elapsed_ms) in history {
        *elapsed_ms = server_elapsed(times, *sequence, cast_ms)?;
    }
    Ok(())
}

struct CombatLockTrace {
    log: std::fs::File,
    pending: String,
    generation: u64,
    actor: Option<String>,
    anchor: Option<(u128, u128)>,
    last: Option<String>,
    expiry: u128,
    last_server_ms: Option<u64>,
    unlock_sample: Option<(u128, u128)>,
}

impl CombatLockTrace {
    fn open(generation: u64) -> TestResult<Self> {
        use std::io::{Seek, SeekFrom};
        let mut log = std::fs::File::open(required("NODE_BOOT_CAST_EVIDENCE_LOG")?)?;
        log.seek(SeekFrom::End(0))?;
        Ok(Self {
            log, pending: String::new(), generation, actor: None, anchor: None, last: None, expiry: 0, last_server_ms: None, unlock_sample: None,
        })
    }

    fn deadline_ms(&mut self) -> TestResult<u128> {
        use std::io::Read;
        self.log.read_to_string(&mut self.pending)?;
        let Some(end) = self.pending.rfind('\n') else {
            return self.projected_deadline_ms();
        };
        let lines: String = self.pending.drain(..=end).collect();
        for line in lines.lines().filter(|line| line.contains("combat_lock_renewed ") || line.contains("combat_lock_unlocked ")) {
            let parsed = oteryn_error_codes::parse_line(line)
                .map_err(|error| format!("C18a invalid renewal log: {error:?}"))?;
            let Some(detail) = parsed.detail.as_deref() else { continue };
            let fields: Vec<_> = detail.split_whitespace().collect();
            if let ["combat_lock_unlocked", actor, now, expiry] = fields.as_slice() {
                if let Some((local_id, generation)) = actor.strip_prefix("actor=")
                    .and_then(|value| value.split_once('/'))
                    && self.actor.as_deref() == Some(local_id)
                    && generation.parse::<u64>()? == self.generation
                {
                    let now = now.strip_prefix("now_us=").ok_or("C18a invalid unlock sample")?.parse()?;
                    let expiry = expiry.strip_prefix("expires_at_us=").ok_or("C18a invalid unlock deadline")?.parse()?;
                    if self.unlock_sample.is_none() {
                        evidence(&format!("C18a first server unlock sample: {line}"));
                        self.unlock_sample = Some((now, expiry));
                    }
                }
                continue;
            }
            let ["combat_lock_renewed", actor, cause, "lock=in_fight", expiry, tile] = fields.as_slice()
            else { continue };
            let (local_id, generation) = actor.strip_prefix("actor=")
                .and_then(|actor| actor.split_once('/')).ok_or("C18a malformed renewal actor")?;
            if generation.parse::<u64>()? != self.generation {
                continue;
            }
            let expiry: u128 = expiry.strip_prefix("expires_at_us=")
                .ok_or("C18a malformed renewal expiry")?.parse()?;
            if let Some(bound) = &self.actor {
                if bound != local_id || expiry <= self.expiry {
                    continue;
                }
            } else {
                let cast_tile = format!("tile=({},{},{})", CAST_TILE.x, CAST_TILE.y, CAST_TILE.floor.unsigned_abs());
                if *cause != "cause=attack" || *tile != cast_tile {
                    continue;
                }
                self.actor = Some(local_id.into());
                // The diagnostic's wall timestamp anchors process-relative owner time.
                self.anchor = Some((u128::from(parsed.ts), expiry));
            }
            self.expiry = expiry;
            self.unlock_sample = None;
            self.last_server_ms = Some(parsed.ts);
            self.last = Some(detail.into());
            evidence(&format!("c18a_lock_renewal server_ts_ms={} {detail}", parsed.ts));
        }
        self.projected_deadline_ms()
    }

    fn require_unlock_sample(&mut self) -> TestResult {
        self.deadline_ms()?;
        let (now, expiry) = self.unlock_sample.ok_or("C18a authoritative unlock sample absent")?;
        if expiry != self.expiry {
            return Err("C18a unlock sample did not name the last Server renewal".into());
        }
        require_renewal_window(Some(now), expiry)?;
        evidence(&format!("c18a_authoritative_unlock now_us={now} expires_at_us={expiry} unlock_minus_expiry_us={}", now - expiry));
        Ok(())
    }

    fn projected_deadline_ms(&self) -> TestResult<u128> {
        let (wall_ms, initial_expiry) = self.anchor.ok_or("C18a initial Scorch renewal absent")?;
        // A watchdog for absent frames. The owner sample alone decides timing parity.
        const DELIVERY_WATCHDOG_MS: u128 = 5_000;
        Ok(wall_ms + INFIGHT_DURATION_MS + CONDITION_TICK_US / 1_000
            + DELIVERY_WATCHDOG_MS + (self.expiry - initial_expiry).div_ceil(1_000))
    }
}

fn lock_trace_time_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

fn trace_setup_combat(client: &oteryn_dev_client::DevClientSession, event: &SessionEvent) {
    use oteryn_protocol_oteryn::analyser::AnalyserFact;
    use presentation::PresentationEventKind as Kind;
    let Some(view) = client.world_entities() else {
        return;
    };
    let own = view.own_identity();
    let position = client.world_spatial().actor_position;
    let at = lock_trace_time_ms();
    match event {
        SessionEvent::ActorCombatState(delta) => evidence(&format!(
            "c18a_lock_condition at_ms={at} sequence={} base={} revision={} caster={own:?} position={position:?} state={:?}",
            delta.server_sequence, delta.base_revision, delta.new_revision, delta.value,
        )),
        SessionEvent::ActorVitals(delta) => evidence(&format!(
            "c18a_lock_vitals at_ms={at} sequence={} caster={own:?} position={position:?} health={} mana={}",
            delta.server_sequence, delta.value.health, delta.value.mana,
        )),
        SessionEvent::WorldSpatialEntities(delta) => {
            for row in delta.value.enter.iter().chain(&delta.value.update) {
                if &row.entity.identity == own {
                    evidence(&format!(
                        "c18a_lock_own_entity at_ms={at} sequence={} caster={:?} position={:?} detail={:?}",
                        delta.server_sequence, row.entity, row.position, row.detail,
                    ));
                }
            }
        }
        SessionEvent::Presentation(delta) | SessionEvent::ItemEffects(delta) => {
            for cue in &delta.value {
                match cue.kind {
                    Kind::ValueText { target, attacker, .. }
                        if &target.identity == own || attacker.is_some_and(|actor| &actor.identity == own) =>
                    {
                        let attacker_position = attacker.and_then(|actor| view.get(&actor)).map(|row| row.position);
                        evidence(&format!(
                            "c18a_lock_contact at_ms={at} sequence={} caster={own:?} position={position:?} attacker_position={attacker_position:?} cue={cue:?}",
                            delta.server_sequence,
                        ));
                    }
                    Kind::SpellWords { caster, .. } if &caster.identity == own => evidence(&format!(
                        "c18a_lock_cast at_ms={at} sequence={} cue={cue:?}", delta.server_sequence
                    )),
                    Kind::Missile { from, to, .. } if from == position || to == position => evidence(&format!(
                        "c18a_lock_missile at_ms={at} sequence={} cue={cue:?}", delta.server_sequence
                    )),
                    _ => {}
                }
            }
        }
        SessionEvent::AnalyserAttributedFacts(delta) => {
            for fact in &delta.value {
                if matches!(fact.fact, AnalyserFact::DamageInput { .. } | AnalyserFact::Impact(_)) {
                    let attacker = fact.attacker.and_then(|actor| view.get(&actor));
                    evidence(&format!(
                        "c18a_lock_analyser at_ms={at} sequence={} caster={own:?} position={position:?} fact={fact:?} attacker_position={:?} attacker_name={:?}",
                        delta.server_sequence, attacker.map(|row| row.position), attacker.and_then(|row| row.display_name),
                    ));
                }
            }
        }
        SessionEvent::AnalyserFacts(delta) => {
            for fact in &delta.value {
                if matches!(fact, AnalyserFact::DamageInput { .. } | AnalyserFact::Impact(_)) {
                    evidence(&format!(
                        "c18a_lock_analyser at_ms={at} sequence={} caster={own:?} position={position:?} fact={fact:?}",
                        delta.server_sequence,
                    ));
                }
            }
        }
        _ => {}
    }
}

type Aggressors = std::collections::BTreeSet<oteryn_dev_client::EntityRef>;

#[derive(Default)]
struct SetupCombatFrames {
    combat: Option<(u64, attack::ActorCombatState)>,
    aggressors: Aggressors,
}

fn collect_events(
    client: &mut oteryn_dev_client::DevClientSession,
    mut history: Option<&mut CastObservation>,
    mut clock: Option<&mut (u64, Vec<u8>)>,
) -> TestResult<SetupCombatFrames> {
    let mut frames = SetupCombatFrames::default();
    for event in client.take_events() {
        use oteryn_protocol_oteryn::analyser::AnalyserFact;
        let incoming = matches!(&event, SessionEvent::AnalyserAttributedFacts(delta)
            if delta.value.iter().any(|fact| matches!(fact.fact, AnalyserFact::DamageInput { .. })));
        if history.is_none() || incoming {
            trace_setup_combat(client, &event);
        }
        if let Some(history) = history.as_deref_mut() {
            history.record(&event)?;
        }
        if let SessionEvent::AnalyserAttributedFacts(delta) = &event {
            frames.aggressors.extend(
                delta
                    .value
                    .iter()
                    .filter(|fact| matches!(fact.fact, AnalyserFact::DamageInput { .. }))
                    .filter_map(|fact| fact.attacker),
            );
        }
        match event {
            SessionEvent::WorldClock(delta) => {
                if let Some(clock) = clock.as_deref_mut() {
                    *clock = (
                        delta.new_revision,
                        world_clock::encode_world_clock(delta.value)
                            .map_err(|error| format!("C18a invalid applied clock: {error:?}"))?,
                    );
                }
            }
            SessionEvent::ActorCombatState(delta) => {
                frames.combat = Some((delta.server_sequence, delta.value));
            }
            _ => {}
        }
    }
    Ok(frames)
}

async fn wait_for_walk_tile(
    client: &mut oteryn_dev_client::DevClientSession,
    landing: TilePos,
    mut vitals: Option<&mut CastObservation>,
    mut clock: Option<&mut (u64, Vec<u8>)>,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    let mut attempt = 0;
    loop {
        let entities = client
            .world_entities()
            .ok_or("C18a walk tile occupancy unavailable")?;
        let occupant = entities.iter().find(|entity| {
            matches!(
                entity.kind,
                oteryn_dev_client::EntityKind::Creature
                    | oteryn_dev_client::EntityKind::Npc
                    | oteryn_dev_client::EntityKind::Player
            ) && tile(entity.position).ok() == Some(landing)
        });
        let Some(occupant) = occupant else {
            return Ok(());
        };
        attempt += 1;
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        evidence(&format!(
            "c18a_walk_tile_occupied attempt={attempt} landing={landing:?} occupant={:?} remaining_ms={}",
            occupant.entity,
            remaining.as_millis()
        ));
        if remaining.is_zero() {
            return Err(format!(
                "C18a walk tile occupancy deadline: landing={landing:?} occupant={:?}",
                occupant.entity
            )
            .into());
        }
        client
            .service_liveness(remaining.min(Duration::from_millis(250)))
            .await?;
        collect_events(client, vitals.as_deref_mut(), clock.as_deref_mut())?;
    }
}

async fn first_inventory_publication(
    client: &mut oteryn_dev_client::DevClientSession,
    preceding: u64,
    expected: &[(std::num::NonZeroU32, u64)],
    mut observation: Option<&mut CastObservation>,
    mut clock: Option<&mut (u64, Vec<u8>)>,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    loop {
        let mut first = None;
        for event in client.take_events() {
            if let Some(observation) = observation.as_deref_mut() {
                observation.record(&event)?;
            }
            match event {
                SessionEvent::Inventory(delta) if delta.server_sequence > preceding => {
                    first.get_or_insert((delta.server_sequence, delta.value));
                }
                SessionEvent::WorldClock(delta) => {
                    if let Some(clock) = clock.as_deref_mut() {
                        *clock = (delta.new_revision, world_clock::encode_world_clock(delta.value)
                            .map_err(|error| format!("C18a invalid applied clock: {error:?}"))?);
                    }
                }
                _ => {}
            }
        }
        if let Some((sequence, inventory)) = first {
            return require_inventory_counts(&inventory, sequence, expected);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("C18a missing first inventory publication".into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }
}

async fn nested_inventory(
    client: &mut oteryn_dev_client::DevClientSession,
    blank: std::num::NonZeroU32,
    missile: std::num::NonZeroU32,
) -> TestResult<Vec<(Vec<usize>, Vec<items::ItemEntry>)>> {
    use oteryn_protocol_oteryn::container_tree::{ContainerViewIntent, ContainerViewOutcome};
    let inventory = client.inventory().ok_or("C18a inventory missing during nested inspection")?;
    let mut pending: Vec<_> = inventory.entries.iter()
        .filter(|item| item.item_definition_ref != blank && item.item_definition_ref != missile)
        .enumerate()
        .map(|(index, item)| (vec![index], item.handle))
        .collect();
    let mut opened = Vec::new();
    let mut snapshots = Vec::new();
    let mut inspected = std::collections::BTreeSet::new();
    while let Some((path, handle)) = pending.pop() {
        if !inspected.insert(handle) {
            return Err(format!("C18a repeated nested item handle {handle}").into());
        }
        let outcome = inspect_container(client, handle).await?;
        match outcome {
            ContainerViewOutcome::NotAContainer => continue,
            ContainerViewOutcome::Opened => {}
            other => return Err(format!("C18a container inspection refused for {handle}: {other:?}").into()),
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        let view = loop {
            if let Some(view) = client.session_mut().container_views()
                .and_then(|views| views.views.iter().find(|view| view.container_handle == handle))
            {
                break view.clone();
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(format!("C18a container view missing for {handle}").into());
            }
            client.service_liveness(Duration::from_millis(20)).await?;
        };
        opened.push(view.view_id);
        let mut entries = view.entries;
        for (index, item) in entries.iter_mut().enumerate() {
            let mut nested_path = path.clone();
            nested_path.push(index);
            pending.push((nested_path, item.handle));
            item.handle = std::num::NonZeroU64::MIN;
        }
        snapshots.push((path, entries));
    }
    for view_id in opened.into_iter().rev() {
        let outcome = client.session_mut().container_view(ContainerViewIntent::Close { view_id }).await?;
        if outcome != Some(ContainerViewOutcome::Closed) {
            return Err(format!("C18a nested view close refused for {view_id}: {outcome:?}").into());
        }
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    loop {
        let views = client.session_mut().container_views().ok_or("C18a missing container tree")?;
        if views.views.is_empty() {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("C18a nested container views did not close".into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }
    snapshots.sort_by(|left, right| left.0.cmp(&right.0));
    Ok(snapshots)
}

async fn inspect_container(
    client: &mut oteryn_dev_client::DevClientSession,
    handle: items::ItemHandle,
) -> TestResult<oteryn_protocol_oteryn::container_tree::ContainerViewOutcome> {
    use oteryn_protocol_oteryn::container_tree::{ContainerViewIntent, ContainerViewOutcome};
    let session = client.join_snapshot().game_session_id;
    let command = client.next_command_id();
    let outcome = client.session_mut().container_view(ContainerViewIntent::Open {
        handle,
        replace_view: None,
    }).await?;
    if let Some(outcome @ (ContainerViewOutcome::Opened | ContainerViewOutcome::NotAContainer)) = outcome {
        return Ok(outcome);
    }
    let sequence = client.last_server_sequence();
    let server_ms = server_elapsed(&server_frame_timestamps(session)?, sequence, 0);
    let refusal = format!("handle={handle} command={command} server_sequence={sequence} server_ms={server_ms:?} outcome={outcome:?}");
    evidence(&format!("C18a nested inspection refusal {refusal}"));
    Err(format!("C18a nested inspection failed: {refusal}").into())
}

async fn verify_conjure_inventory(
    mut bytes: &[u8],
    mut preceding: u64,
    command: u64,
    selected: &[u32],
    expected: &items::CharacterInventory,
) -> TestResult {
    use oteryn_protocol_oteryn::{MessageType, container_tree, decode_command_result, decode_state_delta, decode_wire_envelope};
    let mut receipt = false;
    let mut publication = false;
    while !bytes.is_empty() {
        let frame = oteryn_dev_client::native_session::read_frame(&mut bytes).await?;
        let envelope = decode_wire_envelope(&frame)?;
        let sequence = envelope.server_sequence();
        if sequence != 0 {
            if preceding.checked_add(1) != Some(sequence) {
                return Err(format!("C18a frame gap before conjure sequence {sequence}").into());
            }
            preceding = sequence;
        }
        match envelope.message_type() {
            MessageType::CommandResult => {
                let reply = decode_command_result(envelope.payload())?;
                if receipt || reply.command_id != command || reply.status != CommandStatus::Accepted
                    || actor_spell::decode_spell_cast_result(reply.payload) != Ok(SpellCastDisposition::Cast)
                {
                    return Err(format!("C18a unexpected conjure reply at {sequence}").into());
                }
                receipt = true;
            }
            MessageType::StateDelta => {
                let delta = decode_state_delta(envelope.payload())?;
                match delta.domain_id {
                    items::STATE_DOMAIN_CHARACTER_INVENTORY => {
                        let inventory = items::decode_character_inventory_with_appearances(
                            delta.payload,
                            selected.contains(&items::CAPABILITY_ITEM_EQUIP_DROP_V1),
                            selected.contains(&items::CAPABILITY_ITEM_APPEARANCE_V1),
                        ).map_err(|error| format!("C18a invalid conjure inventory at {sequence}: {error:?}"))?;
                        if publication || &inventory != expected {
                            return Err(format!("C18a extra or different conjure inventory at {sequence}").into());
                        }
                        publication = true;
                    }
                    items::STATE_DOMAIN_OPEN_CONTAINER | container_tree::STATE_DOMAIN_CONTAINER_VIEWS =>
                        return Err(format!("C18a collateral container publication at {sequence}").into()),
                    _ => {}
                }
            }
            MessageType::LivenessProbe => {}
            other => return Err(format!("C18a unexpected conjure frame {other:?}").into()),
        }
    }
    if !receipt || !publication {
        return Err("C18a conjure capture lacks its one typed reply and inventory delta".into());
    }
    Ok(())
}

fn durable_inventory(inventory: &items::CharacterInventory) -> items::CharacterInventory {
    let mut inventory = inventory.clone();
    for item in inventory.main_backpack.iter_mut()
        .chain(&mut inventory.entries)
        .chain(inventory.equipment.iter_mut().map(|row| &mut row.item))
    {
        // Item handles are connection-scoped.
        item.handle = std::num::NonZeroU64::MIN;
    }
    inventory
}

fn require_inventory_counts(
    inventory: &items::CharacterInventory,
    sequence: u64,
    expected: &[(std::num::NonZeroU32, u64)],
) -> TestResult {
    for &(reference, count) in expected {
        let actual = inventory_count(inventory, reference);
        if actual != count {
            return Err(format!("C18a first inventory publication sequence={sequence} item={reference} expected={count} actual={actual}").into());
        }
    }
    Ok(())
}

fn item_count(
    client: &oteryn_dev_client::DevClientSession,
    reference: std::num::NonZeroU32,
) -> TestResult<u64> {
    Ok(inventory_count(client.inventory().ok_or("C18a inventory absent")?, reference))
}

fn inventory_count(inventory: &items::CharacterInventory, reference: std::num::NonZeroU32) -> u64 {
    inventory.entries.iter()
        .filter(|entry| entry.item_definition_ref == reference)
        .map(|entry| u64::from(entry.count.get()))
        .sum()
}

fn rat_in_scorch_cone(
    origin: oteryn_protocol_oteryn::world_spatial::ActorPosition,
    rat: oteryn_protocol_oteryn::world_spatial::ActorPosition,
) -> bool {
    origin.floor == rat.floor
        && matches!((rat.x - origin.x, rat.y - origin.y), (1, 0) | (2 | 3, -1..=1) | (4, -2..=2))
}

fn require_unique_rat_tile(
    entities: impl IntoIterator<Item = (Option<TilePos>, EntityDetail)>,
    rat_tile: TilePos,
) -> TestResult {
    let occupants = entities
        .into_iter()
        .filter(|&(position, detail)| position == Some(rat_tile) && actor_state(detail).is_some())
        .count();
    if occupants != 1 {
        return Err(
            format!("C18a expected one actor on the Rat tile, observed {occupants}").into(),
        );
    }
    Ok(())
}

struct CastObservation {
    started: tokio::time::Instant,
    preceding_sequence: u64,
    lock_sequence: Option<u64>,
    last_combat: Option<(u64, attack::ActorCombatState)>,
    charge_sequence: u64,
    regeneration: Vec<(u64, u32, u32, u64)>,
    first_unlock: Option<Duration>,
}

impl CastObservation {
    fn record(&mut self, event: &SessionEvent) -> TestResult {
        match event {
            SessionEvent::ActorVitals(delta) if delta.server_sequence > self.charge_sequence => {
                self.regeneration.push((
                    delta.server_sequence,
                    delta.value.mana,
                    delta.value.soul,
                    0,
                ));
            }
            SessionEvent::ActorCombatState(delta) if delta.server_sequence > self.preceding_sequence => {
                self.last_combat = Some((delta.server_sequence, delta.value));
                if delta.value.in_fight {
                    // The remainder of this journey takes place away from aggression.
                    if self.first_unlock.is_some() {
                        return Err(format!(
                            "C18a combat lock reappeared after unlock at server sequence {}",
                            delta.server_sequence,
                        ).into());
                    }
                    self.lock_sequence.get_or_insert(delta.server_sequence);
                } else if self.lock_sequence.is_some() {
                    self.first_unlock.get_or_insert_with(|| self.started.elapsed());
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn require_renewal_window(observed: Option<u128>, expiry: u128) -> TestResult {
    if !observed.is_some_and(|now| (expiry..=expiry + CONDITION_TICK_US).contains(&now)) {
        return Err(format!("C18a unlock outside last renewal window: observed_us={observed:?} expires_at_us={expiry}").into());
    }
    Ok(())
}


fn actor_state(detail: EntityDetail) -> Option<(StepDirection, u8)> {
    match detail {
        EntityDetail::Actor {
            direction,
            health_percent,
            ..
        }
        | EntityDetail::ActorWithIcons {
            direction,
            health_percent,
            ..
        } => Some((direction, health_percent)),
        EntityDetail::Object { .. } | EntityDetail::ObjectWithAppearance { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c18a_turn_requires_a_fresh_stationary_projection() {
        use oteryn_protocol_oteryn::world_spatial_entities::{EntityRef, WorldSpatialEntity};
        let position = oteryn_protocol_oteryn::world_spatial::ActorPosition { x: 32405, y: 32204, floor: 7 };
        let own = WorldSpatialEntity {
            entity: EntityRef { identity: [1; 16], generation: 1 },
            position,
            detail: EntityDetail::Actor { direction: StepDirection::East, appearance_ref: 1, health_percent: 100 },
            kind: oteryn_dev_client::EntityKind::Player,
            motion: None,
            display_name: None,
        };
        assert!(!is_fresh_turn(7, 7, &own, position, StepDirection::East));
        assert!(!is_fresh_turn(8, 7, &own, position, StepDirection::West));
        assert!(is_fresh_turn(8, 7, &own, position, StepDirection::East));
    }

    #[test]
    fn c18a_rejects_wrong_first_inventory_publication() {
        let inventory = items::CharacterInventory::default();
        let reference = std::num::NonZeroU32::MIN;
        assert!(require_inventory_counts(&inventory, 5, &[(reference, 10)]).is_err());
        assert!(require_inventory_counts(&inventory, 5, &[(reference, 0)]).is_ok());
    }

    #[test]
    fn c18a_rejects_early_and_late_unlock_after_renewal() {
        assert!(require_renewal_window(Some(59_999_999), 60_000_000).is_err());
        assert!(require_renewal_window(Some(61_000_001), 60_000_000).is_err());
        assert!(require_renewal_window(None, 60_000_000).is_err());
        assert!(require_renewal_window(Some(61_000_000), 60_000_000).is_ok());
        assert!(require_renewal_window(Some(60_000_000), 60_000_000).is_ok());
    }

    #[test]
    fn c18a_rejects_multiple_actors_on_the_rat_tile() {
        let rat = EntityDetail::Actor {
            direction: StepDirection::West,
            appearance_ref: 1,
            health_percent: 100,
        };
        let object = EntityDetail::Object {
            item_definition_ref: 1,
            quantity: 1,
            item_handle: None,
        };
        assert!(require_unique_rat_tile([(Some(RAT_TILE), rat), (Some(RAT_TILE), object)], RAT_TILE).is_ok());
        assert!(require_unique_rat_tile([(Some(RAT_TILE), rat), (Some(RAT_TILE), rat)], RAT_TILE).is_err());
        assert!(require_unique_rat_tile([(Some(RAT_TILE), object)], RAT_TILE).is_err());
    }



    #[test]
    fn c18a_actor_state_reads_direction_and_health_with_or_without_icons() -> TestResult {
        use oteryn_protocol_oteryn::world_spatial_entities::{
            NativeCreatureIcon, NativeCreatureIcons,
        };

        let icons = NativeCreatureIcons::new(&[NativeCreatureIcon {
            category: 1,
            id: 6,
            count: 1,
        }])
        .map_err(|error| format!("C18a invalid creature icon: {error:?}"))?;
        assert_eq!(
            actor_state(EntityDetail::Actor {
                direction: StepDirection::West,
                appearance_ref: 1,
                health_percent: 100,
            }),
            Some((StepDirection::West, 100)),
        );
        assert_eq!(
            actor_state(EntityDetail::ActorWithIcons {
                direction: StepDirection::East,
                appearance_ref: 1,
                health_percent: 70,
                icons,
            }),
            Some((StepDirection::East, 70)),
        );
        assert_eq!(
            actor_state(EntityDetail::Object {
                item_definition_ref: 1,
                quantity: 1,
                item_handle: None,
            }),
            None,
        );
        Ok(())
    }
}
