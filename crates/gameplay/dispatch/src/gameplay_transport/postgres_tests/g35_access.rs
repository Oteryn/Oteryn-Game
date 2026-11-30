//! A level-prepared character exercises the same three lever commands as G35.
use super::fixture::{Harness, debug, id, run};
use super::srx3_activity_source_fixture::{SourceScene, prepare_player};
use super::{TestResult, boss_encounter_fixtures, reset};
use crate::content::NativeEntryStart;
use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use oteryn_protocol_oteryn::{CommandStatus, boss_encounter as wire};

#[test]
fn g35_level_500_levers_report_missing_quest_access_and_primal_capacity() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("g35-access", || {
        run(async |admin| {
            reset();
            let scene = primal_lobby_scene()?;
            let deps = scene.dependencies()?;
            let h = Harness::create_with_admission_seed(admin, "g35_access", false, false).await?;
            let evidence = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
            super::house_transfer_fixtures::prepare_owned_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let active = scene.controller.active().ok_or("active World generation")?;
            let channel = super::fixture::fence(1)?
                .runtime_scope
                .channel_id()
                .ok_or("World Channel")?;
            let mut source_rooms = Vec::new();
            for source in [
                PinnedActivitySourceRoom::GoshnarsCruelty,
                PinnedActivitySourceRoom::Ichgahal,
                PinnedActivitySourceRoom::Primal,
            ] {
                let room = active
                    .qualify_activity_source_room(&scene.room, source)
                    .map_err(debug)?;
                let room = crate::gameplay_transport::activity_runtime::source_bundle::qualify(
                    &room,
                    source,
                    active,
                    scene.pin.world_id(),
                    channel,
                )
                .map_err(|_| "pinned boss source room")?;
                source_rooms.push((source, room));
            }
            let mut owner = deps.owner(&h, &authority);
            owner.evidence = &evidence.evidence;
            owner.active_generation = Some(active);
            owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&scene.room));
            for (source, room) in &source_rooms {
                owner
                    .activity_runtimes
                    .register_source_room(*source, room)
                    .map_err(|_| "register pinned boss room")?;
            }
            super::boss_activity_fixtures::issue_content_and_reset(&h, &scene.pin).await?;
            let mut admitted = deps.admitted;
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                BUNDLE_WORLD_OFFERED_CAPABILITIES,
                &[
                    4,
                    6,
                    7,
                    10,
                    11,
                    15,
                    18,
                    23,
                    92,
                    wire::CAPABILITY_BOSS_ENCOUNTER_V1,
                ],
            )
            .ok_or("native boss capability")?;
            prepare_player(&h, &owner, &mut admitted, 500).await?;
            let level: i64 = sqlx::query_scalar(
                "SELECT level FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid",
            ).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(level, 500);

            let mut refusals = Vec::new();
            for key in [
                "oteryn:creature.goshnar_s_cruelty",
                "oteryn:creature.ichgahal",
                "oteryn:creature.the_primal_menace",
            ] {
                let id = admitted.continuity.next_command_id;
                let (status, payload) = boss_encounter_fixtures::exchange_kind(
                    &owner,
                    &mut admitted,
                    id,
                    wire::COMMAND_TYPE_BOSS_LEVER,
                    &wire::encode_boss_key(key).map_err(debug)?,
                )
                .await?;
                assert_eq!(status, CommandStatus::Rejected, "{key}");
                let reply = wire::decode_boss_activity_reply(&payload).map_err(debug)?;
                eprintln!("{key}: {reply:?}");
                refusals.push(reply);
            }
            assert_eq!(
                refusals,
                [
                    wire::BossActivityReply::Refused(wire::BossActivityRefusal::QuestAccess),
                    wire::BossActivityReply::Refused(wire::BossActivityRefusal::QuestAccess),
                    wire::BossActivityReply::Refused(wire::BossActivityRefusal::NoCapacity),
                ]
            );

            // Contend the real quest read after the command has proved live session authority.
            let mut blocked_read = h.pool.begin().await?;
            sqlx::query("LOCK TABLE game_character_soul_war IN ACCESS EXCLUSIVE MODE")
                .execute(&mut *blocked_read)
                .await?;
            let id = admitted.continuity.next_command_id;
            let (status, payload) = boss_encounter_fixtures::exchange_kind(
                &owner,
                &mut admitted,
                id,
                wire::COMMAND_TYPE_BOSS_LEVER,
                &wire::encode_boss_key("oteryn:creature.goshnar_s_cruelty").map_err(debug)?,
            )
            .await?;
            blocked_read.rollback().await?;
            assert_eq!(status, CommandStatus::Rejected);
            assert_eq!(
                wire::decode_boss_activity_reply(&payload),
                Ok(wire::BossActivityReply::Refused(wire::BossActivityRefusal::Retryable))
            );
            let handoffs: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_activity_handoff_groups")
                    .fetch_one(&h.pool)
                    .await?;
            assert_eq!(handoffs, 0);
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}

/// The lane boots a crop of the pinned world. Keep its actual Primal lobby
/// and return cells and use the independently qualified private boss room.
fn primal_lobby_scene() -> TestResult<SourceScene> {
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
    let room = room
        .bundle_view(
            cells,
            boot.frame_binding_digest(world),
            boot.map_revision_digest(),
            start,
        )
        .ok_or("actual cropped World room")?;
    let pin = ChannelContentPin::from_activation(
        world,
        active.activation_sequence(),
        active.identity().server_artifact_digest(),
        active.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    Ok(SourceScene {
        controller,
        room,
        pin,
    })
}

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
    Ok(crate::map::boot::boot(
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
    .map_err(debug)?)
}
