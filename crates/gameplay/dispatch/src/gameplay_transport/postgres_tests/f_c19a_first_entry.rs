use super::death_ml_loss_composed_fixtures::production_input_with_source;
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::tutorial_vitals_fixture::publish_native_activation;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{AuthenticatedTransportRefV1, WorldId};
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::item_view::ItemKey;
use sha2::{Digest, Sha256};

const BACKPACK: &str = "oteryn:item.tibia.i2854";

#[derive(Clone, Copy)]
enum Scenario {
    EmptySlot,
    OccupiedSlot,
    MissingInterpretation,
    MissingDefinition,
    FailedWriter,
}

#[test]
fn first_login_places_crystal_backpack_in_main_slot() -> TestResult {
    first_entry(
        "first_login_places_crystal_backpack_in_main_slot",
        Scenario::EmptySlot,
    )
}

#[test]
fn first_login_falls_back_to_existing_backpack_when_crystal_slot_is_occupied() -> TestResult {
    first_entry(
        "first_login_falls_back_to_existing_backpack_when_crystal_slot_is_occupied",
        Scenario::OccupiedSlot,
    )
}

#[test]
fn missing_root_interpretation_refuses_stale_authority_without_inventory() -> TestResult {
    first_entry(
        "missing_root_interpretation_refuses_stale_authority_without_inventory",
        Scenario::MissingInterpretation,
    )
}

#[test]
fn missing_backpack_definition_refuses_unavailable_without_inventory() -> TestResult {
    first_entry(
        "missing_backpack_definition_refuses_unavailable_without_inventory",
        Scenario::MissingDefinition,
    )
}

#[test]
fn failed_backpack_writer_refuses_unavailable_without_inventory() -> TestResult {
    first_entry(
        "failed_backpack_writer_refuses_unavailable_without_inventory",
        Scenario::FailedWriter,
    )
}

