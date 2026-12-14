//! W16 qualification through the native entry, combat and loot owners.
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::content::NativeEntryStart;
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::{
    CharacterId, CharacterLease, CommandStatus, GameSessionId, MovementLocalPosition, WorldId,
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use crate::gameplay_transport::kill_reward::{AppendOutcome, TakeOutcome};
use crate::map::overlay::TilePos;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_items::loot_plan::{LootPlanDeathKey, plan_creature_loot};
use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
use oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1;
use oteryn_protocol_oteryn::quick_loot::{
    CAPABILITY_QUICK_LOOT_V1, COMMAND_TYPE_QUICK_LOOT, QuickLootAction, QuickLootRequest,
    decode_quick_loot_result, encode_quick_loot_request,
};
use oteryn_protocol_oteryn::world_spatial_entities::{
    CAPABILITY_WORLD_SPATIAL_ENTITIES, EntityRef,
};
use std::time::Duration;

const MISSING_SETTLEMENT: &str = "owner tick must commit the scoped corpse";
const WARDEN: &str = "oteryn:creature.radiant_warden";

#[test]
fn train5_radiant_warden_entry_to_loot() -> TestResult {
    run("train5_warden_loot", false)
}

#[test]
fn train5_radiant_warden_refuses_other_scope_loot() -> TestResult {
    run("train5_warden_scope", true)
}

fn run(tag: &'static str, foreign_attempt: bool) -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    scenario_thread::run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, tag, false, false).await?;
        let result = qualify(&h, foreign_attempt).await;
        h.cleanup().await?;
        result
    })
}

