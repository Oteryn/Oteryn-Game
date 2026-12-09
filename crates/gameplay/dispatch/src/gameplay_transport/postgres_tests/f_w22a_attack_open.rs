use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::w22a_loot_fixtures::{CASE, Case, table_override};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    AuthenticatedTransportRefV1, CharacterId, CharacterLease, MovementLocalPosition, WorldId,
};
use crate::gameplay_transport::connection::{
    ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority, ResumeAttempt,
};
use crate::gameplay_transport::container_view::{ContainerPlan, ContainerViewState};
use crate::gameplay_transport::item_view::{ItemKey, OpenDecision, SessionItemView};
use crate::gameplay_transport::kill_reward::{
    DrainOutcome, KillSink, TakeOutcome, record_creature_kill,
};
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};
use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
use oteryn_protocol_oteryn::container_tree::{
    ContainerViewIntent, ContainerViewOutcome, decode_container_views_with_appearances,
};
use oteryn_protocol_oteryn::item_view::decode_open_container_with_appearances;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::time::Duration;

const PLAYER: MovementLocalPosition = MovementLocalPosition {
    x: 2,
    y: 11,
    floor: 7,
};
const TARGET: MovementLocalPosition = MovementLocalPosition { x: 1, ..PLAYER };
const RAT: &str = "oteryn:creature.rat";

#[test]
fn f_w22a_attack_then_open_replies_with_the_durable_loot_tree() -> TestResult {
    postgres(
        "f_w22a_attack_then_open_replies_with_the_durable_loot_tree",
        false,
    )
}

#[test]
fn f_w22a_reconnect_with_a_queued_death_then_replay_keeps_original_loot() -> TestResult {
    postgres(
        "f_w22a_reconnect_with_a_queued_death_then_replay_keeps_original_loot",
        true,
    )
}

