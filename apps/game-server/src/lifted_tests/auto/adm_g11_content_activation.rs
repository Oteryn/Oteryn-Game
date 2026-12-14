//! The native content issuer feeds the same Channel boot and movement inputs as serve.
use crate::bestiary_postgres_harness::{self as fixture, Harness, TestResult};
use crate::content::native_gameplay::{NativeGameplayInput, PinnedGameplayBytes};
use crate::content::static_cell_engine::StaticCellEngineError;
use crate::content::{
    CollisionClass, ContentActivationController, LogicalCell, NativeEntryActivationIssuance,
    NativeEntryMovementCells, NodeBootQuiescence, QualifiedNativeEntryRoom,
    activate_native_entry_room, activate_native_entry_room_with_gameplay,
};
use crate::durability::content_activation::ContentActivationRequest;
use crate::foundation::{ChannelId, WorldId};
use crate::node::operator_files::hex;
use crate::node::serve::activate_content_with_gameplay_input;
use sha2::{Digest, Sha256};
use std::path::Path;

#[test]
fn staged_content_needs_matching_issuance_before_movement_can_use_its_map() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> { exercise_staged_activation().map_err(fixture::debug) })?
        .join()
        .map_err(|_| "ADM-G11 staged content thread failed")?
        .map_err(Into::into)
}

fn exercise_staged_activation() -> TestResult {
    let world = WorldId::decode(&fixture::id(fixture::WORLD)).map_err(fixture::debug)?;
    let original = crate::content::qualify_native_entry_room(world).map_err(fixture::debug)?;
    let gameplay = staged_gameplay()?;
    let updated = crate::content::qualify_selected_native_gameplay_room(world, &gameplay)
        .map_err(fixture::debug)?;
    let issue = |room: &QualifiedNativeEntryRoom, sequence| NativeEntryActivationIssuance {
        world_id: world,
        activation_sequence: sequence,
        server_artifact_digest: room.compiled().server_digest(),
        client_artifact_digest: room.compiled().client_digest(),
        frame_binding_digest: room.frame_binding().digest(),
    };
    let quiescence = NodeBootQuiescence::before_channel_runtime();

    let cell = entry_cell(&updated);
    let (_, original_cells, _, _) = activate_native_entry_room(
        &mut ContentActivationController::new(),
        &quiescence,
        world,
        &issue(&original, 1),
    )
    .map_err(fixture::debug)?
    .into_channel_parts();
    assert_eq!(
        collision(&original_cells, cell),
        Err(StaticCellEngineError::Absent)
    );
    let mut controller = ContentActivationController::new();
    let denied = activate_native_entry_room_with_gameplay(
        &mut controller,
        &quiescence,
        world,
        &issue(&original, 1),
        &gameplay,
    );
    assert!(matches!(
        denied,
        Err(crate::content::NativeEntryActivationError::DigestMismatch)
    ));
    assert!(!controller.is_ready());
    let activated = activate_native_entry_room_with_gameplay(
        &mut controller,
        &quiescence,
        world,
        &issue(&updated, 2),
        &gameplay,
    )
    .map_err(fixture::debug)?;
    let (pin, cells, _, _) = activated.into_channel_parts();
    assert_eq!(pin.activation_sequence(), 2);
    assert_eq!(collision(&cells, cell), Ok(CollisionClass::Walkable));
    Ok(())
}

#[test]
fn durable_content_issuance_changes_the_next_channel_boot_movement_cells() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            fixture::runtime()
                .map_err(fixture::debug)?
                .block_on(async {
                    let h = Harness::create(admin, "adm_g11_content", false).await?;
                    let result = exercise(&h).await;
                    let cleanup = h.cleanup().await;
                    result?;
                    cleanup
                })
                .map_err(fixture::debug)
        })?
        .join()
        .map_err(|_| "ADM-G11 content activation thread failed")?
        .map_err(Into::into)
}