async fn qualify(h: &Harness, foreign_attempt: bool) -> TestResult {
    use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};
    let _normal_rates = test_clock::set(Schedule::default(), 0);
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_loop_monster(world, false);
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let declarations: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/world/spawns/spawns-02000-03999.json"
    ))?;
    let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    let quest_catalogue = std::sync::Arc::new(
        oteryn_gameplay_quests::quest::task_board::extend(lowered.catalogue()).map_err(debug)?,
    );
    let point = declarations["records"]
        .as_array()
        .ok_or("authored spawn declarations")?
        .iter()
        .filter_map(|source| source["declaration"]["points"].as_array())
        .flatten()
        .find(|point| point["creature"] == WARDEN)
        .ok_or_else(|| format!("{WARDEN} has no pinned spawn point"))?;
    let respawn_ms = point["respawn_ms"]
        .as_u64()
        .ok_or("pinned respawn period")?;
    let cell = &point["cell"];
    let target_tile = TilePos {
        x: u16::try_from(cell["x"].as_u64().ok_or("spawn x")?)?,
        y: u16::try_from(cell["y"].as_u64().ok_or("spawn y")?)?,
        floor: -i8::try_from(cell["floor"].as_u64().ok_or("spawn floor")?)?,
    };
    let entry_tile = TilePos {
        x: target_tile.x.checked_sub(1).ok_or("spawn approach x")?,
        ..target_tile
    };
    let bundle = super::source_world_crop::world(entry_tile, target_tile, entry_tile, native)?;
    assert!(
        bundle.enterable(entry_tile),
        "{WARDEN}: approach must be walkable"
    );
    assert!(
        bundle.enterable(target_tile),
        "{WARDEN}: spawn must be walkable"
    );
    let local = |cell: TilePos| (i32::from(cell.x), i32::from(cell.y), -i16::from(cell.floor));
    let player_start = local(entry_tile);
    let spawn_cell = local(target_tile);
    let frame = bundle.frame_binding_digest(world);
    let qualified = pin.qualified_room();
    let combat_room = qualified
        .bundle_view(
            bundle
                .movement_cells(qualified.movement_cells())
                .map_err(debug)?,
            frame,
            bundle.map_revision_digest(),
            NativeEntryStart {
                x: player_start.0,
                y: player_start.1,
                floor: player_start.2,
            },
        )
        .ok_or("qualified Radiant combat map")?;

    let request = prepare_current_session(h).await?;
    super::item_look_fixtures::seed_main_backpack(h, &[]).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let content_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        active.identity().server_artifact_digest(),
        active.identity().client_artifact_digest(),
        frame,
        bundle.map_revision_digest(),
        player_start,
    );
    activate(h, 43, &content_pin).await?;
    let mut deps = Dependencies::with_content_and_capacity(
        content_pin.clone(),
        qualified.clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        3, // One player, one creature, and activation headroom.
    )?;
    deps.combat_room = Some(combat_room.clone());
    let actor = deps.actor;
    let session = deps.admitted.game_session_id;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.quest_catalogue = Some(quest_catalogue);
    owner.movement_cells = combat_room.movement_cells().into();

    let mut admitted = deps.admitted;
    let (entry, item_fence, _) = Box::pin(owner.initialize_first_entry(
        &request,
        session,
        request.operation().authorization.transport,
        actor,
    ))
    .await;
    assert_eq!(entry, FirstEntryOutcome::Positioned);
    admitted.first_entry = entry;
    admitted.item_fence = Some(item_fence.ok_or("native entry item fence")?);
    let at = MovementLocalPosition {
        x: player_start.0,
        y: player_start.1,
        floor: player_start.2,
    };
    assert_eq!(
        deps.runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        at
    );
    // Boost the positioned actor for a short fight with the pinned Warden HP.
    {
        let runtime = deps.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let state = states
            .get_mut(&runtime, actor, session)
            .ok_or("native entry combat state")?;
        let facts = state.character_facts();
        state
            .rebase_level_vitals(1_000_000, facts.max_health, facts.max_mana)
            .ok_or("fixture combat level")?;
    }
    let reward = native.reward_table().row(WARDEN).map_err(debug)?;
    let loot_ref = reward.loot_table_ref.as_ref().ok_or("pinned loot table")?;
    // Advance the free slot to a qualifying occurrence without changing odds.
    let generation = (1..=20_000)
        .find(|generation| {
            plan_creature_loot(
                LootPlanDeathKey::new(id(42), id(43), 1, actor.actor_local_id() + 1, *generation),
                loot_ref,
                &reward.loot_table,
            )
            .is_ok_and(|plan| !plan.entries.is_empty())
        })
        .ok_or("positive pinned loot occurrence")?;
    {
        let mut runtime = deps.runtime.lock().await;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        let hp = u64::try_from(
            runtime
                .companion_policy(WARDEN)
                .map_err(debug)?
                .maximum_health,
        )?;
        let unused_session = GameSessionId::decode(&id(245)).map_err(debug)?;
        for _ in 1..generation {
            let unused = runtime
                .reserve_fresh_session(unused_session)
                .map_err(debug)?;
            runtime
                .rollback_definitely_uncommitted(unused)
                .map_err(debug)?;
        }
        runtime
            .realize_activation_spawns(vec![(
                vec![spawn_cell],
                respawn_ms,
                crate::map::boot::BUNDLE_OCCUPANCY_RETRY_MS,
                WARDEN.to_owned(),
                hp,
            )])
            .map_err(debug)?;
    }
    owner.drain_monster_melee().await;
    let target = {
        let runtime = deps.runtime.lock().await;
        let live = runtime
            .spawn_point_creatures()
            .first()
            .and_then(|(_, _, live)| *live)
            .ok_or("native Warden spawn")?;
        assert_eq!(live.actor_local_generation(), generation);
        let row = runtime
            .visible_entities()
            .creatures
            .into_iter()
            .find(|row| row.actor == live)
            .ok_or("visible Warden")?;
        EntityRef {
            identity: live.placement_identity(),
            generation: row.generation,
        }
    };
    owner.admit_progression_session(&mut admitted).await;
    assert!(
        owner.progression_binding(session).is_some(),
        "{WARDEN} progression admission"
    );
    owner.refresh_quest_session(session, true).await;
    {
        let runtime = deps.runtime.lock().await;
        let mut attacks = owner.states.attack.try_lock().map_err(debug)?;
        assert_eq!(
            attacks.set_target(
                &runtime,
                Some(&combat_room),
                actor,
                session,
                owner.owner_now(),
                Some(target),
                1
            ),
            AttackIntentDisposition::Ok
        );
    }
    for _ in 0..64 {
        owner.refresh_attack_weapon(actor, session).await;
        owner.drain_auto_attacks().await;
        if owner
            .states
            .attack
            .lock()
            .await
            .kills()
            .has_session(session)
        {
            break;
        }
        owner.clock_origin -= Duration::from_secs(3);
    }

    let queue = owner.states.attack.lock().await.kills().clone();
    let lease = admitted
        .item_fence
        .ok_or("kill fence")?
        .character_lease_generation;
    let TakeOutcome::Taken(captured) = queue.take(session, lease) else {
        return Err("normal auto attack did not queue a lethal Warden hit".into());
    };
    let replay = captured.entry().ok_or("captured Warden death")?.clone();
    captured.requeue();
    let death = replay.facts.death;
    let channel = death.channel_id().ok_or("Channel death")?;
    assert_eq!(channel, deps.admitted.channel_id);
    assert_eq!(death.actor_local_generation(), generation);
    assert_eq!(death.actor_local_id(), actor.actor_local_id() + 1);
    let plan = plan_creature_loot(
        LootPlanDeathKey::new(
            *death.world_id().as_bytes(),
            *channel.as_bytes(),
            death.scope_ownership_generation().get(),
            death.actor_local_id(),
            death.actor_local_generation(),
        ),
        loot_ref,
        &reward.loot_table,
    )?;
    assert!(!plan.entries.is_empty());

    let expected = plan
        .entries
        .iter()
        .map(|entry| {
            (
                i64::from(entry.draw_ordinal),
                entry.purpose_key.clone(),
                entry.item.family.clone(),
                entry.item.production_key.clone(),
                entry.item.revision_ref.clone(),
                i64::from(entry.quantity),
            )
        })
        .collect::<Vec<_>>();
    let limit = i64::try_from(expected.len())? + 1;
    // The exact observation that qualifies settlement must fail while the
    // lethal hit is queued and the owner turn is withheld.
    let observe_settlement = async || -> TestResult<Settled> {
        settled(h, limit)
            .await?
            .ok_or_else(|| MISSING_SETTLEMENT.into())
    };
    match observe_settlement().await {
        Err(error) => assert_eq!(error.to_string(), MISSING_SETTLEMENT),
        Ok(_) => return Err("withheld turn unexpectedly settled the kill".into()),
    }
    for _ in 0..8 {
        owner
            .tick_actor_combat(actor, session)
            .await
            .ok_or("owner combat tick")?;
        if !queue.has_session(session) {
            break;
        }
        h.root.maintain_ready_once().await.map_err(debug)?;
    }
    assert!(
        !queue.has_session(session),
        "owner tick must settle the queued Warden death"
    );
    let settled_before = observe_settlement().await?;
    let corpse = settled_before.corpse;
    assert_eq!(
        settled_before.definition,
        reward
            .corpse_item
            .as_ref()
            .ok_or("pinned Warden corpse")?
            .production_key
    );
    assert_eq!(settled_before.drops, expected);
    let projection = deps.runtime.lock().await.visible_corpses();
    let [visible] = projection.as_slice() else {
        return Err("one bound Warden corpse must be visible".into());
    };
    assert_eq!(visible.item.item_instance_id, corpse);
    assert_eq!(
        visible.position,
        MovementLocalPosition {
            x: spawn_cell.0,
            y: spawn_cell.1,
            floor: spawn_cell.2
        }
    );

    assert_eq!(queue.append(replay), AppendOutcome::Queued);
    owner
        .tick_actor_combat(actor, session)
        .await
        .ok_or("duplicate owner combat tick")?;
    assert!(
        !queue.has_session(session),
        "duplicate death must be processed"
    );
    assert_eq!(settled(h, limit).await?.as_ref(), Some(&settled_before));

    let unclaimed = |observed: Option<&Settled>| observed == Some(&settled_before);
    if foreign_attempt {
        let (node, mut second) = super::chat_world_fixture::admit_second_node(h).await?;
        activate(
            h,
            super::chat_world_fixture::RECIPIENT_CHANNEL,
            &content_pin,
        )
        .await?;
        let fence = second
            .admitted
            .item_fence
            .ok_or("foreign current item fence")?;
        assert_ne!(
            fence.runtime_scope,
            item_fence.ok_or("entry scope")?.runtime_scope
        );
        let assignment = h
            .root
            .read_runtime_scope_assignment(fence.runtime_scope)
            .await
            .map_err(debug)?
            .ok_or("foreign Channel assignment")?;
        let holder = node.fact();
        let mut runtime = crate::foundation::ChannelRuntimeV1::from_committed_assignment(
            world,
            second.admitted.channel_id,
            holder.node_id(),
            holder.registration_revision(),
            assignment.ownership_generation,
            assignment.source_revision,
            &assignment.decision_identity,
            2,
            content_pin,
        )
        .map_err(debug)?;
        let foreign_session = second.admitted.game_session_id;
        let reservation = runtime
            .reserve_fresh_session(foreign_session)
            .map_err(debug)?;
        let foreign_actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_first_entry_position(foreign_actor)
            .map_err(debug)?;
        assert_eq!(
            runtime
                .read_actor_position(foreign_actor)
                .map_err(debug)?
                .position(),
            at
        );
        runtime
            .bind_attacker_lease(
                foreign_actor,
                foreign_session,
                CharacterLease::new(
                    CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
                    fence.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        second.runtime = tokio::sync::Mutex::new(runtime);
        second.admitted.runtime_actor = Some(foreign_actor);
        let mut foreign = second.owner_from(&h.root, &node, &authority);
        foreign.active_generation = Some(active);
        foreign.movement_cells = combat_room.movement_cells().into();
        super::item_look_fixtures::seed_character_backpack(
            h,
            super::chat_world_fixture::RECIPIENT,
            73,
            &[],
        )
        .await?;
        second.initialize(&foreign).await;
        let foreign_admitted = second.admitted;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(fence.character_id.as_bytes().as_slice()).execute(&h.pool).await?;

        // Wait for the priority window to expire so it cannot explain the refusal.
        tokio::time::timeout(Duration::from_secs(15), async {
            loop {
                let public: bool = sqlx::query_scalar(
                    "SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint >= materialized_at + 10000
                     FROM game_item_mint_receipts WHERE item_instance_id=encode($1,'hex')::uuid",
                ).bind(corpse.as_slice()).fetch_one(&h.pool).await?;
                if public { return Ok::<(), sqlx::Error>(()); }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }).await??;
        let result = click(&foreign, foreign_admitted, corpse).await?;
        assert!(
            result.items.is_empty(),
            "a different Channel cannot claim the Warden corpse"
        );
        let foreign_moves: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_item_loop_move_receipts WHERE game_session_id=encode($1,'hex')::uuid",
        ).bind(foreign_admitted.game_session_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(
            foreign_moves, 0,
            "foreign loot cannot advance a transfer receipt"
        );
        assert!(
            unclaimed(settled(h, limit).await?.as_ref()),
            "refused loot must leave the same corpse and receipts"
        );
    }

    let result = click(&owner, admitted, corpse).await?;
    assert_eq!(result.items.len(), expected.len());
    assert!(result.items.iter().all(|item| item.accepted));
    assert!(settled_before.drop_instances.iter().all(|id| {
        result
            .items
            .iter()
            .any(|item| item.item.as_slice() == id.as_slice())
    }));
    let observed = settled(h, limit).await?;
    if foreign_attempt {
        assert!(
            !unclaimed(observed.as_ref()),
            "a valid same-scope claim must fail the unchanged-custody check"
        );
    }
    let fresh = observed.ok_or("fresh corpse observation")?;
    assert_eq!(fresh.corpse, corpse);
    assert!(
        fresh.drops.is_empty(),
        "native loot must move the drops out of corpse custody"
    );
    let mut expected_carried = std::collections::BTreeMap::new();
    for (_, _, family, item, revision, quantity) in expected {
        *expected_carried
            .entry((family, item, revision))
            .or_insert(0) += quantity;
    }
    let carried: Vec<(String, String, String, i64)> = sqlx::query_as(
        "SELECT i.definition_family,i.definition_production_key,i.definition_revision_ref,sum(i.quantity)::bigint
         FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id)
         JOIN game_item_mint_receipts r USING(item_instance_id)
         JOIN game_item_container_slots s ON s.character_id=e.character_id
            AND s.item_instance_id=e.parent_item_instance_id
         WHERE e.character_id=encode($1,'hex')::uuid AND i.lifecycle=1
            AND r.loot_purpose_key = ANY($2)
         GROUP BY 1,2,3 LIMIT $3",
    ).bind(id(41).as_slice())
        .bind(plan.entries.iter().map(|entry| entry.purpose_key.as_str()).collect::<Vec<_>>())
        .bind(limit).fetch_all(&h.pool).await?;
    let actual_carried = carried
        .into_iter()
        .map(|(family, item, revision, quantity)| ((family, item, revision), quantity))
        .collect::<std::collections::BTreeMap<_, _>>();
    assert_eq!(expected_carried, actual_carried);
    Ok(())
}

async fn activate(h: &Harness, channel: u8, pin: &ChannelContentPin) -> TestResult {
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(id(42).as_slice()).bind(id(channel).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, $3::text::numeric(20,0), NULL, $4, $5, $6)")
        .bind(id(42).as_slice()).bind(id(channel).as_slice()).bind(pin.activation_sequence().to_string())
        .bind(pin.server_artifact_digest().as_slice()).bind(pin.client_artifact_digest().as_slice())
        .bind(pin.frame_binding_digest().as_slice()).execute(&h.pool).await?;
    Ok(())
}

type LootRow = (i64, String, String, String, String, i64);
type MintedDrop = (Vec<u8>, i64, String, String, String, String, i64);
#[derive(Debug, PartialEq, Eq)]
struct Settled {
    corpse: [u8; 16],
    definition: String,
    drop_instances: Vec<Vec<u8>>,
    drops: Vec<LootRow>,
}

async fn settled(h: &Harness, limit: i64) -> TestResult<Option<Settled>> {
    let rows: Vec<(Vec<u8>, String)> = sqlx::query_as(
        "SELECT uuid_send(g.item_instance_id), i.definition_production_key
         FROM game_item_ground_locations g JOIN game_item_instances i USING(item_instance_id)
         JOIN game_item_mint_receipts r USING(item_instance_id)
         WHERE r.loot_purpose_key='CORPSE_MATERIALIZATION'
           AND g.world_id=encode($1,'hex')::uuid AND g.channel_id=encode($2,'hex')::uuid
           AND g.runtime_scope_ownership_generation=1 LIMIT 2",
    )
    .bind(id(42).as_slice())
    .bind(id(43).as_slice())
    .fetch_all(&h.pool)
    .await?;
    let [(corpse, key)] = rows.as_slice() else {
        assert!(rows.is_empty(), "duplicate Warden corpse");
        return Ok(None);
    };
    let rows: Vec<MintedDrop> = sqlx::query_as(
        "SELECT uuid_send(i.item_instance_id),r.draw_ordinal,r.loot_purpose_key,i.definition_family,i.definition_production_key,i.definition_revision_ref,i.quantity
         FROM game_item_corpse_container_entries e JOIN game_item_instances i USING(item_instance_id)
         JOIN game_item_mint_receipts r USING(item_instance_id)
         WHERE e.parent_item_instance_id=encode($1,'hex')::uuid ORDER BY r.draw_ordinal LIMIT $2",
    ).bind(corpse.as_slice()).bind(limit).fetch_all(&h.pool).await?;
    let (drop_instances, drops) = rows
        .into_iter()
        .map(|(id, ordinal, purpose, family, key, revision, quantity)| {
            (id, (ordinal, purpose, family, key, revision, quantity))
        })
        .unzip();
    Ok(Some(Settled {
        corpse: corpse.as_slice().try_into()?,
        definition: key.clone(),
        drop_instances,
        drops,
    }))
}

async fn click(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    corpse: [u8; 16],
) -> TestResult<oteryn_protocol_oteryn::quick_loot::QuickLootResult> {
    let command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: admitted.continuity.next_command_id,
        item_fence: admitted.item_fence,
    };
    let request = QuickLootRequest {
        action: QuickLootAction::Click,
        corpse: Some(corpse),
        category: None,
        recipient: None,
        recipient_id: None,
        fallback_to_main: false,
        filter_mode: None,
        filter_definition_ref: None,
    };
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[
            CAPABILITY_ITEM_VIEW_MOVE_V1,
            CAPABILITY_WORLD_SPATIAL_ENTITIES,
            CAPABILITY_QUICK_LOOT_V1,
        ],
    )
    .ok_or("native loot capabilities")?;
    let replies = super::questl2_fixture::wire_sequence(
        owner,
        &mut admitted,
        vec![(
            command.command_id,
            COMMAND_TYPE_QUICK_LOOT,
            encode_quick_loot_request(&request).map_err(debug)?,
        )],
    )
    .await?;
    let [reply] = replies.as_slice() else {
        return Err("expected one loot reply".into());
    };
    let result = decode_quick_loot_result(reply).map_err(debug)?;
    assert_eq!(
        owner.quick_loot(admitted, command, request).await,
        Some((CommandStatus::Accepted, result.clone()))
    );
    Ok(result)
}