fn postgres(name: &'static str, reconnect: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async move |admin| {
        let _calendar = test_clock::set(Schedule::default(), 0);
        let h =
            Harness::create_with_admission_seed(admin, "w22a_attack_open", false, false).await?;
        let result = exercise(&h, reconnect).await;
        h.cleanup().await?;
        result?;
        println!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn exercise(h: &Harness, reconnect: bool) -> TestResult {
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let loot = nested_loot_table()?;
    let (controller, active_pin) =
        crate::content::native_gameplay::test_support::activated_with_custom_loot_tables(
            world,
            None,
            Some(&loot),
        );
    let active = controller.active().ok_or("active content")?;
    let native = active.native_gameplay().ok_or("native loot facts")?;
    let entry = active_pin.qualified_room();
    let bundle = crate::map::spell_tiles::tests::movement_arena::world();
    let room = entry
        .bundle_view(
            bundle
                .movement_cells(entry.movement_cells())
                .map_err(debug)?,
            bundle.frame_binding_digest(world),
            bundle.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: PLAYER.x,
                y: PLAYER.y,
                floor: PLAYER.floor,
            },
        )
        .ok_or("bundle movement room")?;
    let pin = ChannelContentPin::from_activation(
        world,
        active_pin.activation_sequence(),
        active_pin.identity().server_artifact_digest(),
        active_pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (PLAYER.x, PLAYER.y, PLAYER.floor),
    );
    let mut deps = Dependencies::with_content(
        pin.clone(),
        room.clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    deps.combat_room = Some(room.clone());
    let recovery = if reconnect {
        let source = super::house_transfer_fixtures::RecoverySource::start(h).await?;
        super::house_transfer_fixtures::prepare_owned_session(h).await?;
        Some(source)
    } else {
        prepare_current_session(h).await?;
        None
    };
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric(20,0),NULL,$4,$5,$6)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(active_pin.activation_sequence().to_string())
        .bind(active_pin.identity().server_artifact_digest().as_slice())
        .bind(active_pin.identity().client_artifact_digest().as_slice())
        .bind(room.frame_binding().digest().as_slice()).execute(&h.pool).await?;

    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    if let Some(recovery) = &recovery {
        owner.evidence = &recovery.evidence;
    }
    owner.movement_cells = room.movement_cells().into();
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(60))
        .ok_or("clock origin")?;
    let session = deps.admitted.game_session_id;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(session)
        .await?
        .0;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("current item fence")?;
    let actor = deps.actor;
    let target = {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(
                    CharacterId::decode(&id(41)).map_err(debug)?,
                    fence.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        runtime
            .realize_native_qualification_spawn(pin, RAT, TARGET)
            .map_err(debug)?;
        let rat = runtime
            .visible_entities()
            .creatures
            .first()
            .copied()
            .ok_or("visible rat")?;
        EntityRef {
            identity: rat.actor.placement_identity(),
            generation: rat.generation,
        }
    };
    deps.initialize(&owner).await;
    super::maintain_ready(&h.root).await?;
    assert_eq!(
        owner.attack_target(actor, session, 1, Some(target)).await,
        AttackIntentDisposition::Ok
    );
    let mut queued = false;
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
            queued = true;
            break;
        }
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(Duration::from_secs(3))
            .ok_or("swing clock")?;
    }
    assert!(queued, "the attack intent queued a native death");
    let replay = if reconnect {
        let captured = {
            let attack = owner.states.attack.lock().await;
            let TakeOutcome::Taken(taken) = attack.kills().take(session, 2) else {
                return Err("lethal attack's queued death".into());
            };
            let entry = taken.entry().ok_or("captured death")?;
            let captured = (entry.facts, entry.target, entry.activity_observed_at);
            taken.requeue();
            captured
        };
        assert!(
            mint_ids(h).await?.is_empty(),
            "death is still pending at disconnect"
        );
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        owner.states.command_ingress.admit(session);
        assert_eq!(
            owner.lose_control(admitted, Duration::ZERO, None).await,
            ControlLossResult::Recorded,
        );
        let token = super::house_transfer_fixtures::RecoverySource::token(2)?;
        let resumed = owner
            .resume(ResumeAttempt {
                game_session_id: session,
                recovery_material: token.as_bytes(),
                transport: AuthenticatedTransportRefV1::decode(&[2; 16]).map_err(debug)?,
                last_applied_server_sequence: admitted.continuity.server_sequence,
                supported_capabilities: &[],
            })
            .await
            .map_err(debug)?;
        assert_eq!(resumed.game_session_id, session);
        assert_eq!(resumed.continuity.connection_generation, 2);
        Some(captured)
    } else {
        None
    };
    for _ in 0..8 {
        if owner.drain_kill_rewards(session).await == DrainOutcome::Drained {
            break;
        }
        super::maintain_ready(&h.root).await?;
    }
    if let Some((facts, target, observed)) = replay {
        let settled = mint_ids(h).await?;
        assert_eq!(
            settled.len(),
            4,
            "one corpse plus the three selected loot items"
        );
        {
            let mut runtime = owner.runtime.lock().await;
            let attack = owner.states.attack.lock().await;
            record_creature_kill(
                &mut runtime,
                KillSink {
                    prey: None,
                    activity: &[],
                    queue: attack.kills(),
                    rewards: native.reward_table(),
                    charms: None,
                },
                target,
                facts.principal,
                facts.death_at_ms,
                observed,
            );
            assert!(
                attack.kills().has_session(session),
                "replayed death entered settlement"
            );
        }
        assert_eq!(
            owner.drain_kill_rewards(session).await,
            DrainOutcome::Drained
        );
        assert_eq!(mint_ids(h).await?, settled);
        return Ok(());
    }
    let corpse = owner
        .runtime
        .lock()
        .await
        .visible_corpses()
        .into_iter()
        .next()
        .ok_or("the durable corpse is visible")?;
    let key = ItemKey::Entity(corpse.identity);
    let observation = owner
        .observe_item_target(actor, key)
        .await
        .ok_or("corpse observation")?;
    let mut item_view = SessionItemView::resume(Default::default())
        .with_container_tree()
        .with_appearances();
    let (decision, reply) = item_view.open(key, observation).map_err(debug)?;
    assert_eq!(decision, OpenDecision::Open);
    let corpse_view =
        decode_open_container_with_appearances(&reply.ok_or("open corpse reply")?.payload, true)
            .map_err(debug)?;
    let [bag] = corpse_view.entries.as_slice() else {
        return Err(format!(
            "expected one bag in the corpse, got {:?}",
            corpse_view.entries
        )
        .into());
    };
    assert_eq!((bag.appearance_id, bag.count.get()), (2871, 1));
    let mut views = ContainerViewState::default();
    let plan = views
        .plan(
            &mut item_view,
            ContainerViewIntent::Open {
                handle: bag.handle,
                replace_view: None,
            },
        )
        .map_err(debug)?;
    let ContainerPlan::Observe(pending) = plan else {
        return Err("the corpse bag must resolve to a durable container".into());
    };
    let observed = owner
        .observe_container(actor, Some(fence), pending.key())
        .await;
    let (outcome, reply) = views
        .apply(&mut item_view, pending, observed)
        .map_err(debug)?;
    assert_eq!(outcome, ContainerViewOutcome::Opened);
    let bag_view = decode_container_views_with_appearances(
        &reply.ok_or("nested bag reply")?.payload,
        false,
        false,
        true,
    )
    .map_err(debug)?;
    let [opened] = bag_view.views.as_slice() else {
        return Err("one bag view".into());
    };
    assert_eq!(opened.container_handle, bag.handle);
    let rows: Vec<_> = opened
        .entries
        .iter()
        .map(|item| (item.appearance_id, item.count.get(), item.sub_type))
        .collect();
    assert_eq!(rows, [(3081, 1, 5), (2874, 1, 1)]);
    Ok(())
}

async fn mint_ids(h: &Harness) -> TestResult<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT item_instance_id::text FROM game_item_mint_receipts ORDER BY item_instance_id",
    )
    .fetch_all(&h.pool)
    .await?)
}

fn nested_loot_table() -> TestResult<Vec<u8>> {
    // Reuse the vial materialization and subtype fixture, then put both native items in the bag.
    CASE.set(Some(Case::FluidSubtype));
    let bytes = table_override()?.ok_or("vial fixture")?;
    CASE.set(None);
    let mut section: serde_json::Value = serde_json::from_slice(&bytes)?;
    let table = section["tables"]
        .as_array_mut()
        .ok_or("tables")?
        .iter_mut()
        .find(|row| row["identity"]["key"] == "oteryn:loot.creature.rat")
        .ok_or("rat loot table")?;
    let vial = table["entries"][0].clone();
    let item = |id: u32| {
        serde_json::json!({
            "item": {"family":"Item", "key":format!("oteryn:item.tibia.i{id}"), "revision":"definition-r1"},
            "min_count":1, "max_count":1, "probability_ppm":1_000_000
        })
    };
    let mut amulet = item(3081);
    amulet["subtype"] = 5.into();
    let mut bag = item(2871);
    bag["children"] = serde_json::json!([amulet, vial]);
    table["algorithm"] = "NestedGroups".into();
    table["entries"] = serde_json::json!([bag]);
    Ok(serde_json::to_vec(&section)?)
}
