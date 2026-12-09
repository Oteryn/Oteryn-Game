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
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::character_gameplay_fence;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ConnectionIdentifiers, ControlLossResult, FirstEntryOutcome,
    FreshAdmissionAuthority, LogoutReply, ResumeAttempt, SessionContinuity, UseCommand,
    admit_frame,
};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use crate::gameplay_transport::world_spatial::CAPABILITY_WORLD_SPATIAL_ENTITIES;
use oteryn_protocol_oteryn::world_spatial::CAPABILITY_PACED_MOVEMENT_V1;
use oteryn_protocol_oteryn::{
    ClientCommandValue, actor_motion,
    appearance::{self, Change, ChangeResult, Selection},
    encode_client_command,
};
use tokio::io::AsyncWriteExt;

const OUTFIT: &str = "oteryn:outfit.yalaharian";
const MOUNT: &str = "oteryn:content.mount.reliable_ram";
const MOUNT_LOOK: u32 = 1934;
const QUEST: &str = "crystal-9f5a72c-quest-rewards-v1";

#[test]
fn earned_outfit_addon_and_mount_survive_lost_apply_reply_and_reload() -> TestResult {
    const NAME: &str = "earned_outfit_addon_and_mount_survive_lost_apply_reply_and_reload";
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
        record_prior_grant(&harness, "oteryn:outfit.yalaharian/quest-grant/0").await?;
        record_prior_grant(&harness, "oteryn:outfit.yalaharian/quest-grant/1").await?;
        record_prior_grant(&harness, "oteryn:content.mount.reliable_ram/quest-grant").await?;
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
        initialize_saved_cast_state(&deps, &owner).await?;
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
        // https://tibia.fandom.com/wiki/Citizen_Outfits lists addons as earned,
        // and the appearance owner decision §4.2 specifies the 133-colour palette.
        assert_eq!(initial.palette.len(), 133);
        let citizen = initial
            .outfits
            .iter()
            .find(|option| option.key == "oteryn:outfit.citizen")
            .ok_or("Citizen starter outfit")?;
        assert_eq!((citizen.look_type, citizen.permitted_addons), (128, 0));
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
        record_prior_grant(&harness, "oteryn:outfit.yalaharian/quest-grant/2").await?;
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
        owner.evidence = &evidence.evidence;
        // Rebuild the live projection inputs from the already admitted successor.
        // The PostgreSQL reload below still has to supply the saved selection.
        initialize_saved_cast_state(&deps, &owner).await?;
        let observer_session = GameSessionId::decode(&id(110)).map_err(debug)?;
        deps.initialize_player(&owner, observer, observer_session)
            .await;
        owner
            .states
            .spell_states
            .lock()
            .await
            .replace_cooldown_transport(
                deps.actor,
                resumed.game_session_id,
                current.connection_generation.get(),
            );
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
            .appearance_observation_projected_result(
                deps.actor,
                resumed.game_session_id,
                false,
                vec![entity],
                false,
            )
            .await
            .map_err(|error| format!("reloaded catalogue: {error:?}"))?
            .catalogue;
        let selected = own.selected.ok_or("reloaded selection")?;
        assert_eq!(selected.revision, committed);
        assert_eq!(selected.selection, change.selection);
        // https://tibia.fandom.com/wiki/Yalaharian_Outfits lists the two earned addons.
        assert_eq!(
            own.outfits
                .iter()
                .find(|entry| entry.key == OUTFIT)
                .ok_or("reloaded outfit")?
                .permitted_addons,
            3
        );
        // https://tibia.fandom.com/wiki/Mounts documents a bonus of 10 speed levels.
        assert_eq!(
            owner
                .mount(
                    deps.actor,
                    UseCommand {
                        game_session_id: resumed.game_session_id,
                        command_id: resumed.continuity.next_command_id,
                        item_fence: Some(current.item_fence()),
                    },
                    true,
                )
                .await,
            Some(true),
        );
        let (_, _, mount_look, speed_bonus) = deps
            .runtime
            .lock()
            .await
            .actor_motion(deps.actor)
            .ok_or("riding after reload")?;
        assert_eq!((mount_look, speed_bonus), (MOUNT_LOOK, 10));
        let selected_capabilities = resumed.continuity.selected_capabilities;
        let self_view = AdmittedSession {
            continuity: SessionContinuity {
                selected_capabilities,
                connection_generation: resumed.continuity.connection_generation,
                ..SessionContinuity::FRESH
            },
            ..resumed
        };
        let observer_view = AdmittedSession {
            runtime_actor: Some(observer),
            game_session_id: observer_session,
            controller: None,
            item_fence: None,
            continuity: SessionContinuity {
                selected_capabilities,
                ..SessionContinuity::FRESH
            },
            ..resumed
        };
        let expected_look = appearance::Look::Outfit {
            look_type: 325,
            colours: change.selection.colours,
            addons: 1,
        };
        for (view, character) in [(self_view, 41), (observer_view, 101)] {
            assert_joined_look(&owner, view, character, entity, committed, &expected_look).await?;
        }
        owner.admit_progression_session(&mut resumed).await;
        assert_ne!(resumed.first_entry, FirstEntryOutcome::RefusedUnavailable);
        let logout_fence = owner
            .current_quest_fence(resumed.game_session_id)
            .await
            .map_err(debug)?
            .ok_or("logout fence")?;
        assert!(owner.track_restored(
            resumed.game_session_id,
            deps.actor,
            &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
            logout_fence,
        ));
        assert_eq!(
            owner.logout(resumed).await,
            LogoutReply::Result(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
        );
        let (fresh, fresh_snapshot) = fresh_appearance(&owner, selected_capabilities).await?;
        assert_ne!(fresh.game_session_id, resumed.game_session_id);
        assert_eq!(fresh_snapshot.catalogue.selected, Some(selected));
        assert!(
            fresh_snapshot
                .catalogue
                .mounts
                .iter()
                .any(|key| key == MOUNT)
        );
        let fresh_actor = fresh.runtime_actor.ok_or("freshly admitted player")?;
        let fresh_entity = appearance::EntityRef {
            identity: fresh_actor.placement_identity(),
            generation: fresh_actor.actor_local_generation(),
        };
        let fresh_binding = fresh_snapshot
            .bindings
            .iter()
            .find(|binding| binding.entity == fresh_entity)
            .ok_or("fresh admission appearance binding")?;
        assert_eq!(fresh_binding.selection_revision, Some(committed));
        assert_eq!(fresh_binding.look, expected_look);
        assert_eq!(
            owner
                .mount(
                    fresh_actor,
                    UseCommand {
                        game_session_id: fresh.game_session_id,
                        command_id: fresh.continuity.next_command_id,
                        item_fence: fresh.item_fence,
                    },
                    true,
                )
                .await,
            Some(true)
        );
        for (view, character) in [(fresh, 41), (observer_view, 101)] {
            assert_joined_look(
                &owner,
                view,
                character,
                fresh_entity,
                committed,
                &expected_look,
            )
            .await?;
        }
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await?;
        eprintln!("POSTGRES_CASE_COMPLETED {NAME}");
        Ok(())
    })
}

