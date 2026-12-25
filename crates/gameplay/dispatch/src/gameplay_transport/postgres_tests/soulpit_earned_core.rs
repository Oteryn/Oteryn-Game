//! W07: loot a fiendish kill, spend the earned Core at the native obelisk,
//! and read the reward from the Channel session created by the return barrier.
use super::TestResult;
use super::fixture::{Harness, debug, run};
use super::guild_wire_fixtures::{capture_activity_return, exchange, exchange_capture};
use super::srx3_activity_source_fixture::{SourceScene, install_scene, prepare_player};
use super::srx3_native_source_cast_fixtures::NativeOwnerClock;
use crate::combat::CapturedRewardPrincipal;
use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    CommandId, CommandRef, ExactActorRef, GameSessionState, MovementLocalPosition,
};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    connection::AdmittedSession,
    item_fence_of,
    kill_reward::{DrainOutcome, KillSink, record_creature_kill},
};
use crate::map::view::MapFacts;
use oteryn_gameplay_domain::domain::{
    forge_creature::ForgeCreature,
    soulpit::{self, EncounterPhase, SOUL_PRISM_SOURCE_ID, WAVE_CHECK_DELAY_MICROS},
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::{
    CommandStatus, activity_scope::ActivityScope, animus_mastery as animus, quick_loot as loot,
    world_object as item_use,
};
use std::time::Duration;

const RAT: &str = "oteryn:creature.rat";

#[test]
fn w07_soulpit_earned_core_and_prism_survival_return_postgres() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("w07-soulpit", || {
        run(async |admin| {
            let source = PinnedActivitySourceRoom::Soulpit;
            let obelisk = soulpit::OBELISK_POSITION;
            let origin = MovementLocalPosition {
                x: i32::from(obelisk.x),
                y: i32::from(obelisk.y) + 1,
                floor: i16::from(-obelisk.floor),
            };
            let scene = SourceScene::new(source, origin)?;
            let h =
                Harness::create_with_admission_seed(admin, "w07_earned_core", false, false).await?;
            eprintln!("W07 POSTGRES_CASE_EXECUTED");
            let result = tokio::time::timeout(
                Duration::from_secs(120),
                journey(&h, &scene, source, origin),
            )
            .await;
            h.cleanup().await?;
            result.map_err(|_| "W07 Soulpit journey deadline")?
        })
    })
}

