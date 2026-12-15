//! The Primal source lobby holds the lever cells and exit of the template it
//! admits (Crystal `the_primal_manace.lua`, captured at 201189f8). No routed
//! PostgreSQL is needed: the case reads the pinned World and native content only.
use super::TestResult;
use super::fixture::debug;
use super::srx3_activity_source_fixture::SourceScene;
use crate::content::NativeEntryStart;
use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
use crate::foundation::MovementLocalPosition;

#[test]
fn primal_source_lobby_requires_the_template_lever_cells_and_exit() -> TestResult {
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "Primal lobby scenario panicked")??;
    Ok(())
}

fn scenario() -> TestResult {
    let primal = SourceScene::new(
        PinnedActivitySourceRoom::Primal,
        MovementLocalPosition {
            x: 33548,
            y: 32752,
            floor: 14,
        },
    )?;
    let template = primal
        .controller
        .active()
        .ok_or("Primal generation")?
        .qualify_primal_activity_template(&primal.room, "content-1")
        .map_err(debug)?;
    let spite = SourceScene::new(
        PinnedActivitySourceRoom::GoshnarsSpite,
        MovementLocalPosition {
            x: 33774,
            y: 31634,
            floor: 14,
        },
    )?;
    let foreign = spite
        .controller
        .active()
        .ok_or("Spite generation")?
        .qualify_soul_war_activity_template(
            &spite.room,
            "content-1",
            PinnedActivitySourceRoom::GoshnarsSpite,
        )
        .map_err(debug)?;
    let world = super::fixture::fence(1)?.runtime_scope.world_id();
    let (controller, baseline) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let active = controller.active().ok_or("active World generation")?;
    let native = active.native_gameplay().ok_or("native World generation")?;
    let start = NativeEntryStart {
        x: 33548,
        y: 32752,
        floor: 14,
    };
    let boot = boot_cropped_world(native, start, world)?;
    let room = baseline.qualified_room();
    let cells = boot.movement_cells(room.movement_cells()).map_err(debug)?;
    let lobby = room
        .bundle_view(
            cells,
            boot.frame_binding_digest(world),
            boot.map_revision_digest(),
            start,
        )
        .ok_or("actual cropped World room")?;
    assert!(
        active.qualifies_primal_source_lobby(&lobby, &template),
        "the pinned World lobby holds every Primal lever cell and the exit"
    );
    assert!(
        !active.qualifies_primal_source_lobby(&lobby, &foreign),
        "a template whose lever cells and exit the lobby does not hold is refused"
    );
    Ok(())
}

/// The regions holding the Primal lever row (131, 127) and its exit (130, 128).
fn boot_cropped_world(
    native: &crate::content::native_gameplay::NativeGameplayState,
    start: NativeEntryStart,
    world: crate::foundation::WorldId,
) -> TestResult<crate::map::boot::BundleWorld> {
    use oteryn_world_bundle_compiler::{bundle, compile, project, source};
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let identity = serde_json::from_slice::<bundle::Identity>(&std::fs::read(
        root.join("content/world/pins/oteryn.identity.json"),
    )?)?;
    let project = source::project_regions(&root, &[(131, 127), (130, 128)])?;
    let (registry, palette) = source::registry(&root, &project)?;
    let compiled = compile::compile(
        &compile::Input {
            regions: &project.regions,
            palette: &palette,
            identity: identity.clone(),
            world: source::world_extent(&root)?,
            build_class: bundle::BuildClass::NonProduction,
            draft_areas: project::draft_areas(&project.index)?,
            families: &project.families,
        },
        &registry,
    )?;
    crate::map::boot::boot(
        &compiled.bytes,
        &crate::map::boot::BootPins {
            bundle: crate::map::BundlePins {
                digest: compiled.digest,
                production: false,
                project_format_version: identity.project_format_version,
                world_schema_version: identity.world_schema_version,
                content_revision: identity.content_revision,
            },
            map_revision: format!("sha256:{}", oteryn_world_bundle::npc::hex(&compiled.digest)),
            start: crate::map::overlay::TilePos {
                x: u16::try_from(start.x)?,
                y: u16::try_from(start.y)?,
                floor: -i8::try_from(start.floor)?,
            },
        },
        world,
        super::fixture::fence(1)?
            .runtime_scope
            .channel_id()
            .ok_or("World Channel")?,
        |key| crate::map::boot::native_item_definition(Some(native), key),
    )
    .map_err(debug)
}
