//! W10 player scenario, derived from the matrix row, re-audit, and the native Hazard owner:
//! 1. Admit a node-boot character and send an empty Hazard command. Expect ACCEPTED and the
//!    two-byte `[unlocked, selected]` state delta, initially with level 1 selected.
//! 2. Send locked level 2 and require REJECTED with LEVEL_LOCKED and unchanged Hazard state.
//! 3. Walk, using compiled-world collision, to an authored Primal Menace encounter. Send ATTACK,
//!    require the accepted combat-state delta, remain alive while servicing native combat, and
//!    require the monster's removal/death frames.
//! 4. Require the kill's Hazard unlock reply to change `[1, 1]` to `[2, 1]`; select level 2 and
//!    require `[2, 2]`. Switch back to level 1 and restore level 2. Fight and loot an authored
//!    Hazard-area creature, asserting combat vitals
//!    and carried-inventory deltas rather than inspecting storage directly.
//! 5. Log out, freshly admit the same character, query Hazard again, and require `[2, 2]` plus the
//!    retained loot. Re-select locked level 3 and require the same LEVEL_LOCKED refusal.
//!
//! Every command above is a native player command. If authored encounter access prevents a later
//! command, the row reports the first observed step and reply/path failure; it never claims PASS.
use super::*;
use crate::qualification_spell_character::{PRIMAL_AXE_ITEM, PRIMAL_AXE_SKILL};
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::{attack as attacks, boss_encounter as boss, hazard};

const PRIMAL: &str = "oteryn:boss.the_primal_menace";

#[derive(Debug)]
pub(super) struct StepFailure {
    step: u8,
    observed: String,
    need: &'static str,
    source: Option<Box<dyn std::error::Error>>,
}

type StepResult<T = ()> = Result<T, StepFailure>;

fn failed(step: u8, observed: impl std::fmt::Display, need: &'static str) -> StepFailure {
    StepFailure {
        step,
        observed: observed.to_string().replace(' ', "_"),
        need,
        source: None,
    }
}

async fn command(
    client: &mut DevClientSession,
    selection: Option<u8>,
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let payload = selection.map_or_else(Vec::new, |level| vec![level]);
    let reply = client
        .session_mut()
        .gated_command(
            hazard::CAPABILITY_HAZARD_V1,
            hazard::COMMAND_TYPE_HAZARD,
            &payload,
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        evidence(&format!(
            "W10_REFUSAL command_id={} server_sequence={} status={:?} payload={:?}",
            reply.command_id, reply.server_sequence, reply.status, reply.payload
        ));
    }
    Ok((reply.status, reply.payload))
}

fn accepted(step: u8, reply: (CommandStatus, Vec<u8>), expected: [u8; 2]) -> StepResult {
    require_mechanic_acceptance(reply.0, "Hazard command")
        .map_err(|error| failed_error(step, error, "an accepted first Hazard reply"))?;
    if reply.1 != expected {
        return Err(failed(
            step,
            format!("status={:?},payload={:?}", reply.0, reply.1),
            "an accepted Hazard reply carrying the exact unlocked/selected delta",
        ));
    }
    evidence(&format!(
        "W10_CHECK step={step} status=PASS reply=ACCEPTED hazard={}/{}",
        expected[0], expected[1]
    ));
    Ok(())
}

fn rejected(step: u8, reply: (CommandStatus, Vec<u8>)) -> StepResult {
    if reply.0 != CommandStatus::Rejected || reply.1 != hazard::LEVEL_LOCKED {
        return Err(failed(
            step,
            format!("status={:?},payload={:?}", reply.0, reply.1),
            "a typed LEVEL_LOCKED refusal",
        ));
    }
    evidence(&format!(
        "W10_CHECK step={step} status=PASS reply=REJECTED payload=LEVEL_LOCKED"
    ));
    Ok(())
}

