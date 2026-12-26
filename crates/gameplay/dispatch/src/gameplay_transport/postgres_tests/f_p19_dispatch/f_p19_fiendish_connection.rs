use super::super::fixture::{Harness, debug, id};
use super::super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::super::{Dependencies, TestResult, prepare_current_session};
use crate::domain::forge_creature::ForgeCreature;
use crate::foundation::WorldId;
use crate::gameplay_transport::{
    ComposedFreshAdmission, SeamRooms,
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    connection::{IDLE_LIVENESS, serve_admitted},
    kill_reward::{DrainOutcome, TakeOutcome},
    tcp_tls::read_frame,
};
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::{
    self as wire, CommandStatus, MessageType, analyser, attack, item_view, world_object,
    world_spatial_entities as spatial,
};
use std::{num::NonZeroU32, time::Duration};
use tokio::io::{AsyncWriteExt, DuplexStream};

use super::super::e2e_eqp_wire::{self as connection, disconnected, read_result, send_command};
use super::super::house_transfer_fixtures::RecoverySource;

const SLIVER: &str = "oteryn:item.tibia.i37109";

#[test]
fn fiendish_attack_and_corpse_loot_publish_the_committed_sliver_stack_and_rewards() -> TestResult {
    run_case(
        "fiendish_attack_and_corpse_loot_publish_the_committed_sliver_stack_and_rewards",
        false,
    )
}

#[test]
fn fiendish_kill_survives_disconnect_and_successor_replay_without_a_second_reward() -> TestResult {
    run_case(
        "fiendish_kill_survives_disconnect_and_successor_replay_without_a_second_reward",
        true,
    )
}

