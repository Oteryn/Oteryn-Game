use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::w22a_loot_fixtures::{CASE, Case, table_override};
use super::{Dependencies, TestResult};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    AuthenticatedTransportRefV1, CharacterId, CharacterLease, MovementLocalPosition, WorldId,
};
use crate::gameplay_transport::connection::{
    ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority, ResumeAttempt,
};
use crate::gameplay_transport::kill_reward::{
    DrainOutcome, KillSink, TakeOutcome, record_creature_kill,
};
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};
use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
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
fn f_w22a_reconnect_with_a_queued_death_then_replay_keeps_original_loot() -> TestResult {
    const NAME: &str = "f_w22a_reconnect_with_a_queued_death_then_replay_keeps_original_loot";
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async move |admin| {
        let _calendar = test_clock::set(Schedule::default(), 0);
        let h =
            Harness::create_with_admission_seed(admin, "w22a_attack_open", false, false).await?;
        let result = exercise(&h).await;
        h.cleanup().await?;
        result?;
        println!("POSTGRES_CASE_COMPLETED {NAME}");
        Ok(())
    })
}

async fn exercise(h: &Harness) -> TestResult {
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
    let recovery = super::house_transfer_fixtures::RecoverySource::start(h).await?;
    super::house_transfer_fixtures::prepare_owned_session(h).await?;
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
    owner.evidence = &recovery.evidence;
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
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence);
    owner.admit_progression_session(&mut admitted).await;
    assert!(owner.progression_binding(session).is_some());
    owner.states.command_ingress.admit(session);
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
    drain_settlement(&owner, session).await?;
    let settled = mint_ids(h).await?;
    assert_eq!(
        settled.len(),
        4,
        "one corpse plus the three selected loot items"
    );
    let (facts, target, observed) = captured;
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
    drain_settlement(&owner, session).await?;
    assert_eq!(mint_ids(h).await?, settled);
    Ok(())
}

async fn drain_settlement(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    session: crate::foundation::GameSessionId,
) -> TestResult {
    for _ in 0..8 {
        if owner.drain_kill_rewards(session).await == DrainOutcome::Drained {
            return Ok(());
        }
        super::maintain_ready(owner.root).await?;
    }
    Err("the native death settlement stayed deferred".into())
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