async fn initialize_saved_cast_state(
    deps: &Dependencies,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
) -> TestResult {
    use crate::gameplay_transport::spell_character_facts::{
        CastFactsLoad, load_character_cast_facts,
    };

    let character = crate::domain::CharacterId::from_bytes(id(41)).map_err(debug)?;
    let facts = match load_character_cast_facts(owner.root, owner.character, character).await {
        CastFactsLoad::Ready { facts, .. } | CastFactsLoad::NoVocation { facts, .. } => facts,
        CastFactsLoad::Unavailable => return Err("fixture character's saved cast facts".into()),
    };
    let monk = owner
        .load_monk_state(character)
        .await
        .ok_or("fixture character's saved monk state")?;
    let runtime = owner.runtime.lock().await;
    assert!(
        owner
            .states
            .spell_states
            .lock()
            .await
            .initialize(
                &runtime,
                deps.actor,
                deps.admitted.game_session_id,
                facts,
                monk,
                owner.owner_now(),
            )
            .is_some()
    );
    Ok(())
}

async fn assert_joined_look(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    view: AdmittedSession,
    character: u8,
    entity: appearance::EntityRef,
    revision: u64,
    look: &appearance::Look,
) -> TestResult {
    let (entries, appearance) = joined_appearances(owner, view, character).await?;
    let binding = appearance
        .bindings
        .iter()
        .find(|binding| binding.entity == entity)
        .ok_or("selected player from appearance snapshot")?;
    assert_eq!(binding.selection_revision, Some(revision));
    let shown = entries
        .iter()
        .find(|entry| entry.entity.entity == entity)
        .ok_or("selected player from visibility")?;
    let motion = shown.entity.motion.ok_or("mount look from visibility")?;
    assert_eq!(motion.mount_look_type, MOUNT_LOOK);
    assert_eq!(shown.look.as_ref(), Some(look));
    Ok(())
}

struct RelogIdentifiers;

impl ConnectionIdentifiers for RelogIdentifiers {
    fn game_session_id(&self) -> Option<GameSessionId> {
        GameSessionId::decode(&id(72)).ok()
    }

    fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
        AuthenticatedTransportRefV1::decode(&[72; 16]).ok()
    }
}

async fn fresh_appearance(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    selected: SelectedCapabilities,
) -> TestResult<(AdmittedSession, appearance::Snapshot)> {
    use oteryn_session::{Admission, Session};

    let (mut server, client) = tokio::io::duplex(1 << 20);
    let serving = async move {
        let bootstrap = read_frame(&mut server).await.map_err(debug)?;
        let admitted = admit_frame(&mut server, &bootstrap, owner, &RelogIdentifiers)
            .await
            .map_err(debug)?;
        let end = boxed_quest_connection(&mut server, admitted, owner).await;
        assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
        Ok::<_, Box<dyn std::error::Error>>(admitted)
    };
    let receiving = async {
        let token = RecoverySource::fresh_token(72)?;
        let client = Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: oteryn_protocol_oteryn::CharacterId::decode(&id(41))
                    .map_err(debug)?,
                admission_material: token.as_bytes(),
                client_build_id: "s06-earned-appearance",
                supported_capabilities: selected.as_slice(),
                deadline: std::time::Duration::from_secs(10),
            },
        )
        .await
        .map_err(debug)?;
        let snapshot = client
            .gated_snapshot(appearance::STATE_DOMAIN_APPEARANCE)
            .ok_or("appearance snapshot after fresh admission")?;
        Ok::<_, Box<dyn std::error::Error>>(
            appearance::Snapshot::decode(&snapshot.payload).map_err(debug)?,
        )
    };
    Ok(tokio::try_join!(serving, receiving)?)
}

async fn joined_appearances(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    character: u8,
) -> TestResult<(Vec<oteryn_session::VisibleAppearance>, appearance::Snapshot)> {
    use oteryn_protocol_oteryn::{ServerAcceptedValue, encode_server_accepted};
    use oteryn_session::{Admission, Session};

    let selected = admitted.continuity.selected_capabilities;
    let (mut server, client) = tokio::io::duplex(1 << 20);
    let serving = async move {
        read_frame(&mut server).await.map_err(debug)?;
        let accepted = encode_server_accepted(&ServerAcceptedValue {
            game_session_id: admitted.game_session_id,
            world_id: admitted.world_id,
            channel_id: admitted.channel_id,
            connection_generation: admitted.continuity.connection_generation,
            current_server_sequence: admitted.continuity.server_sequence,
            next_command_id: admitted.continuity.next_command_id,
            schema_revision: 1,
            selected_capabilities: selected.as_slice(),
        })
        .map_err(debug)?;
        write_frame(&mut server, &accepted).await.map_err(debug)?;
        let end = boxed_quest_connection(&mut server, admitted, owner).await;
        assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let receiving = async {
        let client = Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: oteryn_protocol_oteryn::CharacterId::decode(&id(character))
                    .map_err(debug)?,
                admission_material: b"committed appearance fixture",
                client_build_id: "s06-earned-appearance",
                supported_capabilities: selected.as_slice(),
                deadline: std::time::Duration::from_secs(10),
            },
        )
        .await
        .map_err(debug)?;
        let snapshot = client
            .gated_snapshot(appearance::STATE_DOMAIN_APPEARANCE)
            .ok_or("appearance snapshot from framed join")?;
        let decoded = appearance::Snapshot::decode(&snapshot.payload).map_err(debug)?;
        Ok::<_, Box<dyn std::error::Error>>((client.visible_appearances(), decoded))
    };
    let ((), appearances) = tokio::try_join!(serving, receiving)?;
    Ok(appearances)
}

async fn record_prior_grant(h: &Harness, key: &str) -> TestResult {
    let occurrence = crate::operator_files::uuid_v7().map_err(debug)?;
    sqlx::query("WITH event AS (
        INSERT INTO game_account_appearance_unlock_receipts
        (grant_occurrence_id,account_id,unlock_key,content_revision,granting_character_id,source_kind,source_event_id)
        SELECT encode($1,'hex')::uuid,account_id,$2,$3,character_id,'quest',$1
        FROM game_character_roots WHERE character_id=encode($4,'hex')::uuid
        RETURNING grant_occurrence_id,account_id,unlock_key
    )
    INSERT INTO game_account_appearance_unlocks(account_id,unlock_key,grant_occurrence_id)
    SELECT account_id,unlock_key,grant_occurrence_id FROM event")
        .bind(occurrence.as_slice()).bind(key).bind(QUEST).bind(id(41).as_slice())
        .execute(&h.pool).await?;
    Ok(())
}