fn run_case(name: &'static str, reconnect: bool) -> TestResult {
    run_async(async move |admin| {
        let _clock = oteryn_gameplay_foundation::scheduled_events::test_clock::set(
            oteryn_gameplay_foundation::scheduled_events::Schedule::default(),
            0,
        );
        let tag = if reconnect { "p19_resume" } else { "p19_loot" };
        let h = Harness::create_with_admission_seed(admin, tag, false, false).await?;
        let result = scenario(&h, reconnect).await;
        h.cleanup().await?;
        result?;
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn scenario(h: &Harness, reconnect: bool) -> TestResult {
    let recovery = if reconnect {
        Some(RecoverySource::start(h).await?)
    } else {
        None
    };
    prepare_current_session(h).await?;
    super::super::item_look_fixtures::seed_main_backpack(h, &[]).await?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_with_custom_loot_tables(
            world,
            Some(include_bytes!(
                "../../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
            )),
            Some(&super::super::forge_creature_fixtures::rat_loot_that_misses()?),
        );
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let items: &crate::content::item_ref::ItemDefinitionIndex =
        native.item_index().ok_or("native item index")?;
    let sliver_definition = items
        .revision(SLIVER)
        .and_then(|revision| items.definition_ref("Item", SLIVER, revision))
        .ok_or("native sliver definition")?;
    let map = crate::map::spell_tiles::tests::movement_arena::world();
    let room = pin.qualified_room();
    let combat_room = room
        .bundle_view(
            map.movement_cells(room.movement_cells()).map_err(debug)?,
            map.frame_binding_digest(world),
            map.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: 2,
                y: 11,
                floor: 7,
            },
        )
        .ok_or("bundle combat room")?;
    let deps = Dependencies::with_content_and_capacity(
        ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            combat_room.frame_binding().digest(),
            combat_room.map_revision_digest(),
            (2, 11, 7),
        ),
        room.clone(),
        native.spell_book().clone(),
        4,
    )?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.rooms = SeamRooms::new(None, Some(&combat_room));
    owner.movement_cells = combat_room.movement_cells().into();
    if let Some(recovery) = &recovery {
        owner.evidence = &recovery.evidence;
    }
    owner.clock_origin -= Duration::from_secs(60);
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, $3::text::numeric, NULL, $4, $5, $6)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.activation_sequence().to_string())
        .bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice())
        .bind(combat_room.frame_binding().digest().as_slice()).execute(&h.pool).await?;
    let mut admitted = deps.admitted;
    let session = admitted.game_session_id;
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(session)
            .await?
            .0;
    admitted.first_entry = crate::gameplay_transport::connection::FirstEntryOutcome::Positioned;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[4, 6, 7, 10, 12, 14, 17, 152],
    )
    .ok_or("fiendish connection capabilities")?;
    let (target, corpse_identity) = {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(deps.actor, session, current.current_character_lease())
            .map_err(debug)?;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        let key = "oteryn:creature.rat";
        let hp = u64::try_from(runtime.companion_policy(key).map_err(debug)?.maximum_health)?;
        runtime
            .realize_activation_spawns(vec![(vec![(1, 11, 7)], 60_000, 5_000, key.into(), hp)])
            .map_err(debug)?;
        runtime
            .drive_spawn_respawns(10_000_000, |_, _| false)
            .map_err(debug)?;
        let rat = runtime.visible_entities().creatures[0];
        assert_eq!(
            runtime.companion_snapshot(rat.actor).map_err(debug)?.forge,
            Some(ForgeCreature::Fiendish)
        );
        let mut states = owner.states.spell_states.lock().await;
        states
            .initialize(
                &runtime,
                deps.actor,
                session,
                crate::spell::cast::CharacterCastFacts {
                    vocation: crate::spell::Vocation::Monk,
                    level: 1_000_000,
                    ..crate::gameplay_transport::actor_spell::tests::FACTS
                },
                (3, 7_000_000),
                owner.owner_now(),
            )
            .ok_or("attacker spell state")?;
        states
            .get_mut(&runtime, deps.actor, session)
            .ok_or("current attacker")?
            .apply_owner_premium_transition(true, Some(u64::MAX))
            .map_err(debug)?;
        (
            spatial::EntityRef {
                identity: rat.actor.placement_identity(),
                generation: rat.generation,
            },
            rat.actor.corpse_identity(),
        )
    };
    owner.admit_progression_session(&mut admitted).await;
    let attack_payload = attack::encode_attack_target_intent(Some(&target)).map_err(debug)?;
    let ordinal = admitted.continuity.next_command_id;
    let generation = admitted.continuity.connection_generation;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let driving = async {
        send_command(
            &mut client,
            generation,
            ordinal,
            attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
            &attack_payload,
        )
        .await?;
        let attack_reply =
            read_result(&mut client, generation, ordinal, CommandStatus::Accepted).await?;
        assert_eq!(
            attack::decode_attack_intent_result(&attack_reply).map_err(debug)?,
            attack::AttackIntentDisposition::Ok
        );
        owner.refresh_attack_weapon(deps.actor, session).await;
        owner.drain_auto_attacks().await;
        let (amount, dust, special_loot) = {
            let attack = owner.states.attack.lock().await;
            let TakeOutcome::Taken(kill) = attack
                .kills()
                .take(session, current.current_character_lease().generation())
            else {
                return Err("wire attack never produced a lethal Forge swing".into());
            };
            let pending = kill.entry().ok_or("queued kill")?;
            assert_eq!(
                pending
                    .row
                    .as_ref()
                    .ok_or("Forge reward row")?
                    .xp_amount
                    .get(),
                10
            );
            let facts = pending.facts;
            // The death's own special corpse draws, which sit beside the sliver stack: the Soul
            // Core and Soul Prism callbacks (`plan_drop`, drawn from an occurrence that carries the
            // wall clock) and the Gem Atelier gems
            // (Crystal 201189f8 data/libs/functions/gematelier.lua, drawn from the content digest).
            let mut special_loot: Vec<String> = pending
                .callback_loot
                .iter()
                .map(|item| item.production_key.clone())
                .collect();
            special_loot.extend(
                crate::gameplay_transport::gem_atelier_drops::roll(
                    native.reward_table(),
                    pin.identity().server_artifact_digest(),
                    crate::durability::boss_encounter::reward_chest::scoped_death_id(
                        facts.death.runtime_scope(),
                        facts.death.scope_ownership_generation().get(),
                        facts.death.actor_local_id(),
                        facts.death.actor_local_generation(),
                    ),
                    id(41),
                    ForgeCreature::Fiendish.into(),
                )
                .ok_or("fiendish gem draw")?
                .into_iter()
                .map(|(item, _)| item.production_key),
            );
            kill.requeue();
            // Each recipient draws its own dust from the death and its Character.
            let dust = {
                use sha2::{Digest, Sha256};
                Sha256::new()
                    .chain_update(b"oteryn:forge-dust-recipient:v1")
                    .chain_update(facts.death.native_bytes())
                    .chain_update(id(41))
                    .finalize()[0]
            };
            (
                3 + u32::from(facts.occurrence[14] % 5),
                15 + i64::from(dust % 31),
                special_loot,
            )
        };
        assert_eq!(receipt_counts(h).await?, (0, 0, 0));
        let experience = if reconnect {
            None
        } else {
            // The served connection shares the holder. A drain that meets it defers and leaves
            // the kill queued for the next turn, as the production callers do.
            tokio::time::timeout(std::time::Duration::from_secs(30), async {
                while owner.drain_kill_rewards(session).await != DrainOutcome::Drained {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .map_err(|_| "the kill reward drain stayed deferred for 30 s")?;
            let experience = open_and_take(
                &mut client,
                generation,
                ordinal + 1,
                corpse_identity,
                (sliver_definition, amount),
                (h, items, special_loot.as_slice()),
            )
            .await?;
            assert_dust_reply(&mut client, generation, ordinal + 3, h, dust).await?;
            Some(experience)
        };
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>((attack_reply, amount, dust, experience))
    };
    let serving = async {
        disconnected(
            serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await,
            "fiendish attack",
        )
    };
    let (lost, (attack_reply, amount, dust, wire_experience)) = tokio::time::timeout(
        Duration::from_secs(30),
        ComposedFreshAdmission::with_fixture_attack_turns(async {
            tokio::try_join!(Box::pin(serving), driving)
        }),
    )
    .await??;

    if reconnect {
        connection::publish_loss(&owner, lost).await?;
        let token = RecoverySource::token(72)?;
        let (successor, inventory, replay) = connection::signed_successor(
            &h.pool,
            &owner,
            lost,
            (72, &token),
            &connection::Replay {
                ordinal,
                kind: attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
                payload: &attack_payload,
                target: None,
            },
        )
        .await?;
        assert_eq!(replay, attack_reply);
        assert!(
            inventory
                .entries
                .iter()
                .all(|entry| entry.item_definition_ref != sliver_definition)
        );
        assert_eq!(
            owner.drain_kill_rewards(session).await,
            DrainOutcome::Drained
        );
        let quantity: i64 = sqlx::query_scalar(
            "SELECT i.quantity FROM game_item_mint_receipts r
             JOIN game_item_instances i USING(item_instance_id)
             JOIN game_item_corpse_container_entries e USING(item_instance_id)
             WHERE r.loot_purpose_key=$1 AND e.parent_item_instance_id=r.destination_parent_item_instance_id
               AND i.lifecycle=1",
        )
        .bind(SLIVER)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(quantity, i64::from(amount));
        let mut successor = successor;
        super::super::admitted_wire_fixtures::drive(&owner, &mut successor, async |peer| {
            let payload = peer.send(peer.next, 668, &[]).await?;
            assert_balance(h, &payload, dust).await
        })
        .await?;
    } else {
        let carried: Vec<i64> = sqlx::query_scalar(
            "SELECT i.quantity FROM game_item_instances i
             JOIN game_item_container_entries e USING(item_instance_id)
             WHERE i.definition_production_key=$1 AND e.character_id=encode($2,'hex')::uuid LIMIT 2",
        ).bind(SLIVER).bind(id(41).as_slice()).fetch_all(&h.pool).await?;
        assert_eq!(carried, vec![i64::from(amount)]);
    }
    assert_eq!(receipt_counts(h).await?, (1, 1, 1));
    let (experience, awarded): (i64, i64) = sqlx::query_as(
        "SELECT p.total_experience, m.xp_awarded FROM game_character_progression_state p
         JOIN game_party_kill_xp_members m USING(character_id)",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(experience, awarded);
    if let Some(projected) = wire_experience {
        assert_eq!(projected, u64::try_from(awarded)?);
    }
    Ok(())
}

async fn receipt_counts(h: &Harness) -> TestResult<(i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_party_kill_xp_receipts),
                (SELECT count(*) FROM game_character_forge_dust_entries),
                (SELECT count(*) FROM game_item_mint_receipts WHERE loot_purpose_key=$1)",
    )
    .bind(SLIVER)
    .fetch_one(&h.pool)
    .await?)
}