// Staging is limited to the offline dedicated qualification character. Reuse
// its world and map identity from the preceding real logout.
pub(super) async fn stage_primal_challenger(clients: &SeamClients<'_>) -> TestResult {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let character = clients.characters[W10_CHARACTER].as_slice();
    let (level, axe): (i64, i32) = sqlx::query_as(
        "SELECT progression.level, build.axe_level FROM game_character_progression_state progression
         JOIN game_character_build_state build USING (character_id)
         WHERE progression.character_id=encode($1,'hex')::uuid",
    ).bind(character).fetch_one(&mut db).await?;
    if (level, axe) != (500, i32::from(PRIMAL_AXE_SKILL)) {
        return Err(format!(
            "Primal challenger level={level} axe={axe}, expected level=500 axe={PRIMAL_AXE_SKILL}"
        )
        .into());
    }
    let result = sqlx::query(
        "UPDATE game_character_last_positions AS p
         SET tile_x=33548, tile_y=32751, tile_floor=14, write_sequence=write_sequence+1
         WHERE p.character_id=encode($1,'hex')::uuid AND p.world_id=encode($2,'hex')::uuid
           AND NOT EXISTS (
               SELECT 1 FROM game_durability_reconnect_sessions AS s
               WHERE s.character_id=p.character_id AND s.world_id=p.world_id AND s.session_state<>3
           )",
    )
    .bind(character)
    .bind(clients.world.as_slice())
    .execute(&mut db)
    .await?;
    if result.rows_affected() != 1 {
        return Err("dedicated Primal staging requires one saved offline world position".into());
    }
    db.close().await?;
    evidence("FIXTURE_PLACEMENT row=W10 primal approach=(33548,32751,-14)");
    Ok(())
}

pub(super) fn assert_primal_vitals(client: &DevClientSession) -> TestResult {
    let vitals = client
        .actor_vitals()
        .ok_or("missing Primal challenger vitals")?;
    if (vitals.max_health, vitals.max_mana) != (7565, 2550) {
        return Err(format!(
            "Primal challenger maxima: health={}, mana={}; expected health=7565, mana=2550",
            vitals.max_health, vitals.max_mana
        )
        .into());
    }
    Ok(())
}