async fn exercise(h: &Harness) -> TestResult {
    let world = WorldId::decode(&fixture::id(fixture::WORLD)).map_err(fixture::debug)?;
    let primary = ChannelId::decode(&fixture::id(fixture::CHANNEL)).map_err(fixture::debug)?;
    let other = ChannelId::decode(&fixture::id(44)).map_err(fixture::debug)?;
    for channel in [primary, other] {
        sqlx::query(
            "INSERT INTO game_control_scope_grants (control_role, world_id, channel_id, operation)
             VALUES(session_user, encode($1, 'hex')::uuid, encode($2, 'hex')::uuid, 4)",
        )
        .bind(world.as_bytes().as_slice())
        .bind(channel.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
    }

    let original = crate::content::qualify_native_entry_room(world).map_err(fixture::debug)?;
    for channel in [primary, other] {
        issue(h, world, channel, &original, 1, None).await?;
    }
    let (_, booted) = activate_content_with_gameplay_input(&h.root, world, primary, || Ok(None))
        .await
        .map_err(fixture::debug)?;
    let (original_pin, original_cells, _, _) = booted.into_channel_parts();
    assert_eq!(original_pin.activation_sequence(), 1);

    let gameplay = staged_gameplay()?;
    let updated = crate::content::qualify_selected_native_gameplay_room(world, &gameplay)
        .map_err(fixture::debug)?;
    let cell = entry_cell(&updated);
    assert_eq!(
        collision(&original_cells, cell),
        Err(StaticCellEngineError::Absent)
    );
    assert!(matches!(
        activate_content_with_gameplay_input(&h.root, world, primary, || Ok(Some(
            gameplay.clone()
        )))
        .await,
        Err(crate::node::serve::BootError::ContentActivation(
            "digest" | "frame binding"
        ))
    ));

    issue(h, world, primary, &updated, 2, Some(1)).await?;
    let (_, activated) =
        activate_content_with_gameplay_input(&h.root, world, primary, || Ok(Some(gameplay)))
            .await
            .map_err(fixture::debug)?;
    let (_, sibling) = activate_content_with_gameplay_input(&h.root, world, other, || Ok(None))
        .await
        .map_err(fixture::debug)?;

    let (updated_pin, updated_cells, _, _) = activated.into_channel_parts();
    let (sibling_pin, sibling_cells, _, _) = sibling.into_channel_parts();
    assert_eq!(updated_pin.activation_sequence(), 2);
    assert_eq!(
        collision(&updated_cells, cell),
        Ok(CollisionClass::Walkable)
    );
    assert_eq!(
        collision(&original_cells, cell),
        Err(StaticCellEngineError::Absent)
    );
    assert_eq!(sibling_pin.activation_sequence(), 1);
    assert_eq!(
        collision(&sibling_cells, cell),
        Err(StaticCellEngineError::Absent)
    );
    eprintln!("POSTGRES_CASE_COMPLETED ADM-G11 native issuance changes Channel movement cells");
    Ok(())
}

fn staged_gameplay() -> TestResult<NativeGameplayInput> {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut gameplay =
        NativeGameplayInput::from_manifest(&repo.join("content/spells.manifest.json"))?;
    let bytes =
        std::fs::read(repo.join("tools/content-schema/native-gameplay/canary-thalom-world.json"))?;
    gameplay.source_world = Some(PinnedGameplayBytes {
        sha256: hex(&Sha256::digest(&bytes)),
        bytes,
    });
    Ok(gameplay)
}

fn entry_cell(room: &QualifiedNativeEntryRoom) -> LogicalCell {
    let start = room.entry_start();
    LogicalCell {
        x: start.x,
        y: start.y,
        z: i32::from(start.floor),
    }
}

fn collision(
    movement: &NativeEntryMovementCells,
    cell: LogicalCell,
) -> Result<CollisionClass, StaticCellEngineError> {
    movement.index().lookup(movement.scope(), cell)
}

async fn issue(
    h: &Harness,
    world: WorldId,
    channel: ChannelId,
    room: &QualifiedNativeEntryRoom,
    sequence: u64,
    previous: Option<u64>,
) -> TestResult {
    assert!(
        h.root
            .record_content_activation(&ContentActivationRequest {
                world_id: world,
                channel_id: channel,
                activation_sequence: sequence,
                previous_sequence: previous,
                server_artifact_digest: room.compiled().server_digest(),
                client_artifact_digest: room.compiled().client_digest(),
                frame_binding_digest: room.frame_binding().digest(),
            })
            .await
            .map_err(fixture::debug)?
    );
    Ok(())
}
