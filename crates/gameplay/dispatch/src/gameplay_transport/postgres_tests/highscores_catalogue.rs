//! The current server World policy, query predicate and client selector share one round trip.
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::gameplay_transport::{
    capabilities::{OfferedCapability, SelectedCapabilities},
    connection::FirstEntryOutcome,
};
use oteryn_client_ui::highscores::{self as ui, Action, HighscoresPanel};
use oteryn_protocol_oteryn::highscores_catalogue::{self as wire, WorldType};
use oteryn_session::{CommandStatus, GatedCommandResult};
#[test]
fn highscores_catalogue_and_type_predicate_reach_dispatch_client_state_and_selectors() -> TestResult
{
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    for (mode, kind) in [
        (1i16, WorldType::Optional),
        (2, WorldType::Open),
        (3, WorldType::Hardcore),
    ] {
        run_async(async move |admin| {
            let h = Harness::create_with_admission_seed(admin, "highscores_catalogue", true, false)
                .await?;
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let deps = Dependencies::new()?;
            deps.runtime
                .lock()
                .await
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            let owner = deps.owner(&h, &authority);
            deps.initialize(&owner).await;
            let current =
                crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                    .current_session_at(deps.admitted.game_session_id)
                    .await?
                    .0;
            let character = current.commit().character_id();
            let mut admitted = deps.admitted;
            admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
            admitted.first_entry = FirstEntryOutcome::Positioned;
            let offers = [
                OfferedCapability {
                    id: 9,
                    requires: &[],
                },
                OfferedCapability {
                    id: 507,
                    requires: &[9],
                },
                OfferedCapability {
                    id: 583,
                    requires: &[507],
                },
            ];
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(&offers, &[9, 507]).ok_or("select world catalogue")?;
            let world = admitted.world_id;
            sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')")
            .bind(world.as_bytes().as_slice()).execute(&h.pool).await?;
            sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity,battleye_status) VALUES(encode($1,'hex')::uuid,'policy-1',$2,20,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'catalogue-fixture',$2)")
            .bind(world.as_bytes().as_slice()).bind(mode).execute(&h.pool).await?;
            super::highscores_world_fixtures::snapshot(&h.pool, world, 1, character.as_bytes(), 1)
                .await?;
            let query = oteryn_protocol_oteryn::highscores::HighscoresQuery {
                world: Some(wire::WorldId::decode(world.as_bytes()).map_err(debug)?),
                page_count: false,
                details: true,
                category: 1,
                vocation: 1,
                page: 1,
                snapshot_id: 0,
            };
            let mut admission_writer = h.pool.begin().await?;
            sqlx::query("LOCK TABLE game_durability_reconnect_sessions IN EXCLUSIVE MODE")
                .execute(&mut *admission_writer)
                .await?;
            let response = crate::durability::highscores_catalogue::answer_session(
                &h.root,
                world,
                world,
                admitted.game_session_id,
                None,
                false,
            )
            .await;
            let typed = crate::durability::highscores_catalogue::answer_session(
                &h.root,
                world,
                world,
                admitted.game_session_id,
                Some((query, Some(kind))),
                false,
            )
            .await;
            admission_writer.rollback().await?;
            assert!(
                matches!(
                    response,
                    crate::durability::highscore_snapshot::reply::HighscoresReply::Result(_)
                ),
                "admission writer blocked the catalogue request"
            );
            assert!(
                matches!(
                    typed,
                    crate::durability::highscore_snapshot::reply::HighscoresReply::Result(_)
                ),
                "admission writer blocked the typed query"
            );
            let mut panel = HighscoresPanel::default();
            panel.selected = true;
            panel.catalogue_selected = true;
            let command = ui::request(&mut panel, Action::Catalogue).ok_or("catalogue request")?;
            let (status, payload) = super::cyclopedia_fixtures::support::exchange(
                &owner,
                &mut admitted,
                1,
                command.command_type,
                &command.payload,
            )
            .await?;
            assert_eq!(status, CommandStatus::Accepted);
            ui::apply_result(
                &mut panel,
                &GatedCommandResult {
                    command_id: 1,
                    status,
                    server_sequence: 1,
                    payload,
                },
            );
            assert_eq!(panel.catalogue.len(), 1);
            assert_eq!(panel.catalogue[0].world.as_bytes(), world.as_bytes());
            assert_eq!(panel.catalogue[0].world_type, kind);
            assert_eq!(ui::world_choices(&panel).count(), 1);
            let command =
                ui::request(&mut panel, Action::WorldType(Some(kind))).ok_or("typed highscores")?;
            let (status, payload) = super::cyclopedia_fixtures::support::exchange(
                &owner,
                &mut admitted,
                2,
                command.command_type,
                &command.payload,
            )
            .await?;
            assert_eq!(status, CommandStatus::Accepted);
            ui::apply_result(
                &mut panel,
                &GatedCommandResult {
                    command_id: 2,
                    status,
                    server_sequence: 2,
                    payload,
                },
            );
            assert_eq!(
                panel.reply.as_ref().ok_or("filtered highscores")?.category,
                1
            );
            let wrong = wire::encode_query(
                query,
                Some(if kind == WorldType::Optional {
                    WorldType::Open
                } else {
                    WorldType::Optional
                }),
            )
            .map_err(debug)?;
            assert_eq!(
                super::cyclopedia_fixtures::support::exchange(
                    &owner,
                    &mut admitted,
                    3,
                    wire::COMMAND_QUERY,
                    &wrong
                )
                .await?
                .0,
                CommandStatus::Rejected
            );
            let foreign = crate::foundation::WorldId::decode(&id(90)).map_err(debug)?;
            super::highscores_world_fixtures::snapshot(
                &h.pool,
                foreign,
                1,
                character.as_bytes(),
                1,
            )
            .await?;
            for (command_id, action) in [
                (4, Action::WorldType(None)),
                (
                    5,
                    Action::World(Some(
                        wire::WorldId::decode(foreign.as_bytes()).map_err(debug)?,
                    )),
                ),
            ] {
                let command =
                    ui::request(&mut panel, action).ok_or("untyped public World query")?;
                let (status, payload) = super::cyclopedia_fixtures::support::exchange(
                    &owner,
                    &mut admitted,
                    command_id,
                    command.command_type,
                    &command.payload,
                )
                .await?;
                assert_eq!(status, CommandStatus::Accepted);
                ui::apply_result(
                    &mut panel,
                    &GatedCommandResult {
                        command_id,
                        status,
                        server_sequence: command_id,
                        payload,
                    },
                );
                assert!(panel.reply.is_some());
            }
            assert_eq!(
                panel
                    .reply
                    .as_ref()
                    .ok_or("foreign page")?
                    .world
                    .map(|id| *id.as_bytes()),
                Some(*foreign.as_bytes())
            );
            assert!(
                panel
                    .reply
                    .as_ref()
                    .ok_or("foreign page")?
                    .own_row
                    .is_none()
            );
            assert_eq!(admitted.world_id, world);
            let command =
                ui::request(&mut panel, Action::Refresh).ok_or("selected public query")?;
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(&offers, &[9]).ok_or("legacy highscores selection")?;
            assert_eq!(
                super::cyclopedia_fixtures::support::exchange(
                    &owner,
                    &mut admitted,
                    6,
                    command.command_type,
                    &command.payload
                )
                .await?
                .0,
                CommandStatus::Rejected
            );
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(&offers, &[9, 507])
                    .ok_or("select legacy catalogue")?;
            assert_eq!(
                super::cyclopedia_fixtures::support::exchange(&owner, &mut admitted, 7, 6329, &[])
                    .await?
                    .0,
                CommandStatus::Rejected
            );
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(&offers, &[9, 507, 583])
                    .ok_or("select BattlEye catalogue")?;
            let (status, payload) =
                super::cyclopedia_fixtures::support::exchange(&owner, &mut admitted, 8, 6329, &[])
                    .await?;
            assert_eq!(status, CommandStatus::Accepted);
            assert_eq!(
                wire::decode_battleye_catalogue(&payload).map_err(debug)?,
                [wire::BattlEyeEntry {
                    entry: wire::Entry {
                        world: wire::WorldId::decode(world.as_bytes()).map_err(debug)?,
                        world_type: kind
                    },
                    battleye: wire::BattlEyeStatus::from_id(u8::try_from(mode)?)
                        .ok_or("BattlEye status")?,
                }]
            );
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })?;
    }
    Ok(())
}

