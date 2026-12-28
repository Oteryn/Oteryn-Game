//! The step of a wandering NPC reaches an observer with its own motion.
use super::*;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;

#[test]
fn a_wandering_npc_step_publishes_a_new_motion_revision_and_its_duration_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| motion_scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "NPC motion PostgreSQL thread panicked")??;
    Ok(())
}

fn motion_scenario() -> TestResult {
    run(async |admin| {
        let key = "oteryn:npc.norf";
        let h = Harness::create_with_admission_seed(admin, "npc_step_motion", false, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = activated_with_loot_tables(world, None);
        let active = controller.active().ok_or("active content")?;
        let bundle = world_fixture(world)?;
        let base_room = pin.qualified_room().clone();
        let cells = bundle
            .movement_cells(base_room.movement_cells())
            .map_err(debug)?;
        let room = base_room
            .bundle_view(
                cells,
                bundle.frame_binding_digest(world),
                bundle.map_revision_digest(),
                NativeEntryStart {
                    x: 9,
                    y: 10,
                    floor: 7,
                },
            )
            .ok_or("qualified bundle room")?;
        let deps = Dependencies::with_content(
            ChannelContentPin::from_activation(
                world,
                pin.activation_sequence(),
                pin.identity().server_artifact_digest(),
                pin.identity().client_artifact_digest(),
                bundle.frame_binding_digest(world),
                bundle.map_revision_digest(),
                (9, 10, 7),
            ),
            base_room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        owner.movement_cells = room.movement_cells().into();
        owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&room));
        deps.initialize(&owner).await;
        let catalogue = NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            npc_catalogue_preproduction_limits(),
        )
        .map_err(debug)?;
        let model = catalogue.service_model_for_project().map_err(debug)?;
        let mut talk = NpcTalkBook::from_model(&model);
        talk.bind_source_voices(&catalogue, &model, |text| {
            crate::chat::ChatText::parse(text)
                .ok()
                .map(|text| text.as_str().to_owned())
        })
        .map_err(debug)?;
        assert!(talk.get(key).is_some(), "native customer conversation");
        let walks = talk.source_walks().ok_or("source walk book")?;
        assert!(walks.profile(key).is_some());
        assert!(walks.terrain_qualified(key), "source height binding");
        owner.states.chat.install_npc_talk(Arc::new(talk));
        let actor = {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            runtime
                .place_npcs(
                    &NpcPlacementTable {
                        npcs: vec![NpcPlacements {
                            key: key.into(),
                            placements: vec![NpcPlacement {
                                x: 10,
                                y: 10,
                                floor: -7,
                                direction: MovementFacing::South,
                            }],
                        }],
                    },
                    |_| true,
                    true,
                )
                .map_err(debug)?
                .actors[0]
        };
        assert!(owner.ensure_source_map_initialized().await);
        let mut cycle = {
            let runtime = deps.runtime.lock().await;
            NpcVoiceCycle::new(&runtime, owner.states.chat.npc_talk().ok_or("talk book")?)
        };
        let seen = async || -> TestResult<_> {
            let view = owner
                .observe_projected_entities(deps.actor, SelectedCapabilities::NONE)
                .await
                .map_err(debug)?;
            let npc = view
                .entities
                .iter()
                .find(|entry| entry.identity == actor.placement_identity())
                .ok_or("the NPC is not visible")?;
            let motion = npc.motion.ok_or("the NPC has no motion")?;
            Ok((
                (npc.position.x, npc.position.y, npc.position.floor),
                motion.translation_revision,
                motion.step_duration_ms,
            ))
        };
        let mut before = seen().await?;
        assert_eq!(before.0, (10, 10, 7));
        let mut steps = 0;
        for tick in 0..60_u64 {
            owner.emit_npc_voices(&mut cycle, tick * 1_000_000).await;
            let after = seen().await?;
            if after.0 == before.0 {
                assert_eq!(after, before, "tick {tick}: a still NPC keeps its motion");
            } else {
                assert!(
                    after.1 > before.1,
                    "tick {tick}: the step kept its revision"
                );
                assert!(after.2 > 0, "tick {tick}: the step has no duration");
                steps += 1;
            }
            before = after;
        }
        assert!(steps >= 2, "the NPC took {steps} steps in a minute");
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
