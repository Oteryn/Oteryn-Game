use super::fixture::{Harness, debug};
use super::house_transfer_fixtures::{
    RecoverySource, TRANSFER_TEST_HOUSE as HOUSE, initialize_transfer_source, prepare_owned_session,
};
use super::{Dependencies, TestResult};
use crate::content::native_gameplay::NativeGameplayInput;
use crate::content::{
    ContentActivationController, NativeEntryActivationIssuance, NativeEntryContentPin,
    NodeBootQuiescence, activate_native_entry_room_with_gameplay,
    qualify_selected_native_gameplay_room,
};
use crate::durability::consume_transform::HouseActionContext;
use crate::foundation::{ChannelContentPin, WorldId};
use sha2::{Digest, Sha256};

#[test]
fn train6_aqueduct_hydration_uses_native_owner() -> TestResult {
    // The second orientation has an unsupported phase, separate from the installed loop.
    run_case("oteryn:item.tibia.i35970", Some(35951))
}

#[test]
fn train6_aqueduct_hydration_excludes_unsupported_chain() -> TestResult {
    // The installed phase is valid in isolation, but its next phase cannot run.
    run_case("oteryn:item.tibia.i35950", None)
}

fn run_case(unsupported_phase: &'static str, expected_phase: Option<u16>) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "train6_aqueduct", true, false).await?;
        let result = exercise(&h, unsupported_phase, expected_phase).await;
        h.cleanup().await?;
        result
    })
}

fn activate(
    world: WorldId,
    unsupported_phase: &str,
) -> TestResult<(ContentActivationController, NativeEntryContentPin)> {
    let mut input = NativeGameplayInput::from_manifest(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../content/spells.manifest.json"),
    )?;
    input.source_world = None;
    let profiles = input.item_profiles.as_mut().ok_or("item profiles")?;
    let mut document: serde_json::Value = serde_json::from_slice(&profiles.bytes)?;
    let phase = document["records"]
        .as_array_mut()
        .ok_or("item profile records")?
        .iter_mut()
        .find(|record| record["production_definition"]["production_key"] == unsupported_phase)
        .ok_or("aqueduct phase profile")?;
    let stop = &mut phase["semantics"]["temporal"]["value"]["stop_duration"]["value"];
    assert_eq!(*stop, false, "the source timer runs continuously");
    *stop = true.into();
    profiles.bytes = serde_json::to_vec(&document)?;
    profiles.sha256 = Sha256::digest(&profiles.bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();

    let room = qualify_selected_native_gameplay_room(world, &input)?;
    let issuance = NativeEntryActivationIssuance {
        world_id: world,
        activation_sequence: 1,
        server_artifact_digest: room.compiled().server_digest(),
        client_artifact_digest: room.compiled().client_digest(),
        frame_binding_digest: room.frame_binding().digest(),
    };
    let mut controller = ContentActivationController::new();
    let pin = activate_native_entry_room_with_gameplay(
        &mut controller,
        &NodeBootQuiescence::before_channel_runtime(),
        world,
        &issuance,
        &input,
    )
    .map_err(debug)?;
    Ok((controller, pin))
}

async fn exercise(h: &Harness, unsupported_phase: &str, expected_phase: Option<u16>) -> TestResult {
    super::reset();
    let evidence = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let base = Dependencies::new()?;
    let world = base.admitted.world_id;
    let (controller, native_pin) = activate(world, unsupported_phase)?;
    let room = native_pin.qualified_room().clone();
    let bundle = super::house_wrap_fixtures::static_timed_decoration_bundle(
        world,
        base.admitted.channel_id,
    )?;
    let cells = bundle
        .movement_cells(room.movement_cells())
        .map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        world,
        1,
        cells.scope().generation_digest,
        native_pin.identity().client_artifact_digest(),
        native_pin.frame_binding().digest(),
        [4; 32],
        (32309, 32805, 7),
    );
    super::tutorial_vitals_fixture::publish_native_activation(h, &native_pin).await?;
    let deps = Dependencies::with_content(pin, room, base.spells)?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = controller.active();
    owner.movement_cells = (&cells).into();
    owner.evidence = &evidence.evidence;
    let source =
        initialize_transfer_source(h, &owner, &deps, cells.scope().generation_digest).await?;

    let mut enter = vec![8, 1, 18, u8::try_from(HOUSE.len())?];
    enter.extend_from_slice(HOUSE.as_bytes());
    let (destination, _) = owner
        .transfer_house(source, 1, &enter)
        .await
        .ok_or("House transfer")?;
    let admitted = destination.ok_or("House admission")?;
    let fence = admitted.item_fence.ok_or("House fence")?;
    let actor = admitted.runtime_actor.ok_or("House actor")?;
    let context = {
        let runtime = owner.runtime.lock().await;
        HouseActionContext::from_native_owner(&runtime, actor, admitted.game_session_id, fence)
            .map_err(debug)?
    };
    let digest = owner
        .bundle_map()
        .ok_or("House map")?
        .overlay
        .base()
        .digest();
    let position = crate::map::overlay::TilePos {
        x: 32310,
        y: 32804,
        floor: -7,
    };
    let placement = crate::map::view::placement_key(position, 1).ok_or("aqueduct placement")?;

    // Seed historical reset and map facts. Runtime hydration still uses the fenced store.
    let world = world.as_bytes().as_slice();
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month)
         VALUES(encode($1,'hex')::uuid,0,$2,'static-fixture',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,statement_timestamp()-interval '205 seconds',to_char(((statement_timestamp()-interval '205 seconds') AT TIME ZONE 'Europe/Berlin')-interval '6 hours','YYYY-MM'))
         ON CONFLICT(world_id,reset_epoch) DO UPDATE SET target_digest=EXCLUDED.target_digest,activated_at=EXCLUDED.activated_at,reset_month=EXCLUDED.reset_month",
    )
    .bind(world)
    .bind(digest.as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,0) ON CONFLICT(world_id) DO UPDATE SET reset_epoch=0")
        .bind(world).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_house_tiles VALUES(encode($1,'hex')::uuid,$2,$3) ON CONFLICT DO NOTHING",
    )
    .bind(world)
    .bind(HOUSE)
    .bind(
        [
            i32::from(position.x),
            i32::from(position.y),
            -i32::from(position.floor),
        ]
        .into_iter()
        .flat_map(i32::to_be_bytes)
        .collect::<Vec<_>>(),
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    let changes = owner
        .house_base_decoration_facts(&context, digest)
        .await
        .ok_or("scoped House decoration projection")?;
    let projected: Vec<_> = changes
        .iter()
        .map(|entry| (entry.placement_key, entry.appearance_id, entry.revision))
        .collect();
    let expected: Vec<_> = expected_phase
        .into_iter()
        .map(|phase| (placement, phase, 1))
        .collect();
    assert_eq!(projected, expected);
    eprintln!("TRAIN6_AQUEDUCT_POSTGRES_COMPLETED unsupported_phase={unsupported_phase}");
    Ok(())
}