async fn journey(
    h: &Harness,
    scene: &SourceScene,
    source: PinnedActivitySourceRoom,
    origin: MovementLocalPosition,
) -> TestResult {
    super::reset();
    let evidence = super::soulpit_shared_entry_fixtures::prepare_source(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = super::Dependencies::with_content_and_capacity(
        scene.pin.clone(),
        scene.room.clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        32,
    )?;
    let mut owner = deps.owner(h, &authority);
    owner.evidence = &evidence.evidence;
    install_scene(&mut owner, scene, source)?;
    owner.movement_cells = scene.room.movement_cells().into();
    let native = scene
        .controller
        .active()
        .and_then(|active| active.native_gameplay())
        .ok_or("native Soulpit content")?;
    let formula = native
        .training_formula()
        .ok_or("Character interpretation")?;
    let template = scene
        .controller
        .qualify_soulpit_activity_template(&scene.room, formula.content_revision())
        .map_err(debug)?;
    owner
        .activity_runtimes
        .register_soulpit_template(&template)
        .map_err(|_| "register Soulpit template")?;
    owner
        .states
        .boss_activity_handoff
        .install(std::sync::Arc::new(
            crate::gameplay_transport::soulpit::SharedSoulpitOwner,
        ))
        .map_err(|_| "install Soulpit owner")?;
    native
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    issue_world(h, &scene.pin, deps.admitted)
        .await
        .map_err(|error| format!("initial World epoch: {error}"))?;
    super::activity_runtime_fixtures::allocate_ready_instance(h, 88).await?;
    let mut player = deps.admitted;
    let source_session = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(player.game_session_id)
        .await?
        .0;
    player.controller.as_mut().ok_or("controller")?.transport =
        source_session.current_transport().ok_or("transport")?;
    let supported = [4, 6, 7, 10, 11, 12, 15, 17, 18, 30, 98, 117, 168];
    player.continuity.selected_capabilities =
        crate::gameplay_transport::connection::fresh_capability_selection(&owner, &supported)
            .await
            .ok_or("Soulpit capabilities")?;
    let level = soulpit::REQUIRED_LEVEL;
    prepare_player(h, &owner, &mut player, level)
        .await
        .map_err(|error| format!("prepare lobby player: {error}"))?;
    let fence = player.item_fence.ok_or("Channel item fence")?;
    let loadout = crate::durability::starter_grant::StartingLoadout::resolve("knight", |id| {
        let key = format!("oteryn:item.tibia.i{id}");
        Some(crate::durability::item_mint::TypedDefinitionRef {
            family: "Item".into(),
            revision_ref: native.item_index()?.revision(&key)?.to_owned(),
            production_key: key,
        })
    })
    .ok_or("native starter loadout")?;
    use crate::durability::starter_grant::StarterGrantOutcome;
    h.root.await_ready().await?;
    assert!(
        matches!(
            h.root
                .grant_starting_loadout(
                    &authority,
                    &h.node,
                    &fence,
                    &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
                    &loadout
                )
                .await?,
            StarterGrantOutcome::Minted(_)
        ),
        "the first-entry owner supplies the backpack without seeded custody"
    );

    let core_id = soulpit::soul_core_for_monster("Rat").ok_or("Rat Soul Core")?;
    let core = format!("oteryn:item.tibia.i{core_id}");
    let prism = format!("oteryn:item.tibia.i{SOUL_PRISM_SOURCE_ID}");
    let requirements = [core.as_str(), prism.as_str()];
    eprintln!("W07 starter inventory committed; earning fiendish drops");
    assert_eq!(quantities(&owner, player, requirements).await?, [0, 0]);
    for (index, desired) in requirements.into_iter().enumerate() {
        let (corpse, drop) = acquire_drop(
            &owner,
            h,
            player,
            origin,
            desired,
            u16::try_from(index)? * 4096,
        )
        .await
        .map_err(|error| format!("earn {desired}: {error}"))?;
        let request = loot::QuickLootRequest {
            action: loot::QuickLootAction::Click,
            corpse: Some(corpse),
            category: None,
            recipient: None,
            recipient_id: None,
            fallback_to_main: false,
            filter_mode: None,
            filter_definition_ref: None,
        };
        let command = player.continuity.next_command_id;
        h.root.await_ready().await?;
        let (status, body) = exchange(
            &owner,
            &mut player,
            command,
            loot::COMMAND_TYPE_QUICK_LOOT,
            &loot::encode_quick_loot_request(&request).map_err(debug)?,
        )
        .await?;
        assert_eq!(status, CommandStatus::Accepted);
        let reply = loot::decode_quick_loot_result(&body).map_err(debug)?;
        assert!(
            reply
                .items
                .iter()
                .any(|item| item.item == drop && item.accepted),
            "Quick Loot transfers the exact earned {desired}: {reply:?}"
        );
    }
    let earned = quantities(&owner, player, requirements).await?;
    assert!(
        earned[0] > 0 && earned[1] > 0,
        "earned carried Core and prism: {earned:?}"
    );
    eprintln!("W07 earned Core and prism through corpse pickup: {earned:?}");

    let core_ref = native
        .item_index()
        .and_then(|index| index.definition_ref("Item", &core, "definition-r1"))
        .ok_or("native Core reference")?;
    let map = owner.bundle_map().ok_or("pinned Soulpit map")?;
    let obelisk = soulpit::OBELISK_POSITION;
    let reference = native
        .item_index()
        .and_then(|index| {
            index.definition_ref(
                "Item",
                &format!("oteryn:item.tibia.i{}", soulpit::OBELISK_INACTIVE_SOURCE_ID),
                "definition-r1",
            )
        })
        .ok_or("inactive obelisk definition")?;
    let at = crate::map::overlay::TilePos {
        x: obelisk.x,
        y: obelisk.y,
        floor: obelisk.floor,
    };
    let facts = map.facts.pinned();
    let tile = crate::map::view::compose_tile(&map.overlay, &facts, at)
        .map_err(debug)?
        .ok_or("native obelisk tile")?;
    let key = tile
        .entries
        .iter()
        .find_map(|entry| match entry.source.key() {
            crate::map::view::MapEntryKey::Base(key)
                if entry.facts.definition
                    == oteryn_protocol_oteryn::world_map::MapDefinition::Item(reference) =>
            {
                Some(key)
            }
            _ => None,
        })
        .ok_or("native obelisk placement")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let object = item_use::WorldObjectTarget {
        placement,
        expected_revision: facts.object_revision(key),
    };
    let payload = item_use::encode_item_use_intent(&item_use::UseIntent {
        target: item_use::UseTarget::ItemByDefinition(core_ref),
        use_with: None,
        use_with_map_item: Some(item_use::MapUseTarget::Object(object)),
        use_with_position: None,
    })
    .map_err(debug)?;
    let id = player.continuity.next_command_id;
    let channel_session = player.game_session_id;
    let channel_player = player;
    h.root.request_ready();
    assert!(h.root.maintain_ready_once().await.map_err(debug)?);
    let account: String = sqlx::query_scalar("SELECT account_id::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    evidence
        .evidence
        .refresh_account(&h.root, &h.node, &account)
        .await
        .map_err(debug)?;
    h.root.await_ready().await?;
    let (status, body, scope, _) = exchange_capture(
        &owner,
        &mut player,
        id,
        item_use::COMMAND_TYPE_USE_INTENT,
        |_| Ok(payload),
        true,
        &mut Vec::new(),
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(
        item_use::decode_use_result(&body).map_err(debug)?,
        item_use::UseDisposition::Committed
    );
    let scope = scope.ok_or("native Instance barrier")?;
    assert!(matches!(scope.scope, ActivityScope::Instance { .. }));
    assert_ne!(player.game_session_id, channel_session);
    let instance_fence = player.item_fence.ok_or("Instance fence")?;
    let instance = owner
        .activity_runtimes
        .get(
            instance_fence.runtime_scope,
            instance_fence.scope_ownership_generation.get(),
        )
        .ok_or("Instance runtime")?;
    let room = owner.runtime_view(&instance);
    assert_eq!(
        quantities(&room, player, requirements).await?,
        [earned[0] - 1, earned[1]]
    );
    finish_waves(&owner, &room, channel_player, &mut player, scope.handoff)
        .await
        .map_err(|error| format!("run Soulpit waves: {error}"))?;
    assert_ne!(player.game_session_id, channel_session);
    let persisted = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(player.game_session_id)
        .await?
        .0;
    assert_eq!(persisted.session_state(), GameSessionState::Active);
    let exit = soulpit::EXIT_POSITION;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(player.runtime_actor.ok_or("returned actor")?)
            .map_err(debug)?
            .position(),
        MovementLocalPosition {
            x: i32::from(exit.x),
            y: i32::from(exit.y),
            floor: i16::from(-exit.floor)
        }
    );
    h.root.await_ready().await?;
    let fresh_fence = owner
        .current_quest_fence(player.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("returned gameplay fence")?;
    h.root.await_ready().await?;
    let last = h
        .root
        .read_character_last_position(&authority, &h.node, fresh_fence)
        .await?
        .ok_or("durable return position")?
        .record
        .cell;
    assert_eq!(
        (last.x, last.y, last.floor),
        (i32::from(exit.x), i32::from(exit.y), i16::from(-exit.floor))
    );
    assert_eq!(
        item_fence_of(persisted)
            .ok_or("durable return fence")?
            .runtime_scope,
        fence.runtime_scope
    );
    assert_eq!(
        quantities(&owner, player, requirements).await?,
        [earned[0] - 1, earned[1]]
    );
    let command = player.continuity.next_command_id;
    h.root.await_ready().await?;
    let (status, page) = exchange(
        &owner,
        &mut player,
        command,
        animus::COMMAND_TYPE_ANIMUS_MASTERY_QUERY,
        &(animus::AnimusPage {
            offset: 0,
            limit: 10,
        })
        .encode()
        .ok_or("Animus query")?,
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted);
    let page = animus::decode_page(&page).ok_or("native mastery page")?;
    assert_eq!(page.total, 1);
    assert_eq!(page.keys, [RAT]);
    eprintln!(
        "W07 POSTGRES_CASE_COMPLETED: earned Core and prism, obelisk debit, four waves, durable return and Animus"
    );
    Ok(())
}

/// Publish the pinned Channel's initial epoch through the same Control owner as node boot.
async fn issue_world(
    h: &Harness,
    pin: &crate::foundation::ChannelContentPin,
    player: AdmittedSession,
) -> TestResult {
    let world = sqlx::types::Uuid::from_bytes(*player.world_id.as_bytes());
    let channel = sqlx::types::Uuid::from_bytes(*player.channel_id.as_bytes());
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,$1,$2,4)")
        .bind(world)
        .bind(channel)
        .execute(&h.pool)
        .await?;
    sqlx::query("SELECT game_content_record_activation($1,$2,1,NULL,$3,$4,$5)")
        .bind(world)
        .bind(channel)
        .bind(pin.server_artifact_digest().as_slice())
        .bind(pin.client_artifact_digest().as_slice())
        .bind(pin.frame_binding_digest().as_slice())
        .execute(&h.pool)
        .await?;
    let hex = |digest: [u8; 32]| {
        digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    assert!(
        sqlx::query_scalar::<_, bool>(include_str!(
            "../../../../../../tools/qualification/node_boot/world_epoch.sql"
        ))
        .bind(world)
        .bind(channel)
        .bind(hex(pin.server_artifact_digest()))
        .bind(hex(pin.map_revision_digest()))
        .fetch_one(&h.pool)
        .await?
    );
    Ok(())
}

async fn quantities(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: AdmittedSession,
    items: [&str; 2],
) -> TestResult<[i64; 2]> {
    owner.root.await_ready().await?;
    let inventory = owner
        .root
        .read_item_use_inventory(
            owner.character,
            owner.holder,
            player.item_fence.ok_or("inventory fence")?,
        )
        .await?;
    Ok(items.map(|key| {
        inventory
            .backpack
            .iter()
            .flat_map(|bag| &bag.entries)
            .chain(inventory.nested.iter().map(|(_, entry)| entry))
            .filter(|entry| entry.item.definition.production_key == key)
            .map(|entry| i64::from(entry.item.quantity))
            .sum()
    }))
}

async fn acquire_drop(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    player: AdmittedSession,
    origin: MovementLocalPosition,
    desired: &str,
    source_offset: u16,
) -> TestResult<([u8; 16], [u8; 16])> {
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native rewards")?;
    let queue = owner.states.attack.lock().await.kills().clone();
    let actor = player.runtime_actor.ok_or("Channel player")?;
    let at = MovementLocalPosition {
        x: origin.x - 1,
        ..origin
    };
    // Select a fixture kill occurrence by its real seeded drop draw. Only the
    // selected natural drops are passed to the production reward settlement.
    let now = owner.owner_now();
    let mut runtime = owner.runtime.lock().await;
    let pin = runtime.content_pin().clone();
    let lease = runtime
        .bound_attacker_lease(actor, player.game_session_id)
        .map_err(debug)?;
    let mut matched = false;
    for source in source_offset + 1..=source_offset + 4096 {
        let snapshot = runtime
            .realize_native_qualification_spawn_with_forge(
                source,
                pin.clone(),
                RAT,
                at,
                Some(ForgeCreature::Fiendish),
            )
            .map_err(debug)?;
        let target = snapshot.actor;
        let principal = commit_fixture_kill(
            &mut runtime,
            player,
            target,
            u64::from(source) + 10_000,
            now.get() / 1000,
        )?;
        let occurrence = {
            let mut death = runtime.borrow_combat_death();
            crate::combat::project_fixed_one_creature_death(&mut death, target).map_err(debug)?;
            death
                .reward_occurrence(target, *lease.character_id().as_bytes())
                .map_err(debug)?
                .0
        };
        let drops = crate::gameplay_transport::echo_warden::drops::soul_core_drops(
            &runtime,
            native.reward_table(),
            RAT,
            occurrence,
            true,
            true,
        )
        .ok_or("fiendish draw")?;
        if drops.iter().any(|item| item.production_key == desired) {
            record_creature_kill(
                &mut runtime,
                KillSink {
                    prey: None,
                    activity: &[],
                    queue: &queue,
                    rewards: native.reward_table(),
                    charms: None,
                },
                target,
                principal,
                now.get() / 1000,
                Some(now),
            );
            matched = true;
            break;
        }
        runtime.remove_encounter_actor(target).map_err(debug)?;
    }
    drop(runtime);
    assert!(matched, "bounded fixture draw search for {desired}");
    drain_rewards(owner, player).await?;
    let (corpse, item): (Vec<u8>, Vec<u8>) = sqlx::query_as(
        "SELECT uuid_send(e.parent_item_instance_id), uuid_send(i.item_instance_id)
         FROM game_item_corpse_container_entries e
         JOIN game_item_instances i USING(item_instance_id)
         JOIN game_item_mint_receipts r ON r.item_instance_id=i.item_instance_id
           AND r.transaction_id=i.minted_transaction_id
           AND r.destination_parent_item_instance_id=e.parent_item_instance_id
         WHERE i.definition_production_key=$1 AND i.lifecycle=1
         ORDER BY e.placed_transaction_id LIMIT 1",
    )
    .bind(desired)
    .fetch_one(&h.pool)
    .await?;
    Ok((
        corpse.try_into().map_err(|_| "corpse identity")?,
        item.try_into().map_err(|_| "drop identity")?,
    ))
}

fn commit_fixture_kill(
    runtime: &mut crate::foundation::ChannelRuntimeV1,
    player: AdmittedSession,
    target: ExactActorRef,
    command: u64,
    now_ms: u64,
) -> TestResult<CapturedRewardPrincipal> {
    let actor = player.runtime_actor.ok_or("kill fixture player")?;
    let lease = runtime
        .bound_attacker_lease(actor, player.game_session_id)
        .map_err(debug)?;
    let health = runtime.companion_snapshot(target).map_err(debug)?.health;
    let damage = if runtime.soulpit_variant(target).is_some() {
        health * 2
    } else {
        health
    };
    runtime
        .borrow_exact_actor_commit_at(now_ms)
        .commit_damage_for_bound_attacker(
            target,
            actor,
            CommandRef::new(player.game_session_id, CommandId::new(command)?),
            0,
            crate::foundation::OwnerDamageCommand {
                target: RAT.as_bytes(),
                occurrence: b"w07-fixture-kill",
                binding: b"w07-fixture-kill",
                damage,
            },
        )
        .map_err(debug)?;
    assert!(
        !runtime.contains_live_creature(target),
        "fixture kill actually defeated the actor"
    );
    Ok(CapturedRewardPrincipal {
        character: lease.character_id(),
        lease_generation: lease.generation(),
        session: player.game_session_id,
        actor,
    })
}

async fn drain_rewards(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: AdmittedSession,
) -> TestResult {
    for retry in 0..8 {
        owner.root.await_ready().await?;
        if owner.drain_kill_rewards(player.game_session_id).await == DrainOutcome::Drained {
            return Ok(());
        }
        eprintln!("W07 kill settlement deferred, attempt {}", retry + 1);
    }
    Err("kill rewards did not drain".into())
}

async fn finish_waves(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    room: &ComposedFreshAdmission<'_, '_, '_>,
    channel_player: AdmittedSession,
    player: &mut AdmittedSession,
    handoff: [u8; 16],
) -> TestResult {
    let fence = player.item_fence.ok_or("wave fence")?;
    let snapshot = async || -> TestResult<_> {
        owner.root.await_ready().await?;
        let state = owner
            .root
            .read_soulpit_encounter(
                owner.character,
                owner.holder,
                handoff,
                fence.runtime_scope,
                fence.scope_ownership_generation,
            )
            .await?
            .ok_or("durable encounter")?;
        Ok(state.encounter.snapshot())
    };
    let native = room
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("wave content")?;
    let queue = room.states.attack.lock().await.kills().clone();
    let channel_clock = NativeOwnerClock::new(owner);
    let room_clock = NativeOwnerClock::new(room);
    let instance_player = *player;
    let mut now = owner.owner_now().get();
    for wave in 1..=soulpit::WAVE_COUNT {
        let mut live = snapshot().await?;
        let mut global_due = now;
        for attempt in 1..=32 {
            if live.phase == EncounterPhase::Fighting && live.wave == wave {
                break;
            }
            assert!(
                !live.phase.is_terminal(),
                "wave {wave} ended early: {live:?}"
            );
            let clear_previous = live.wave < wave;
            let global = clear_previous && now >= global_due;
            if global {
                global_due = now + 1_000_000;
            }
            channel_clock.set(now);
            room_clock.set(now);
            owner.root.await_ready().await?;
            let next = owner
                .drive_shared_soulpits(now, global)
                .await
                .map_err(debug)?;
            live = snapshot().await?;
            if live.phase == EncounterPhase::Fighting && live.wave == wave {
                break;
            }
            eprintln!("W07 wave {wave} awaiting spawn, pass {attempt}, state={live:?}");
            now = if live.wave < wave {
                next.map_or(global_due, |due| due.min(global_due))
            } else {
                next.ok_or("scheduled production wave")?
            }
            .max(now + 1);
        }
        assert_eq!((live.phase, live.wave), (EncounterPhase::Fighting, wave));
        {
            let mut runtime = room.runtime.lock().await;
            let targets: Vec<_> = runtime
                .visible_entities()
                .creatures
                .into_iter()
                .filter_map(|entry| {
                    runtime
                        .soulpit_variant(entry.actor)
                        .filter(|tag| tag.wave == wave && !tag.is_summon)
                        .map(|tag| (entry.actor, tag.monster_id))
                })
                .collect();
            assert_eq!(targets.len(), live.monsters_alive);
            assert!(!targets.is_empty());
            for (target, monster) in targets {
                let principal = commit_fixture_kill(
                    &mut runtime,
                    instance_player,
                    target,
                    u64::from(wave) * 1000 + monster,
                    now / 1000,
                )?;
                record_creature_kill(
                    &mut runtime,
                    KillSink {
                        prey: None,
                        activity: &[],
                        queue: &queue,
                        rewards: native.reward_table(),
                        charms: None,
                    },
                    target,
                    principal,
                    now / 1000,
                    Some(room.owner_now()),
                );
            }
        }
        drain_rewards(room, instance_player).await?;
        now = now.max(live.wave_started_at_micros + WAVE_CHECK_DELAY_MICROS);
        eprintln!(
            "W07 cleared native wave {wave} with {} actors",
            live.monsters_alive
        );
    }
    let scope = capture_activity_return(owner, player, &mut Vec::new(), async {
        let expires = snapshot().await?.started_at_micros + soulpit::TIME_LIMIT_MICROS;
        let mut global_due = now;
        for attempt in 1..=32 {
            assert!(now < expires, "completion must occur before the timeout");
            channel_clock.set(now);
            room_clock.set(now);
            owner.root.await_ready().await?;
            let global = now >= global_due;
            if global {
                global_due = now + 1_000_000;
            }
            let due = owner
                .drive_shared_soulpits(now, global)
                .await
                .map_err(debug)?;
            // Delivery of the return barrier prunes the Instance alias, possibly before this
            // pass ends. The original Channel lineage survives it.
            let current = owner.activity_runtimes.current_connection(channel_player);
            if current.game_session_id != channel_player.game_session_id
                && current.game_session_id != instance_player.game_session_id
            {
                return Ok(());
            }
            eprintln!("W07 awaiting autonomous return, pass {attempt}");
            now = due
                .map_or(global_due, |due| due.min(global_due))
                .max(now + 1);
        }
        Err("no autonomous return".into())
    })
    .await?;
    assert!(matches!(scope.scope, ActivityScope::Channel { .. }));
    assert_eq!(
        scope.source_session,
        *instance_player.game_session_id.as_bytes()
    );
    assert_eq!(scope.session, *player.game_session_id.as_bytes());
    Ok(())
}
