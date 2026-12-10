//! Framed APPLY of earned cosmetics, including a lost reply and fresh projections.
use super::appearance_change_postgres_fixtures::observer_visibility_tests;
use super::death_ml_loss_composed_fixtures::production_generation_with_pin;
use super::fixture::{Harness, debug, id};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::quest_world_callbacks_fixtures::{boxed_quest_connection, wire};
use super::{Dependencies, TestResult, revision};
use crate::foundation::{
    AuthenticatedTransportRefV1, CharacterId, CharacterLease, GameSessionId, WorldId,
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::character_gameplay_fence;
use crate::gameplay_transport::connection::appearance_change::RegressionAppearanceWire;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
    ResumeAttempt, UseCommand,
};
use crate::gameplay_transport::world_spatial::CAPABILITY_WORLD_SPATIAL_ENTITIES;
use oteryn_protocol_oteryn::world_spatial::CAPABILITY_PACED_MOVEMENT_V1;
use oteryn_protocol_oteryn::{
    ClientCommandValue, actor_motion,
    appearance::{self, Change, ChangeResult, Selection},
    encode_client_command,
};
use tokio::io::AsyncWriteExt;

const OUTFIT: &str = "oteryn:outfit.yalaharian";
const MOUNT: &str = "oteryn:content.mount.war_bear";
const QUEST: &str = "crystal-9f5a72c-quest-rewards-v1";