pub(super) async fn enter_primal(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    let from = tile(client.world_spatial().actor_position)?;
    let approach = TilePos {
        x: 33548,
        y: 32751,
        floor: -14,
    };
    let lever = TilePos {
        x: 33548,
        y: 32752,
        floor: -14,
    };
    if from != approach || destination(world, from, StepDirection::South) != Some(lever) {
        return Err(format!(
            "W10 requires the exact south step from {approach:?} to {lever:?}, found {from:?}"
        )
        .into());
    }
    harness_support::route_step(client, StepDirection::South, lever).await?;
    evidence(&format!(
        "W10_CHECK step=3 status=PASS activity=lever-tile position={:?}",
        client.world_spatial().actor_position
    ));
    verdict::Harness::global().progress("primal-lever");
    let source = client.join_snapshot().game_session_id;
    let payload = boss::encode_boss_key(PRIMAL).map_err(|error| format!("{error:?}"))?;
    let reply = client
        .session_mut()
        .gated_command(
            boss::CAPABILITY_BOSS_ENCOUNTER_V1,
            boss::COMMAND_TYPE_BOSS_LEVER,
            &payload,
        )
        .await?;
    let Ok(boss::BossActivityReply::Accepted { handoff, .. }) =
        boss::decode_boss_activity_reply(&reply.payload)
    else {
        return Err(format!(
            "Primal lever returned {:?}: {:?}",
            reply.status,
            boss::decode_boss_activity_reply(&reply.payload)
        )
        .into());
    };
    require_mechanic_acceptance(reply.status, "Primal lever handoff")?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while client.join_snapshot().game_session_id == source {
        if tokio::time::Instant::now() >= deadline {
            return Err("Primal lever handoff did not admit an instance".into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
        client.take_events();
    }
    let destination = client.join_snapshot().game_session_id;
    let scope = client
        .session_mut()
        .activity_scope()
        .ok_or("missing Primal activity scope")?;
    if scope.handoff != handoff
        || scope.source_session != *source.as_bytes()
        || scope.session != *destination.as_bytes()
        || !matches!(
            scope.scope,
            oteryn_protocol_oteryn::activity_scope::ActivityScope::Instance { .. }
        )
    {
        return Err(format!("unmatched Primal handoff {scope:?}").into());
    }
    Ok(())
}

pub(super) fn primal_world(clients: &SeamClients<'_>) -> StepResult<&'static BundleWorld> {
    let bytes = std::fs::read(
        required("NODE_BOOT_WORLD_BUNDLE")
            .map_err(|error| failed_error(1, error, "the node-boot compiled world bundle"))?,
    )
    .map_err(|error| failed_error(1, error, "the node-boot compiled world bundle"))?;
    let pin: serde_json::Value = serde_json::from_slice(
        &std::fs::read(
            required("NODE_BOOT_WORLD_PIN")
                .map_err(|error| failed_error(1, error, "the node-boot world pin"))?,
        )
        .map_err(|error| failed_error(1, error, "the node-boot world pin"))?,
    )
    .map_err(|error| failed_error(1, error, "a valid node-boot world pin"))?;
    load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world).map_err(|error| failed(1, error, "a valid world id"))?,
        ChannelId::decode(&clients.channel)
            .map_err(|error| failed(1, error, "a valid channel id"))?,
    )
    .map_err(|error| failed_error(1, error, "the production world loader to accept the bundle"))
}

async fn attack_once(
    client: &mut DevClientSession,
    target: &oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
    step: u8,
) -> StepResult {
    if client
        .session_mut()
        .combat_state()
        .is_some_and(|state| state.target == Some(*target))
    {
        return Err(failed(
            step,
            "target_already_set",
            "a new native attack target",
        ));
    }
    let reply = client
        .session_mut()
        .attack_target(Some(target))
        .await
        .map_err(|error| failed_error(step, error, "the first ATTACK result"))?;
    if reply.status != CommandStatus::Accepted
        || reply.disposition != attacks::AttackIntentDisposition::Ok
    {
        evidence(&format!("W10_REFUSAL step={step} attack={reply:?}"));
        return Err(failed(
            step,
            format!("{reply:?}"),
            "an accepted first ATTACK",
        ));
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let remaining = deadline
            .checked_duration_since(tokio::time::Instant::now())
            .ok_or_else(|| {
                failed(
                    step,
                    "missing_combat_delta",
                    "the post-result combat-state delta",
                )
            })?;
        let events = client.wait_for_events(remaining).await.map_err(|error| {
            failed_error(step, Box::new(error), "the post-result combat-state delta")
        })?;
        for event in events {
            if let oteryn_dev_client::SessionEvent::ActorCombatState(delta) = event
                && delta.server_sequence > reply.result_server_sequence
            {
                if delta.value.target != Some(*target) {
                    return Err(failed(
                        step,
                        format!("target={:?}", delta.value.target),
                        "the exact newly selected target",
                    ));
                }
                return Ok(());
            }
        }
    }
}

async fn stop_attack(client: &mut DevClientSession, step: u8) -> StepResult {
    let reply = client
        .session_mut()
        .attack_target(None)
        .await
        .map_err(|error| failed_error(step, error, "the first attack-stop reply"))?;
    if reply.status != CommandStatus::Accepted
        || reply.disposition != attacks::AttackIntentDisposition::Ok
    {
        evidence(&format!("W10_REFUSAL step={step} attack_stop={reply:?}"));
        return Err(failed(
            step,
            format!("{reply:?}"),
            "an accepted attack stop",
        ));
    }
    Ok(())
}

pub(super) async fn equip_primal_weapon(client: &mut DevClientSession) -> TestResult {
    let weapon = provisioning::item_reference(&provisioning::item_index()?, PRIMAL_AXE_ITEM)?;
    let equipped = |client: &DevClientSession| {
        client.inventory().is_some_and(|inventory| {
            inventory.equipment.iter().any(|entry| {
                entry.slot == oteryn_protocol_oteryn::item_view::EquipmentSlot::RightHand
                    && entry.item.item_definition_ref == weapon
            })
        })
    };
    if equipped(client) {
        return Err("Primal fixture axe was equipped before the first equip command".into());
    }
    let result = client.session_mut().equip_item_definition(weapon).await?;
    require_mechanic_acceptance(result.status, "equip Primal fixture axe")?;
    if result.outcome != oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Moved {
        return Err(format!("Primal fixture axe equip outcome: {:?}", result.outcome).into());
    }
    full_row_p05::wait_for_inventory(client, "primal-fixture-axe", equipped).await?;
    evidence(&format!(
        "FIXTURE row=W10 weapon={PRIMAL_AXE_ITEM} axe_skill={PRIMAL_AXE_SKILL} input=primal_damage"
    ));
    Ok(())
}

pub(super) async fn defeat_primal(
    client: &mut DevClientSession,
) -> StepResult<(
    ActorPosition,
    oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
)> {
    let at = client.world_spatial().actor_position;
    let spawn_deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    let target = loop {
        if let Some(entity) = client
            .world_entities()
            .and_then(|entities| {
                entities.iter().find(|entity| {
                    entity.kind == oteryn_dev_client::EntityKind::Creature
                        && entity
                            .display_name
                            .is_some_and(|name| name.as_str() == Ok("The Primal Menace"))
                        && tile(entity.position).is_ok_and(|at| {
                            at == (TilePos {
                                x: 33558,
                                y: 32759,
                                floor: -15,
                            })
                        })
                })
            })
            .copied()
        {
            break entity;
        }
        if tokio::time::Instant::now() >= spawn_deadline {
            return Err(failed(
                3,
                "missing_primal_spawn",
                "the named Primal Menace at the authored spawn",
            ));
        }
        client
            .service_liveness(Duration::from_millis(50))
            .await
            .map_err(|error| failed_error(3, Box::new(error), "continued instance frames"))?;
        client.take_events();
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
    attack_once(client, &target.entity, 3).await?;
    evidence("W10_CHECK step=3 status=PASS reply=ATTACK_OK combat-delta=present");

    verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
    while let Some(boss) = client.world_entities().and_then(|entities| {
        entities
            .iter()
            .find(|entity| entity.entity == target.entity)
    }) {
        if tokio::time::Instant::now() >= deadline {
            use oteryn_protocol_oteryn::world_spatial_entities::EntityDetail;
            let health = match boss.detail {
                EntityDetail::Actor { health_percent, .. }
                | EntityDetail::ActorWithIcons { health_percent, .. } => Some(health_percent),
                _ => None,
            };
            return Err(failed(
                3,
                format!(
                    "combat_timeout boss_health_percent={health:?} vitals={:?}",
                    client.actor_vitals()
                ),
                "the live Primal Menace kill within 90 seconds",
            ));
        }
        client
            .service_liveness(Duration::from_millis(100))
            .await
            .map_err(|error| failed_error(3, error, "continued native combat frames"))?;
        client.take_events();
    }
    stop_attack(client, 3).await?;

    Ok((at, target.entity))
}

/// Tie the unlock to the exact Instance actor the player attacked.
pub(super) async fn assert_primal_unlock(
    clients: &SeamClients<'_>,
    session: &[u8; 16],
    target: &oteryn_dev_client::EntityRef,
) -> TestResult {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let character = clients.characters[W10_CHARACTER].as_slice();
    let matches: (i64, i64) = sqlx::query_as(
        "SELECT count(*), count(*) FILTER (WHERE k.principal_id = r.character_id
             AND k.creature_key = 'oteryn:creature.the_primal_menace'
             AND r.command_session_id = encode($2,'hex')::uuid
             AND r.contributors = $1 AND r.group_minimum = 1
             AND r.unlocked_before = 1 AND r.unlocked_after = 2 AND r.selected = 1
             AND r.result = decode('0201','hex')
             AND r.committed_character_revision = r.original_character_revision + 1
             AND octet_length(r.death_key) = 53 AND get_byte(r.death_key, 0) = 2
             AND substring(r.death_key FROM 46 FOR 8) = $3
             AND substring(sha256(convert_to('oteryn:instance-player-placement:v1','UTF8')
                 || substring(r.death_key FROM 2)) FROM 1 FOR 16) = $4)
         FROM game_character_primal_hazard_receipts r
         JOIN game_party_kill_xp_receipts k USING (death_key)
         WHERE r.character_id = encode($1,'hex')::uuid",
    )
    .bind(character)
    .bind(session.as_slice())
    .bind(target.generation.to_be_bytes().as_slice())
    .bind(target.identity.as_slice())
    .fetch_one(&mut db)
    .await?;
    if matches != (1, 1) {
        return Err(format!(
            "expected one exact Primal unlock receipt for {target:?}: {matches:?}"
        )
        .into());
    }
    evidence(&format!(
        "W10_DURABLE primal_unlock_target={target:?} count=1 transition=1/1->2/1"
    ));
    Ok(())
}

pub(super) async fn wait_for_combat_release(client: &mut DevClientSession) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(65);
    while client
        .session_mut()
        .combat_state()
        .is_none_or(|state| state.in_fight)
    {
        let remaining = deadline
            .checked_duration_since(tokio::time::Instant::now())
            .ok_or("W10 combat lock did not expire")?;
        client.wait_for_events(remaining).await?;
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> StepResult {
    let world = primal_world(clients)?;
    evidence("FIXTURE W10.full profile=w10-primal level=500");
    let mut admitted = connect_character(clients, 0xd0, W10_CHARACTER)
        .await
        .map_err(|error| failed_error(1, error, "dedicated fixture admission"))?;
    let staged_session = admitted.join_snapshot().game_session_id;
    request_fixture_control(
        uuid_text(staged_session.as_bytes()),
        "--profile",
        "w10-primal".to_owned(),
    )
    .await
    .map_err(|error| failed_error(1, error, "a seeded level-500 knight build"))?;
    harness_support::asserted_logout(&mut admitted, clients.url)
        .await
        .map_err(|error| {
            failed_error(1, error, "a committed staging logout with clean TLS close")
        })?;
    drop(admitted);
    stage_primal_challenger(clients).await.map_err(|error| {
        failed_error(
            1,
            error,
            "offline dedicated staging beside the Primal lever",
        )
    })?;
    let mut client = connect_character(clients, 0xd0, W10_CHARACTER)
        .await
        .map_err(|error| failed_error(1, error, "ordinary admission beside the Primal lever"))?;
    if client.join_snapshot().game_session_id == staged_session {
        return Err(failed(
            1,
            "staging_session_reused",
            "fresh admission after staging logout",
        ));
    }
    assert_primal_vitals(&client)
        .map_err(|error| failed_error(1, error, "derived level-500 knight maxima on the wire"))?;
    if tile(client.world_spatial().actor_position).is_ok_and(|at| {
        at == (TilePos {
            x: 33548,
            y: 32751,
            floor: -14,
        })
    }) {
        evidence(
            "W10_CHECK step=1 status=PASS admission=dedicated-level-500 position=primal-lobby",
        );
    } else {
        return Err(failed(
            1,
            format!("{:?}", client.world_spatial().actor_position),
            "the staged actor position in the served admission",
        ));
    }

    accepted(
        1,
        command(&mut client, None)
            .await
            .map_err(|error| failed_error(1, error, "a Hazard query reply"))?,
        [1, 1],
    )?;
    rejected(
        2,
        command(&mut client, Some(2))
            .await
            .map_err(|error| failed_error(2, error, "a locked-level refusal"))?,
    )?;
    accepted(
        2,
        command(&mut client, None)
            .await
            .map_err(|error| failed_error(2, error, "unchanged Hazard after the refusal"))?,
        [1, 1],
    )?;

    equip_primal_weapon(&mut client)
        .await
        .map_err(|error| failed_error(3, error, "the live equipped Primal fixture axe"))?;
    enter_primal(&mut client, world).await.map_err(|error| {
        failed_error(3, error, "the authored Primal lever and instance handoff")
    })?;
    let (at, defeated) = defeat_primal(&mut client).await?;
    let instance_session = client.join_snapshot().game_session_id;

    accepted(
        4,
        command(&mut client, None)
            .await
            .map_err(|error| failed_error(4, error, "the post-kill Hazard unlock delta"))?,
        [2, 1],
    )?;
    assert_primal_unlock(clients, instance_session.as_bytes(), &defeated)
        .await
        .map_err(|error| failed_error(4, error, "one exact Primal death and unlock receipt"))?;
    accepted(
        4,
        command(&mut client, Some(2))
            .await
            .map_err(|error| failed_error(4, error, "the level-2 Hazard selection delta"))?,
        [2, 2],
    )?;
    accepted(
        4,
        command(&mut client, None).await.map_err(|error| {
            failed_error(4, error, "independent Hazard readback after selection")
        })?,
        [2, 2],
    )?;
    accepted(
        4,
        command(&mut client, Some(1))
            .await
            .map_err(|error| failed_error(4, error, "the switch back to Hazard level 1"))?,
        [2, 1],
    )?;
    accepted(
        4,
        command(&mut client, None).await.map_err(|error| {
            failed_error(4, error, "independent Hazard readback after selection")
        })?,
        [2, 1],
    )?;
    accepted(
        4,
        command(&mut client, Some(2))
            .await
            .map_err(|error| failed_error(4, error, "the restoration of Hazard level 2"))?,
        [2, 2],
    )?;
    accepted(
        4,
        command(&mut client, None).await.map_err(|error| {
            failed_error(4, error, "independent Hazard readback after selection")
        })?,
        [2, 2],
    )?;
    let inventory_before = client
        .inventory()
        .ok_or_else(|| {
            failed(
                4,
                "inventory_snapshot_missing",
                "the pre-loot inventory frame",
            )
        })?
        .entries
        .clone();
    let second = client
        .world_entities()
        .and_then(|entities| {
            entities
                .iter()
                .find(|entity| {
                    entity.kind == oteryn_dev_client::EntityKind::Creature
                        && entity.entity != defeated
                        && entity.position.floor == at.floor
                        && entity.position.x.abs_diff(at.x).max(entity.position.y.abs_diff(at.y))
                            <= 7
                })
                .copied()
        })
        .ok_or_else(|| {
            failed(
                4,
                "no_visible_hazard_area_creature_after_unlock",
                "an authored reachable Hazard-area combat and loot target for the scaling comparison",
            )
        })?;
    attack_once(&mut client, &second.entity, 4).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(45);
    while client
        .world_entities()
        .is_some_and(|entities| entities.iter().any(|entity| entity.entity == second.entity))
    {
        if tokio::time::Instant::now() >= deadline {
            let _ = client.session_mut().attack_target(None).await;
            return Err(failed(
                4,
                format!("scaled_combat_timeout;vitals={:?}", client.actor_vitals()),
                "a completable authored Hazard-area combat target",
            ));
        }
        client
            .service_liveness(Duration::from_millis(100))
            .await
            .map_err(|error| failed_error(4, error, "scaled combat/vitals frames"))?;
        client.take_events();
    }
    stop_attack(&mut client, 4).await?;
    let inventory_after = client
        .inventory()
        .ok_or_else(|| failed(4, "post_kill_inventory_missing", "the loot inventory delta"))?
        .entries
        .clone();
    if inventory_after == inventory_before {
        return Err(failed(
            4,
            "hazard_kill_had_no_carried_loot_delta",
            "a native corpse-loot action/result that exposes the scaled loot through the dev client",
        ));
    }
    evidence("W10_CHECK step=4 status=PASS scaled-combat=kill loot-delta=present");

    let old_session = client.join_snapshot().game_session_id;
    wait_for_combat_release(&mut client)
        .await
        .map_err(|error| failed_error(5, error, "the combat lock to expire before logout"))?;
    harness_support::asserted_logout(&mut client, clients.url)
        .await
        .map_err(|error| failed_error(5, error, "a committed logout with clean TLS close"))?;
    drop(client);
    let mut client = connect_character(clients, 0xd1, W10_CHARACTER)
        .await
        .map_err(|error| failed_error(5, error, "fresh native readmission"))?;
    if client.join_snapshot().game_session_id == old_session {
        return Err(failed(
            5,
            "session_not_fresh",
            "a new admitted game session",
        ));
    }
    accepted(
        5,
        command(&mut client, None)
            .await
            .map_err(|error| failed_error(5, error, "the reloaded Hazard state"))?,
        [2, 2],
    )?;
    assert_primal_unlock(clients, instance_session.as_bytes(), &defeated)
        .await
        .map_err(|error| failed_error(5, error, "the same exact Primal unlock after relog"))?;
    client_row_w10::assert_durable(clients, (2, 2, 3))
        .await
        .map_err(|error| {
            failed_error(
                5,
                error,
                "three committed selections and exact Hazard state in PostgreSQL",
            )
        })?;
    if client
        .inventory()
        .is_none_or(|inventory| inventory.entries != inventory_after)
    {
        return Err(failed(
            5,
            "loot_inventory_changed_after_fresh_admission",
            "the durable carried loot snapshot",
        ));
    }
    rejected(
        5,
        command(&mut client, Some(3))
            .await
            .map_err(|error| failed_error(5, error, "the reloaded locked-level refusal"))?,
    )?;
    accepted(
        5,
        command(&mut client, None)
            .await
            .map_err(|error| failed_error(5, error, "unchanged Hazard state after refusal"))?,
        [2, 2],
    )?;
    harness_support::asserted_logout(&mut client, clients.url)
        .await
        .map_err(|error| {
            failed_error(
                5,
                error,
                "a committed relog-session logout with clean TLS close",
            )
        })?;
    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(150), verdict::observe(journey(clients)))
            .await;
    match result {
        Ok(Ok(())) => evidence(&format!(
            "SEAM_EVIDENCE e2e_all scenario=W10.full status=PASS seconds={:.3}",
            started.elapsed().as_secs_f64()
        )),
        Ok(Err(error)) => {
            evidence(&format!(
                "W10_GAP step={} observed={} need={}",
                error.step,
                error.observed,
                error.need.replace(' ', "_")
            ));
            evidence(&format!(
                "SEAM_EVIDENCE e2e_all scenario=W10.full status=FAIL seconds={:.3} evidence=step{}:{}",
                started.elapsed().as_secs_f64(),
                error.step,
                error.observed
            ));
        }
        Err(_) => evidence(&format!(
            "SEAM_EVIDENCE e2e_all scenario=W10.full status=FAIL seconds={:.3} evidence=step3:journey_timeout",
            started.elapsed().as_secs_f64()
        )),
    }
}

impl std::error::Error for StepFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.source.as_deref()
    }
}

impl verdict::IndexedError for StepFailure {
    fn as_error(&self) -> &(dyn std::error::Error + 'static) {
        self
    }
}

impl std::fmt::Display for StepFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "step={};observed={};need={}",
            self.step, self.observed, self.need
        )
    }
}

fn failed_error(
    step: u8,
    error: impl Into<Box<dyn std::error::Error>>,
    need: &'static str,
) -> StepFailure {
    let error = error.into();
    verdict::record_error(error.as_ref());
    let mut failure = failed(step, &error, need);
    failure.source = Some(error);
    failure
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hazard_reply_checks_require_exact_status_and_delta() {
        assert!(accepted(1, (CommandStatus::Accepted, vec![1, 1]), [1, 1]).is_ok());
        assert!(accepted(1, (CommandStatus::Accepted, vec![2, 1]), [1, 1]).is_err());
        assert!(rejected(2, (CommandStatus::Rejected, hazard::LEVEL_LOCKED.to_vec())).is_ok());
        assert!(rejected(2, (CommandStatus::Accepted, Vec::new())).is_err());
    }
}