async fn assert_dust_reply(
    client: &mut DuplexStream,
    generation: u64,
    ordinal: u64,
    h: &Harness,
    expected: i64,
) -> TestResult {
    send_command(client, generation, ordinal, 668, &[]).await?;
    let bytes = read_result(client, generation, ordinal, CommandStatus::Accepted).await?;
    assert_balance(h, &bytes, expected).await
}

async fn assert_balance(h: &Harness, payload: &[u8], expected: i64) -> TestResult {
    let reply: serde_json::Value = serde_json::from_slice(payload)?;
    let (amount, balance, limit): (i64, i64, i16) = sqlx::query_as(
        "SELECT amount, balance_after, dust_limit_after FROM game_character_forge_dust_entries",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!((amount, balance), (expected, expected));
    assert_eq!(
        reply,
        serde_json::json!({"current_dust": balance, "dust_limit": limit})
    );
    Ok(())
}

async fn next_delta(client: &mut DuplexStream) -> TestResult<(u32, Vec<u8>)> {
    loop {
        let frame = read_frame(client).await?;
        let envelope = wire::decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::StateDelta {
            let delta = wire::decode_state_delta(envelope.payload())?;
            return Ok((delta.domain_id, delta.payload.to_vec()));
        }
    }
}

async fn read_delta(client: &mut DuplexStream, domain: u32) -> TestResult<Vec<u8>> {
    loop {
        let (actual_domain, body) = next_delta(client).await?;
        if actual_domain == domain {
            return Ok(body);
        }
    }
}

async fn open_and_take(
    client: &mut DuplexStream,
    generation: u64,
    ordinal: u64,
    identity: [u8; 16],
    (sliver, amount): (NonZeroU32, u32),
    (h, items, special_loot): (
        &Harness,
        &crate::content::item_ref::ItemDefinitionIndex,
        &[String],
    ),
) -> TestResult<u64> {
    let (mut corpse, mut experience) = (None, None);
    let (corpse, experience) = loop {
        let (domain, body) = next_delta(client).await?;
        match domain {
            analyser::STATE_DOMAIN_ACTOR_ANALYSER => {
                for fact in analyser::decode_analyser_facts(&body).map_err(debug)? {
                    if let analyser::AnalyserFact::Experience { raw, gained } = fact {
                        assert_eq!(raw, 10);
                        assert_eq!(experience.replace(gained), None);
                    }
                }
            }
            wire::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY => {
                let delta = spatial::decode_world_spatial_entities_delta_with_item_handles(&body)
                    .map_err(debug)?;
                if let Some(entity) = delta
                    .enter
                    .iter()
                    .find(|entry| entry.entity.identity == identity)
                {
                    assert_eq!(entity.kind, spatial::EntityKind::Corpse);
                    let spatial::EntityDetail::Object {
                        item_handle: Some(handle),
                        ..
                    } = entity.detail
                    else {
                        return Err("corpse missing item handle".into());
                    };
                    corpse = Some(handle);
                }
            }
            _ => {}
        }
        if let (Some(corpse), Some(experience)) = (corpse, experience) {
            break (corpse, experience);
        }
    };
    send_command(
        client,
        generation,
        ordinal,
        world_object::COMMAND_TYPE_USE_INTENT,
        &world_object::encode_use_item_intent(corpse),
    )
    .await?;
    let result = read_result(client, generation, ordinal, CommandStatus::Accepted).await?;
    assert_eq!(
        world_object::decode_use_result(&result).map_err(debug)?,
        world_object::UseDisposition::Committed
    );
    let body = read_delta(client, item_view::STATE_DOMAIN_OPEN_CONTAINER).await?;
    let opened = item_view::decode_open_container(&body).map_err(debug)?;
    assert_eq!(opened.container_handle, Some(corpse));
    let mut shown = opened
        .entries
        .iter()
        .map(|entry| {
            let (key, _) = items
                .definition_at(entry.item_definition_ref)
                .ok_or("corpse entry definition")?;
            Ok((key.to_owned(), i64::from(entry.count.get())))
        })
        .collect::<TestResult<Vec<_>>>()?;
    let mut committed: Vec<(String, i64)> = sqlx::query_as(
        "SELECT i.definition_production_key, i.quantity
           FROM game_item_corpse_container_entries e
           JOIN game_item_instances i USING(item_instance_id) LIMIT 32",
    )
    .fetch_all(&h.pool)
    .await?;
    shown.sort_unstable();
    committed.sort_unstable();
    assert_eq!(shown, committed, "the wire shows the committed corpse");
    for (key, _) in shown.iter().filter(|(key, _)| key != SLIVER) {
        assert!(
            special_loot.contains(key),
            "{key} is no special drop of this death: {special_loot:?}"
        );
    }
    let slivers: Vec<_> = opened
        .entries
        .iter()
        .filter(|entry| entry.item_definition_ref == sliver)
        .collect();
    let [entry] = slivers.as_slice() else {
        return Err(format!("one physical sliver stack expected: {shown:?}").into());
    };
    assert_eq!(
        (entry.item_definition_ref, entry.count.get()),
        (sliver, amount)
    );
    let take = item_view::encode_item_move_intent(&item_view::ItemMoveIntent {
        source: entry.handle,
        destination: item_view::ItemMoveDestination::MainBackpack,
    })
    .map_err(debug)?;
    send_command(
        client,
        generation,
        ordinal + 1,
        item_view::COMMAND_TYPE_ITEM_MOVE_INTENT,
        &take,
    )
    .await?;
    let result = read_result(client, generation, ordinal + 1, CommandStatus::Accepted).await?;
    assert_eq!(
        item_view::decode_item_move_result(&result).map_err(debug)?,
        item_view::ItemMoveOutcome::Moved
    );
    let body = read_delta(client, item_view::STATE_DOMAIN_CHARACTER_INVENTORY).await?;
    let inventory =
        item_view::decode_character_inventory_with_equip_drop(&body, true).map_err(debug)?;
    assert_eq!(inventory.entries.len(), 1);
    assert_eq!(
        (
            inventory.entries[0].item_definition_ref,
            inventory.entries[0].count.get()
        ),
        (sliver, amount)
    );
    Ok(experience)
}