fn first_entry(name: &'static str, scenario: Scenario) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_async(async move |admin| {
        let h = Harness::create_newhaven(admin, "c19a_first_entry").await?;
        let request = prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let mut input = production_input_with_source("content-1", None)?;
        if matches!(scenario, Scenario::MissingDefinition) {
            let keys = input.item_keys.as_mut().ok_or("native item keys")?;
            let mut document: serde_json::Value = serde_json::from_slice(&keys.bytes)?;
            let records = document["records"]
                .as_array_mut()
                .ok_or("item key records")?;
            let count = records.len();
            records.retain(|record| record[0] != BACKPACK);
            assert_eq!(records.len() + 1, count);
            keys.bytes = serde_json::to_vec(&document)?;
            keys.sha256 = Sha256::digest(&keys.bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
        }
        let (controller, pin) =
            crate::content::native_gameplay::test_support::try_activate_input(world, &input)
                .map_err(debug)?;
        publish_native_activation(&h, &pin).await?;
        let room = pin.qualified_room().clone();
        let dependencies = Dependencies::with_content(
            pin.into_channel_pin(),
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = dependencies.owner(&h, &authority);
        owner.active_generation = controller.active();
        let expected = match scenario {
            Scenario::EmptySlot => FirstEntryOutcome::Positioned,
            Scenario::OccupiedSlot => {
                super::item_look_fixtures::seed_main_backpack(&h, &[]).await?;
                FirstEntryOutcome::Positioned
            }
            Scenario::MissingInterpretation => {
                // Change the interpretation after the equipment fence has read it.
                // The starter route must independently read the new interpretation.
                sqlx::raw_sql(
                    "CREATE FUNCTION c19a_supersede_interpretation() RETURNS trigger
                       LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp AS $$
                     BEGIN
                         PERFORM game_character_configure_interpretation(
                             'profile-2', 'ruleset-1', 'content-1', 'newhaven-starter-r1');
                         RETURN NEW;
                     END $$;
                     CREATE TRIGGER c19a_supersede_interpretation
                       AFTER INSERT ON game_character_equipment_state FOR EACH ROW
                       EXECUTE FUNCTION c19a_supersede_interpretation();",
                )
                .execute(&h.pool)
                .await?;
                FirstEntryOutcome::RefusedStaleAuthority
            }
            Scenario::MissingDefinition => FirstEntryOutcome::RefusedUnavailable,
            Scenario::FailedWriter => {
                // Abort when the starter transaction checks its inventory writes.
                sqlx::raw_sql(
                    "CREATE FUNCTION c19a_fail_starter_commit() RETURNS trigger LANGUAGE plpgsql AS $$
                     BEGIN
                         RAISE EXCEPTION 'c19a starter commit fault' USING ERRCODE = '23514';
                     END $$;
                     CREATE CONSTRAINT TRIGGER c19a_fail_starter_commit
                       AFTER INSERT ON game_character_starter_grants DEFERRABLE INITIALLY DEFERRED
                       FOR EACH ROW EXECUTE FUNCTION c19a_fail_starter_commit();",
                )
                .execute(&h.pool)
                .await?;
                FirstEntryOutcome::RefusedUnavailable
            }
        };
        let session = dependencies.admitted.game_session_id;
        let (outcome, fence, position) = Box::pin(owner.initialize_first_entry(
            &request,
            session,
            AuthenticatedTransportRefV1::decode(&[9; 16]).map_err(debug)?,
            dependencies.actor,
        ))
        .await;
        assert_eq!(outcome, expected);
        if matches!(scenario, Scenario::MissingInterpretation) {
            let character = super::fixture::fence(1)?.character_id;
            assert!(
                h.root
                    .read_character_root_interpretation(&authority, character)
                    .await
                    .map_err(debug)?
                    .is_none()
            );
        }
        if matches!(scenario, Scenario::EmptySlot) {
            assert!(fence.is_some() && position.is_some());
            assert_main_backpack(&h, &owner, &dependencies).await?;
        } else if matches!(scenario, Scenario::OccupiedSlot) {
            // Crystal 201189f8 src/creatures/players/player.cpp:4946-4991
            // retains the equipped backpack and puts the new backpack inside it.
            let (equipped, contents, outcome): (Vec<u8>, Vec<String>, i16) = sqlx::query_as(
                "SELECT uuid_send(s.item_instance_id), ARRAY(
                    SELECT i.definition_production_key
                    FROM game_item_container_entries e JOIN game_item_instances i USING (item_instance_id)
                    WHERE e.parent_item_instance_id = s.item_instance_id ORDER BY e.placement_ordinal
                ),
                (SELECT g.outcome FROM game_character_starter_grants g WHERE g.character_id = s.character_id)
                FROM game_item_container_slots s",
            )
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(equipped, id(70));
            assert_eq!((contents, outcome), (vec![BACKPACK.to_owned()], 1));
        } else {
            assert!(fence.is_none() && position.is_none());
            let footprint: (i64, i64, i64, i64) = sqlx::query_as(
                "SELECT (SELECT count(*) FROM game_item_instances),
                        (SELECT count(*) FROM game_item_container_slots),
                        (SELECT count(*) FROM game_item_container_entries),
                        (SELECT count(*) FROM game_character_starter_grants)",
            )
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(footprint, (0, 0, 0, 0));
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn assert_main_backpack(
    h: &Harness,
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    dependencies: &Dependencies,
) -> TestResult {
    // Crystal 201189f8 data/scripts/creaturescripts/player/send_first_items.lua:118-125
    // adds one item 2854 and fills it. The empty backpack equipment slot is its
    // first destination (src/creatures/players/player.cpp:4946-4976).
    let (instance, definition, quantity): (Vec<u8>, String, i64) = sqlx::query_as(
        "SELECT uuid_send(s.item_instance_id), i.definition_production_key, i.quantity
           FROM game_item_container_slots s JOIN game_item_instances i USING (item_instance_id)
          WHERE s.character_id = encode($1, 'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(definition, BACKPACK);
    assert_eq!(quantity, 1);
    let inventory = owner
        .observe_character_inventory(dependencies.actor, dependencies.admitted.game_session_id)
        .await
        .ok_or("first-entry inventory")?;
    let backpack = inventory.main_backpack.ok_or("main backpack projection")?;
    assert_eq!(backpack.appearance_id, 2854);
    assert_eq!(backpack.count.get(), 1);
    assert_eq!(
        backpack.key,
        ItemKey::Instance(instance.try_into().map_err(|_| "backpack UUID")?)
    );
    Ok(())
}

#[test]
fn resume_after_lost_login_reply_preserves_backpack_and_fences_old_generation() -> TestResult {
    const NAME: &str = "resume_after_lost_login_reply_preserves_backpack_and_fences_old_generation";
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_async(async |admin| {
        let h = Harness::create_newhaven(admin, "c19a_resume").await?;
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(120),
            Box::pin(resume_after_lost_reply(&h)),
        )
        .await;
        h.cleanup().await?;
        result??;
        eprintln!("POSTGRES_CASE_COMPLETED {NAME}");
        Ok(())
    })
}

async fn resume_after_lost_reply(h: &Harness) -> TestResult {
    use super::e2e_eqp_wire::{disconnected, publish_loss, read_snapshot_body};
    use super::house_transfer_fixtures::RecoverySource;
    use crate::bestiary_postgres_harness::{publish_readiness_for_scope, scope};
    use crate::foundation::{ChannelRuntimeV1, CharacterId};
    use crate::gameplay_transport::{
        SeamRooms, SecureIdentifiers,
        connection::{ConnectionEnd, IDLE_LIVENESS, admit_frame, serve_admitted},
        tcp_tls::read_frame,
        world_required_capabilities::{BoundRequiredCapabilities, offered_for_scope},
    };
    use oteryn_protocol_oteryn::{
        ClientBootstrapValue, MessageType, decode_snapshot_body, decode_wire_envelope,
        encode_client_bootstrap, item_view,
        recovery::{ClientResumeValue, encode_client_resume},
    };
    use tokio::io::AsyncWriteExt;

    let source = RecoverySource::start(h).await?;
    let scope = scope()?;
    let world = scope.world_id();
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    publish_native_activation(h, &pin).await?;
    let active = controller.active().ok_or("active content")?;
    let frame_digest = pin.frame_binding().digest();
    let room = pin.qualified_room().clone();
    let mut deps = Dependencies::with_content(
        pin.into_channel_pin(),
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let assignment = h
        .root
        .read_runtime_scope_assignment(scope)
        .await
        .map_err(debug)?
        .ok_or("assigned channel")?;
    let runtime = deps.runtime.get_mut();
    *runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        deps.admitted.channel_id,
        h.node.fact().node_id(),
        h.node.fact().registration_revision(),
        assignment.ownership_generation,
        assignment.source_revision,
        &assignment.decision_identity,
        4,
        runtime.content_pin().clone(),
    )
    .map_err(debug)?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.evidence = &source.evidence;
    owner.rooms = SeamRooms::new(Some(&deps.room), Some(&deps.room));
    owner.required_capabilities = BoundRequiredCapabilities::for_channel_boot(
        &[],
        scope,
        1,
        "policy-1",
        offered_for_scope(false, Some(active)),
    )
    .map_err(debug)?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,2)")
        .bind(world.as_bytes().as_slice()).bind(deps.admitted.channel_id.as_bytes().as_slice())
        .execute(&h.pool).await?;
    assert!(sqlx::query_scalar::<_, bool>(
        "SELECT game_world_reset_initialize(encode($1,'hex')::uuid,$2,$3,$2,$4,$5,'TIBIA_SERVER_SAVE_BERLIN_06',1)"
    ).bind(world.as_bytes().as_slice())
        .bind(active.identity().server_artifact_digest().as_slice())
        .bind(deps.room.movement_cells().scope().map_revision.as_str())
        .bind(active.identity().client_artifact_digest().as_slice())
        .bind(frame_digest.as_slice())
        .fetch_one(&h.pool).await?);

    publish_readiness_for_scope(&h.pool, &h.root, &h.node, 1, scope).await?;
    let grant = RecoverySource::fresh_token(51)?;
    let bootstrap = encode_client_bootstrap(&ClientBootstrapValue {
        schema_revision: 1,
        character_id: CharacterId::decode(&id(41)).map_err(debug)?,
        admission_material: grant.as_bytes(),
        client_build_id: "c19a",
        supported_capabilities: &[4, 6, 12, 60, 499],
    })
    .map_err(debug)?;
    // A closed reply stream fails ServerAccepted after the real fresh owner
    // commits first entry. No snapshot or acknowledgement reaches this client.
    let (mut server, client) = tokio::io::duplex(1 << 20);
    drop(client);
    let lost = match Box::pin(admit_frame(
        &mut server,
        &bootstrap,
        &owner,
        &SecureIdentifiers,
    ))
    .await
    {
        Err(end) => disconnected(end, "login reply")?,
        Ok(_) => return Err("closed login reply was delivered".into()),
    };
    assert_eq!(lost.first_entry, FirstEntryOutcome::Positioned);
    assert_eq!(lost.continuity.connection_generation, 1);
    assert_eq!(lost.continuity.server_sequence, 0);
    let minted = backpack_footprint(h).await?;
    assert_eq!((minted.1, minted.2), (3, 1));
    publish_loss(&owner, lost).await?;

    let token = RecoverySource::token(72)?;
    let frame = encode_client_resume(&ClientResumeValue {
        game_session_id: lost.game_session_id,
        reconnect_material: token.as_bytes(),
        last_applied_server_sequence: 0,
        schema_revision: 1,
        client_build_id: "c19a",
        supported_capabilities: lost.continuity.selected_capabilities.as_slice(),
    })
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let resumed = Box::pin(admit_frame(&mut server, &frame, &owner, &SecureIdentifiers))
        .await
        .map_err(debug)?;
    assert_eq!(resumed.game_session_id, lost.game_session_id);
    assert_eq!(resumed.continuity.connection_generation, 2);
    assert_eq!(
        decode_wire_envelope(&read_frame(&mut client).await?)
            .map_err(debug)?
            .message_type(),
        MessageType::ServerResumeAccepted
    );
    let actor = resumed.runtime_actor.ok_or("resumed actor")?;
    let observed = owner
        .observe_character_inventory(actor, resumed.game_session_id)
        .await
        .and_then(|inventory| inventory.main_backpack)
        .ok_or("resumed backpack instance")?;
    assert_eq!(
        observed.key,
        ItemKey::Instance(minted.0.as_slice().try_into()?)
    );

    let inventory = async {
        let body = read_snapshot_body(&mut client, 2).await?;
        let domains = decode_snapshot_body(&body)?;
        let domain = domains
            .iter()
            .find(|domain| domain.domain_id == item_view::STATE_DOMAIN_CHARACTER_INVENTORY)
            .ok_or("resumed inventory domain")?;
        let snapshot =
            item_view::decode_character_inventory_with_appearances(domain.payload, true, true)
                .map_err(debug)?;
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(snapshot)
    };
    let (end, snapshot) = tokio::join!(
        Box::pin(async {
            let end = serve_admitted(&mut server, resumed, &owner, IDLE_LIVENESS).await;
            drop(server);
            end
        }),
        inventory,
    );
    let backpack = snapshot?.main_backpack.ok_or("resumed backpack")?;
    assert_eq!(backpack.appearance_id, 2854);
    assert_eq!(backpack.count.get(), 1);
    let lost_again = disconnected(end, "resumed session")?;
    assert_eq!(lost_again.continuity.connection_generation, 2);
    publish_loss(&owner, lost_again).await?;
    // Both epochs permit recovery. The credential already consumed by
    // generation 1 cannot claim the subsequent generation 2 loss.
    let (mut rejected, _peer) = tokio::io::duplex(1 << 20);
    let stale = Box::pin(admit_frame(
        &mut rejected,
        &frame,
        &owner,
        &SecureIdentifiers,
    ))
    .await;
    assert!(
        matches!(stale, Err(ConnectionEnd::ResumeUnavailable)),
        "{stale:?}"
    );

    let store = crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone());
    let current = store.current_session(lost.game_session_id).await?;
    assert_eq!(current.current_connection_generation().get(), 2);
    assert_eq!(
        current.session_state(),
        crate::foundation::GameSessionState::Reconnectable
    );
    assert_eq!(backpack_footprint(h).await?, minted);
    Ok(())
}

async fn backpack_footprint(h: &Harness) -> TestResult<(Vec<u8>, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT uuid_send(item_instance_id),
                (SELECT count(*) FROM game_item_instances),
                (SELECT count(*) FROM game_character_starter_grants)
          FROM game_item_container_slots WHERE character_id = encode($1, 'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?)
}