#[test]
fn highscores_catalogue_route_distinguishes_invalid_filter_and_unavailable_read() -> TestResult {
    use super::cyclopedia_fixtures::support::{exchange, exchange_frame};
    use crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES;
    use oteryn_protocol_oteryn::highscores::{HighscoresQuery, decode_highscores_result};
    use oteryn_protocol_oteryn::highscores_loyalty::{
        CAPABILITY_HIGHSCORES_LOYALTY_V2, LOYALTY_CATEGORY,
    };
    use oteryn_protocol_oteryn::refusal_detail::{
        RefusalDetail as Reason, split_command_refusal_detail,
    };

    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_async(|admin| async move {
        let h =
            Harness::create_with_admission_seed(admin, "highscores_refusals", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let owner = deps.owner(&h, &authority);
        deps.initialize(&owner).await;
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(deps.admitted.game_session_id)
                .await?
                .0;
        let mut admitted = deps.admitted;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let world = admitted.world_id;
        sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')")
            .bind(world.as_bytes().as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,'policy-1',1,20,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'catalogue-fixture')")
            .bind(world.as_bytes().as_slice()).execute(&h.pool).await?;
        super::highscores_world_fixtures::snapshot(
            &h.pool,
            world,
            1,
            current.commit().character_id().as_bytes(),
            1,
        )
        .await?;
        let query = HighscoresQuery {
            world: None,
            page_count: false,
            details: true,
            category: 1,
            vocation: 3,
            page: 1,
            snapshot_id: 0,
        };
        let valid = wire::encode_query(query, Some(WorldType::Optional)).map_err(debug)?;
        let wrong = wire::encode_query(query, Some(WorldType::Open)).map_err(debug)?;
        let missing = wire::encode_query(
            HighscoresQuery {
                category: 2,
                ..query
            },
            None,
        )
        .map_err(debug)?;
        let loyalty = wire::encode_query(
            HighscoresQuery {
                category: LOYALTY_CATEGORY,
                ..query
            },
            None,
        )
        .map_err(debug)?;
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[9, 507, 66, 744])
                .ok_or("catalogue selection")?;
        let frame = exchange_frame(&owner, &mut admitted, 1, wire::COMMAND_QUERY, &loyalty).await?;
        let envelope = crate::foundation::decode_wire_envelope(&frame).map_err(debug)?;
        let terminal = oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
        assert_eq!(terminal.status, CommandStatus::Rejected);
        assert_eq!(
            terminal.error_code,
            oteryn_protocol_oteryn::FoundationProtocolError::NotSupported as u32
        );
        assert!(terminal.payload.is_empty());

        let mut details = Vec::new();
        let mut expected = Vec::new();
        let mut previous = None;
        for selected in [false, true] {
            let mut caps = vec![9, 66, 507, CAPABILITY_HIGHSCORES_LOYALTY_V2];
            if selected {
                caps.push(744);
            }
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &caps)
                    .ok_or("catalogue selection")?;
            assert!(
                admitted
                    .continuity
                    .selected_capabilities
                    .contains(CAPABILITY_HIGHSCORES_LOYALTY_V2)
            );
            for (kind, payload, reason) in [
                (wire::COMMAND_CATALOGUE, &[0][..], Reason::InvalidRequest),
                (wire::COMMAND_QUERY, &[0][..], Reason::InvalidRequest),
                (wire::COMMAND_QUERY, &wrong[..], Reason::InvalidRequest),
                (wire::COMMAND_QUERY, &missing[..], Reason::Unavailable),
                (wire::COMMAND_QUERY, &loyalty[..], Reason::Unavailable),
            ] {
                let id = admitted.continuity.next_command_id;
                let (status, bytes) = exchange(&owner, &mut admitted, id, kind, payload).await?;
                assert_eq!(status, CommandStatus::Rejected);
                let (base, detail) = split_command_refusal_detail(&bytes).map_err(debug)?;
                assert!(base.is_empty());
                details.push(detail);
                expected.push(selected.then_some(reason));
            }
            let (status, bytes, replay) =
                busy_query_and_replay(&owner, &mut admitted, &valid).await?;
            assert_eq!(status, CommandStatus::Rejected);
            assert_eq!(bytes, replay, "the retained Busy reply keeps its bytes");
            let (base, detail) = split_command_refusal_detail(&bytes).map_err(debug)?;
            assert!(base.is_empty());
            details.push(detail);
            expected.push(selected.then_some(Reason::Busy));

            let id = admitted.continuity.next_command_id;
            let (status, bytes) =
                exchange(&owner, &mut admitted, id, wire::COMMAND_QUERY, &valid).await?;
            assert_eq!(status, CommandStatus::Accepted);
            assert!(
                decode_highscores_result(&bytes)
                    .map_err(debug)?
                    .rows
                    .is_empty()
            );
            let (status, catalogue) =
                exchange(&owner, &mut admitted, id + 1, wire::COMMAND_CATALOGUE, &[]).await?;
            assert_eq!(status, CommandStatus::Accepted);
            assert_eq!(wire::decode_catalogue(&catalogue).map_err(debug)?.len(), 1);
            if let Some(legacy) = &previous {
                assert_eq!(legacy, &(bytes, catalogue));
            } else {
                previous = Some((bytes, catalogue));
            }
        }
        assert_eq!(details, expected, "highscores route refusal details");
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await.map_err(debug)?;
        Ok(())
    })
}