#[test]
fn earned_outfit_addon_and_mount_survive_lost_apply_reply_and_relog() -> TestResult {
    const NAME: &str = "earned_outfit_addon_and_mount_survive_lost_apply_reply_and_relog";
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_async(async |admin| {
        let mut harness = Harness::create_appearance(admin, "s06_earned_apply").await?;
        let evidence = RecoverySource::start(&harness).await?;
        prepare_owned_session(&harness).await?;
        harness.seed_appearance_observer().await?;
        observer_visibility_tests::admit(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let (controller, pin) =
            production_generation_with_pin(WorldId::decode(&id(42)).map_err(debug)?, "content-1")?;
        super::tutorial_vitals_fixture::publish_native_activation(&harness, &pin).await?;
        record_prior_grant(
            &harness,
            "oteryn:outfit.yalaharian/quest-grant/0",
            QUEST,
            "quest",
        )
        .await?;
        record_prior_grant(
            &harness,
            "oteryn:outfit.yalaharian/quest-grant/1",
            QUEST,
            "quest",
        )
        .await?;
        record_prior_grant(
            &harness,
            "oteryn:taming.war_bear",
            "mount-taming-v1",
            "mount_taming",
        )
        .await?;
        let room = pin.qualified_room().clone();
        let (channel_pin, _, _, _) = pin.into_channel_parts();
        let deps = Dependencies::with_content(
            channel_pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = controller.active();
        owner.evidence = &evidence.evidence;
        let observer = observer_visibility_tests::initialize(&deps, &owner).await?;
        {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(
                    deps.actor,
                    deps.admitted.game_session_id,
                    CharacterLease::new(CharacterId::decode(&id(41)).map_err(debug)?, 2)
                        .map_err(debug)?,
                )
                .map_err(debug)?;
        }
        deps.initialize(&owner).await;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let fence = character_gameplay_fence::current(&owner, admitted.game_session_id, false)
            .await
            .ok_or("current gameplay fence")?;
        admitted.item_fence = Some(fence.item_fence());
        let offers = crate::gameplay_transport::appearance_change::offer::offered(
            owner.offered_capabilities(),
            owner.appearance_available(),
        );
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            &offers,
            &[
                CAPABILITY_WORLD_SPATIAL_ENTITIES,
                CAPABILITY_PACED_MOVEMENT_V1,
                appearance::CAPABILITY_APPEARANCE_V1,
                actor_motion::CAPABILITY_ACTOR_MOTION_V1,
            ],
        )
        .ok_or("appearance capabilities")?;
        let entity = appearance::EntityRef {
            identity: deps.actor.placement_identity(),
            generation: deps.actor.actor_local_generation(),
        };
        let initial = owner
            .appearance_observation(deps.actor, admitted.game_session_id, vec![entity])
            .await
            .ok_or("catalogue before applying earned selection")?
            .catalogue;
        let option = initial
            .outfits
            .iter()
            .find(|option| option.key == OUTFIT)
            .ok_or("earned outfit")?;
        assert_eq!(option.permitted_addons, 1);
        assert!(initial.mounts.iter().any(|key| key == MOUNT));
        let change = Change {
            context: initial.context,
            expected_root_revision: initial.root_revision,
            prior: initial.selected,
            selection: Selection {
                outfit_key: OUTFIT.into(),
                colours: [12, 20, 34, 132],
                addons: 1,
                mount_key: Some(MOUNT.into()),
            },
            content_revision: "content-1".into(),
        };
        let payload = change.encode().map_err(debug)?;
        let command = admitted.continuity.next_command_id;
        let last_applied = admitted.continuity.server_sequence;
        let frame = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id: command,
                command_type: appearance::COMMAND_TYPE_APPEARANCE_CHANGE,
                payload: &payload,
            },
        )
        .map_err(debug)?;
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        client.write_u32(u32::try_from(frame.len())?).await?;
        client.write_all(&frame).await?;
        client.shutdown().await?;
        let ConnectionEnd::AdmittedThenDisconnected(lost) =
            boxed_quest_connection(&mut server, admitted, &owner).await
        else {
            return Err("first application did not commit before disconnect".into());
        };
        // The transport has ended and the client never consumes its reply.
        drop(client);
        drop(server);
        let committed = change.expected_root_revision + 1;
        assert_eq!(lost.continuity.next_command_id, command + 1);
        assert_eq!(revision(&harness).await?, committed);
        assert_eq!(
            owner
                .lose_control(lost, std::time::Duration::ZERO, None)
                .await,
            ControlLossResult::Recorded
        );
        record_prior_grant(
            &harness,
            "oteryn:outfit.yalaharian/quest-grant/2",
            QUEST,
            "quest",
        )
        .await?;
        let token = RecoverySource::token(71)?;
        let mut resumed = owner
            .resume(ResumeAttempt {
                game_session_id: lost.game_session_id,
                recovery_material: token.as_bytes(),
                transport: AuthenticatedTransportRefV1::decode(&[71; 16]).map_err(debug)?,
                last_applied_server_sequence: last_applied,
                supported_capabilities: lost.continuity.selected_capabilities.as_slice(),
            })
            .await
            .map_err(debug)?;
        assert_eq!(
            resumed.continuity.connection_generation,
            lost.continuity.connection_generation + 1
        );
        let reply = wire(
            &owner,
            &mut resumed,
            command,
            appearance::COMMAND_TYPE_APPEARANCE_CHANGE,
            payload,
        )
        .await?;
        assert_eq!(
            ChangeResult::decode(&reply).map_err(debug)?,
            ChangeResult::Committed(committed)
        );
        assert_eq!(revision(&harness).await?, committed);
        let receipts: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_character_appearance_receipts")
                .fetch_one(&harness.pool)
                .await?;
        assert_eq!(receipts, 1);
        let current = character_gameplay_fence::current(&owner, resumed.game_session_id, false)
            .await
            .ok_or("successor fence")?;
        let successor = Change {
            expected_root_revision: committed,
            prior: Some(appearance::Selected {
                selection: change.selection.clone(),
                revision: committed,
                provenance: change.content_revision.clone(),
            }),
            selection: Selection {
                addons: 3,
                ..change.selection.clone()
            },
            ..change.clone()
        };
        let stale = owner
            .appearance_change(
                deps.actor,
                UseCommand {
                    game_session_id: lost.game_session_id,
                    command_id: resumed.continuity.next_command_id,
                    item_fence: lost.item_fence,
                },
                successor,
            )
            .await;
        assert_eq!(stale, Some(ChangeResult::Rejected));
        assert_eq!(revision(&harness).await?, committed);
        let channel_states = owner.states.clone();
        drop(owner);
        drop(authority);
        drop(seal);
        harness.restart_appearance_root().await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = controller.active();
        owner.states = channel_states;
        let retained = owner
            .root
            .read_current_character_appearance(owner.character, owner.holder, current)
            .await
            .map_err(debug)?
            .ok_or("reloaded select")?;
        assert_eq!(retained.committed_character_revision.get(), committed);
        assert_eq!(retained.selection.outfit_key, OUTFIT);
        assert_eq!(retained.selection.colours, change.selection.colours);
        assert_eq!(retained.selection.addons, 1);
        assert_eq!(retained.selection.mount_key.as_deref(), Some(MOUNT));
        let own = owner
            .appearance_observation(deps.actor, resumed.game_session_id, vec![entity])
            .await
            .ok_or("reloaded catalogue")?
            .catalogue;
        assert_eq!(
            own.selected.ok_or("reloaded selection")?.selection,
            change.selection
        );
        assert_eq!(
            own.outfits
                .iter()
                .find(|entry| entry.key == OUTFIT)
                .ok_or("reloaded outfit")?
                .permitted_addons,
            3
        );
        // https://tibia.fandom.com/wiki/Mounts documents a bonus of 10 speed levels.
        let command = resumed.continuity.next_command_id;
        let reply = wire(
            &owner,
            &mut resumed,
            command,
            actor_motion::COMMAND_TYPE_MOUNT,
            actor_motion::encode_mount(true),
        )
        .await?;
        assert!(reply.is_empty());
        let (_, _, mount_look, speed_bonus) = deps
            .runtime
            .lock()
            .await
            .actor_motion(deps.actor)
            .ok_or("riding after reload")?;
        assert_eq!((mount_look, speed_bonus), (370, 10));
        let observer_session = GameSessionId::decode(&id(110)).map_err(debug)?;
        for view in [
            resumed,
            AdmittedSession {
                runtime_actor: Some(observer),
                game_session_id: observer_session,
                ..resumed
            },
        ] {
            let (_, _, bindings) = RegressionAppearanceWire::initial(&owner, view)
                .await
                .ok_or("self or observer frame")?;
            use crate::gameplay_transport::world_spatial::{
                SessionVisibility, encode_visibility_snapshot,
            };
            use oteryn_protocol_oteryn::world_spatial_entities::{
                EntityFields, decode_world_spatial_entities_snapshot_with_fields,
            };
            let selected = view.continuity.selected_capabilities;
            assert!(selected.contains(actor_motion::CAPABILITY_ACTOR_MOTION_V1));
            let channel = owner
                .observe_projected_entities(view.runtime_actor.ok_or("view actor")?, selected)
                .await
                .map_err(debug)?;
            let snapshot = SessionVisibility::default()
                .with_motion(true)
                .snapshot(&channel, &mut |_| Ok(()))
                .map_err(debug)?;
            let (_, bytes) =
                encode_visibility_snapshot(selected.as_slice(), &snapshot).map_err(debug)?;
            let (decoded, _) = decode_world_spatial_entities_snapshot_with_fields(
                &bytes,
                EntityFields::selected(selected.as_slice()),
            )
            .map_err(debug)?;
            let motion = decoded
                .entities
                .iter()
                .find(|entry| entry.entity == entity)
                .and_then(|entry| entry.motion)
                .ok_or("mount look from visibility")?;
            assert_eq!(motion.mount_look_type, 370);
            let binding = bindings
                .iter()
                .find(|entry| entry.entity == entity)
                .ok_or("selected entity")?;
            assert_eq!(binding.selection_revision, Some(committed));
            assert_eq!(
                binding.look,
                appearance::Look::Outfit {
                    look_type: 325,
                    colours: change.selection.colours,
                    addons: 1,
                }
            );
        }
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await?;
        eprintln!("POSTGRES_CASE_COMPLETED {NAME}");
        Ok(())
    })
}

async fn record_prior_grant(h: &Harness, key: &str, provenance: &str, kind: &str) -> TestResult {
    let occurrence = crate::operator_files::uuid_v7().map_err(debug)?;
    let mut tx = h.pool.begin().await?;
    if kind == "mount_taming" {
        // This fixture starts with an already-earned mount. The taming trigger
        // requires the original burn, attempt and grant to share a transaction.
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("WITH event AS (
        INSERT INTO game_account_appearance_unlock_receipts
        (grant_occurrence_id,account_id,unlock_key,content_revision,granting_character_id,source_kind,source_event_id)
        SELECT encode($1,'hex')::uuid,account_id,$2,$3,character_id,$4,$1
        FROM game_character_roots WHERE character_id=encode($5,'hex')::uuid
        RETURNING grant_occurrence_id,account_id,unlock_key
    )
    INSERT INTO game_account_appearance_unlocks(account_id,unlock_key,grant_occurrence_id)
    SELECT account_id,unlock_key,grant_occurrence_id FROM event")
        .bind(occurrence.as_slice()).bind(key).bind(provenance).bind(kind).bind(id(41).as_slice())
        .execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}
