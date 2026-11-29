use super::boss_activity_fixtures::{exchange, issue_content_and_reset_with_runtime_pin};
use super::fixture::{Harness, debug, id, run};
use super::srx3_activity_source_fixture::prepare_player;
use super::{TestResult, reset};
use crate::content::bosses::activity_template::{PinnedActivitySourceRoom, captured_boss_levers};
use crate::foundation::{MovementLocalPosition, RuntimeScopeRefV1};
use crate::gameplay_transport::SeamRooms;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use oteryn_protocol_oteryn::{
    analyser, boss_encounter as wire, chat, item_view, presentation, world_interaction, world_map,
    world_object, world_spatial_entities, zones_nologout,
};

#[test]
fn bakragore_lever_commits_from_published_world_channel_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("bakragore-world-entry", || {
        run(async |admin| {
            reset();
            let source = PinnedActivitySourceRoom::Bakragore;
            let boss = "oteryn:creature.bakragore";
            // The exact staging tile comes from the pinned Crystal capture.
            let [x, y, z] = captured_boss_levers()
                .map_err(debug)?
                .into_iter()
                .find(|lever| lever.path.ends_with("/rotten_bakragore.lua"))
                .and_then(|lever| lever.lever_positions.first().copied())
                .ok_or("Bakragore staging tile")?;
            let (scene, world, entry_pin) =
                super::srx3_soul_war_world_fixture_fixtures::source_world_with_bundle(
                    MovementLocalPosition {
                        x,
                        y,
                        floor: i16::try_from(z)?,
                    },
                )?;
            assert_ne!(
                scene.pin.frame_binding_digest(),
                entry_pin.frame_binding_digest()
            );
            let scope = super::fixture::fence(1)?.runtime_scope;
            let active = scene.controller.active().ok_or("active source generation")?;
            let captured = active
                .qualify_activity_source_room(&scene.room, source)
                .map_err(debug)?;
            let destination = crate::gameplay_transport::activity_runtime::source_bundle::qualify(
                &captured,
                source,
                active,
                scope.world_id(),
                scope.channel_id().ok_or("World Channel")?,
            )
            .map_err(|_| "pinned Bakragore destination")?;
            let deps = scene.dependencies()?;
            let h =
                Harness::create_with_admission_seed(admin, "bakragore_world_entry", false, false)
                    .await?;
            let evidence = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
            super::house_transfer_fixtures::prepare_owned_session(&h).await?;
            issue_content_and_reset_with_runtime_pin(
                &h,
                &entry_pin,
                &scene.pin,
                world.map_revision(),
            )
            .await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let mut owner = deps.owner(&h, &authority);
            owner.evidence = &evidence.evidence;
            owner.active_generation = Some(active);
            owner.rooms = SeamRooms::new(None, Some(&scene.room));
            let mut admitted = deps.admitted;
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                BUNDLE_WORLD_OFFERED_CAPABILITIES,
                &[
                    item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
                    world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
                    chat::CAPABILITY_CHAT_V1,
                    analyser::CAPABILITY_ANALYSER_V1,
                    world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
                    world_object::CAPABILITY_ITEM_USE_V1,
                    world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
                    presentation::CAPABILITY_PRESENTATION_V1,
                    zones_nologout::CAPABILITY_ZONES_NOLOGOUT_V1,
                    wire::CAPABILITY_BOSS_ENCOUNTER_V1,
                ],
            )
            .ok_or("native boss capabilities")?;
            prepare_player(&h, &owner, &mut admitted, 250).await?;
            let states = std::sync::Arc::clone(&owner.states);
            let sequencer = std::sync::Arc::clone(&owner.revision_sequencer);
            drop(owner);
            drop(authority);
            drop(seal);

            // Import historical access only. The lever writes the actual handoff and origin.
            let mut prior = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *prior).await?;
            let imported = sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) SELECT character_id,'oteryn:quest-progress/rotten-blood/access','oteryn:quest/rotten-blood',4,character_revision FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid AND character_revision>=2")
                .bind(id(41).as_slice()).execute(&mut *prior).await?.rows_affected();
            assert_eq!(imported, 1);
            sqlx::query("INSERT INTO game_character_rotten_blood(character_id,child_flags) VALUES(encode($1,'hex')::uuid,15)")
                .bind(id(41).as_slice()).execute(&mut *prior).await?;
            prior.commit().await?;

            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let mut owner = deps.owner(&h, &authority);
            owner.states = states;
            owner.revision_sequencer = sequencer;
            owner.evidence = &evidence.evidence;
            owner.active_generation = Some(active);
            owner.rooms = SeamRooms::new(None, Some(&scene.room));
            owner
                .activity_runtimes
                .register_source_room(source, &destination)
                .map_err(|_| "register pinned Bakragore destination")?;
            owner
                .register_current_runtime()
                .await
                .map_err(|_| "register World Channel runtime")?;
            owner
                .activity_runtimes
                .remember(admitted)
                .map_err(|_| "remember World connection")?;
            let instance = super::activity_runtime_fixtures::allocate_ready_instance(&h, 213).await?;
            let (_, reply, barrier) = exchange(&owner, &mut admitted, boss, true).await?;
            let wire::BossActivityReply::Accepted { handoff, .. } = reply else {
                return Err(format!("Bakragore lever reply: {reply:?}").into());
            };
            assert!(barrier.is_some());
            assert_eq!(
                admitted.item_fence.ok_or("Instance fence")?.runtime_scope,
                instance
            );
            let RuntimeScopeRefV1::Instance { instance_id, .. } = instance else {
                return Err("Bakragore must enter an Instance".into());
            };
            let (state, activation_frame, participant_frame, map): (i16, Vec<u8>, Vec<u8>, Vec<u8>) = sqlx::query_as(
                "SELECT g.state,o.frame_digest,m.coordinate_frame_digest,o.map_digest \
                 FROM game_rotten_bak_phase_origins o JOIN game_activity_handoff_groups g USING(handoff_id) \
                 JOIN game_activity_runtime_entries e USING(handoff_id) \
                 JOIN game_activity_handoff_participants m ON m.handoff_id=g.handoff_id AND m.character_id=e.initiating_character_id \
                 WHERE g.handoff_id=encode($1,'hex')::uuid AND g.instance_id=encode($2,'hex')::uuid",
            ).bind(handoff.as_slice()).bind(instance_id.as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(state, 2);
            assert_eq!(activation_frame, entry_pin.frame_binding_digest());
            assert_eq!(participant_frame, scene.pin.frame_binding_digest());
            assert_eq!(map, scene.pin.map_revision_digest());
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}