async fn busy_query_and_replay(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut crate::gameplay_transport::AdmittedSession,
    payload: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>, Vec<u8>)> {
    use super::party_membership_fixtures::read_live_frame;
    use crate::foundation::{MessageType, decode_wire_envelope};
    use crate::gameplay_transport::{
        connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted},
        fixture_checkout,
        tcp_tls::write_frame,
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, decode_command_result, encode_client_command,
    };
    use tokio::io::AsyncWriteExt;

    let session = *admitted;
    let generation = session.continuity.connection_generation;
    let id = session.continuity.next_command_id;
    let (mut server, mut client) = tokio::io::duplex(1024);
    let drive = async {
        loop {
            let frame = read_live_frame(&mut client, generation).await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        let held = fixture_checkout(owner.root.checkout_semantic_pass())?;
        let command = encode_client_command(
            generation,
            &ClientCommandValue {
                command_id: id,
                command_type: wire::COMMAND_QUERY,
                payload,
            },
        )?;
        let first = read_query_reply(&mut client, generation, &command).await?;
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
        let replay = read_query_reply(&mut client, generation, &command).await?;
        assert_eq!(replay.0, CommandStatus::DuplicateReplay);
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>((first.0, first.1, replay.1))
    };
    async fn read_query_reply(
        client: &mut tokio::io::DuplexStream,
        generation: u64,
        command: &[u8],
    ) -> TestResult<(CommandStatus, Vec<u8>)> {
        write_frame(client, command).await?;
        loop {
            let frame = read_live_frame(client, generation).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::CommandResult {
                let reply = decode_command_result(envelope.payload())?;
                return Ok((reply.status, reply.payload.to_vec()));
            }
        }
    }
    let (end, result) = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        super::fixture::join_two(
            serve_admitted(&mut server, session, owner, IDLE_LIVENESS),
            drive,
        ),
    )
    .await?;
    let result = result?;
    let ConnectionEnd::AdmittedThenDisconnected(current) = end else {
        return Err(format!("highscores serve ended: {end:?}").into());
    };
    *admitted = current;
    Ok(result)
}
