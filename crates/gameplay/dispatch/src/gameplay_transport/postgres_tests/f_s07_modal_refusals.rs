use std::time::Duration;

use super::TestResult;
use super::fixture::{Harness, debug, id};
use super::house_transfer_fixtures::{
    RecoverySource, TRANSFER_TEST_HOUSE as HOUSE, create_other_house_owner,
    initialize_transfer_source, prepare_owned_session, prepare_transfer_scene,
};
use super::kill_reward_e2e_fixtures::scenario_thread;
use crate::gameplay_transport::{
    connection::{
        AdmittedSession, ConnectionEnd, FreshAdmissionAuthority, IDLE_LIVENESS, UseCommand,
        serve_admitted,
    },
    spell_premium_coordinator::purchase_fixture,
    tcp_tls::{read_frame, write_frame},
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, MessageType, decode_command_result, decode_snapshot_chunk,
    decode_wire_envelope, encode_client_command,
    server_modal::{
        Answer, COMMAND_TYPE_SERVER_MODAL_ANSWER, COMMAND_TYPE_SERVER_MODAL_QUERY,
        QUERY_WITH_TERMINAL_REPLY, Reply,
    },
    world_map::{MapOrigin, STATE_DOMAIN_WORLD_MAP_VIEW, decode_world_map_snapshot},
    world_object::{
        COMMAND_TYPE_USE_INTENT, UseDisposition, UseIntent, UseTarget, WorldObjectTarget,
        decode_use_result, encode_item_use_intent,
    },
    world_spatial::{COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, encode_step_intent},
};

#[derive(Clone, Copy)]
enum Case {
    Occupied,
    RevokedAcl,
    ExpiredPremium,
    LostReply,
}

#[test]
fn served_bed_modal_refuses_an_occupied_reciprocal_pair() -> TestResult {
    run(
        "served_bed_modal_refuses_an_occupied_reciprocal_pair",
        Case::Occupied,
    )
}

#[test]
fn served_bed_modal_rechecks_acl_at_answer_time() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run(
        "served_bed_modal_rechecks_acl_at_answer_time",
        Case::RevokedAcl,
    )
}

#[test]
fn served_bed_modal_rechecks_premium_at_answer_time() -> TestResult {
    run(
        "served_bed_modal_rechecks_premium_at_answer_time",
        Case::ExpiredPremium,
    )
}

#[test]
fn lost_bed_sleep_reply_is_recovered_by_a_fresh_controller() -> TestResult {
    run(
        "lost_bed_sleep_reply_is_recovered_by_a_fresh_controller",
        Case::LostReply,
    )
}

fn run(name: &'static str, case: Case) -> TestResult {
    scenario_thread::run(name, move || {
        super::fixture::run(async move |admin| {
            super::reset();
            let h = Harness::create_with_admission_seed(admin, "s07_modal_refusal", false, false)
                .await?;
            let result = Box::pin(scenario(&h, case)).await;
            h.cleanup().await?;
            result?;
            eprintln!("POSTGRES_CASE_COMPLETED {name}");
            Ok(())
        })
    })
}

async fn scenario(h: &Harness, case: Case) -> TestResult {
    let evidence = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut seed = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *seed)
        .await?;
    sqlx::query(
        "UPDATE game_character_roots SET sex=1
         WHERE character_id=encode($1,'hex')::uuid AND sex IS NULL",
    )
    .bind(id(41).as_slice())
    .execute(&mut *seed)
    .await?;
    seed.commit().await?;
    let other = create_other_house_owner(h, &authority, &evidence.evidence).await?;
    let (controller, _, deps) = prepare_transfer_scene(h).await?;
    let generation = controller.active().ok_or("bed content")?;
    let index = generation
        .native_gameplay()
        .and_then(|native| native.item_index())
        .ok_or("bed item index")?;
    let world = bed_map(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        index.as_ref(),
    )?;
    let cells = world
        .movement_cells(deps.room.movement_cells())
        .map_err(debug)?;
    let (premium, expire) = purchase_fixture::expiring_travel(id(40), &h.root).await?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.evidence = &evidence.evidence;
    owner.premium_coordinator = Some(&premium);
    owner.required_capabilities = crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
        &[11, 18, 30],
        crate::foundation::RuntimeScopeRefV1::channel(deps.admitted.world_id, deps.admitted.channel_id),
        1, "policy-1", owner.offered_capabilities(),
    ).map_err(debug)?;
    let mut source =
        initialize_transfer_source(h, &owner, &deps, cells.scope().generation_digest).await?;
    owner.admit_premium(id(40), source.game_session_id);
    owner.admit_progression_session(&mut source).await;
    owner.admit_loop_training(&mut source).await;
    source.continuity.selected_capabilities =
        crate::gameplay_transport::connection::fresh_capability_selection(
            &owner,
            &[3, 4, 6, 11, 15, 18, 21, 30, 37, 49, 51, 62, 86, 92, 207, 450],
        )
        .await
        .ok_or("bed modal capability selection")?;
    assert!(
        [11, 18, 30, 450]
            .into_iter()
            .all(|id| source.continuity.selected_capabilities.contains(id))
    );

    let mut transfer = vec![8, 1, 18, u8::try_from(HOUSE.len())?];
    transfer.extend_from_slice(HOUSE.as_bytes());
    let admitted = owner
        .transfer_house(source, 1, &transfer)
        .await
        .and_then(|(inside, _)| inside)
        .ok_or("native House handoff")?;
    let actor = admitted.runtime_actor.ok_or("House actor")?;
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        runtime
            .house_actor_state(actor, admitted.game_session_id)
            .map_err(debug)?;
        let state = states
            .actors
            .iter_mut()
            .find(|(current, session, _)| *current == actor && *session == admitted.game_session_id)
            .ok_or("House spell state")?;
        state.2.restore_saved_vitals(50, 20);
        state
            .2
            .restore_bed_rest([15, 60_000, 0, 0], owner.owner_now().get())
            .ok_or("rest state")?;
    }
    assert!(
        owner
            .final_last_position(admitted.game_session_id, actor)
            .await
            .is_some_and(|p| p.record.rest.is_some())
    );
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let driving = async {
        use tokio::io::AsyncWriteExt as _;
        let mut next = admitted.continuity.next_command_id;
        // Drain the initial snapshot before the real native step into bed range.
        let target = bed_target(&mut client).await?;
        assert_eq!(
            command(
                &mut client,
                admitted,
                &mut next,
                COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                &encode_step_intent(StepDirection::East)
            )
            .await?
            .0,
            CommandStatus::Accepted
        );
        assert_eq!(
            command(
                &mut client,
                admitted,
                &mut next,
                COMMAND_TYPE_SERVER_MODAL_QUERY,
                QUERY_WITH_TERMINAL_REPLY
            )
            .await?,
            (CommandStatus::Accepted, vec![0])
        );
        let (status, payload) = command(
            &mut client,
            admitted,
            &mut next,
            COMMAND_TYPE_USE_INTENT,
            &encode_item_use_intent(&UseIntent {
                target,
                use_with: None,
                use_with_map_item: None,
                use_with_position: None,
            })
            .map_err(debug)?,
        )
        .await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(
            decode_use_result(&payload).map_err(debug)?,
            UseDisposition::BedChooseSkill
        );
        let (status, bytes) = command(
            &mut client,
            admitted,
            &mut next,
            COMMAND_TYPE_SERVER_MODAL_QUERY,
            &[],
        )
        .await?;
        assert_eq!(status, CommandStatus::Accepted);
        let Reply::Dialog(dialog) = Reply::decode(&bytes).map_err(debug)? else {
            return Err("bed modal dialog".into());
        };
        assert_eq!(dialog.title, "Choose a Skill");
        let answer = Answer {
            dialog_id: dialog.id,
            button_id: 1,
            choice_id: Some(6),
        };
        if matches!(case, Case::LostReply) {
            send(
                &mut client,
                admitted,
                next,
                COMMAND_TYPE_SERVER_MODAL_ANSWER,
                &answer.encode().map_err(debug)?,
            )
            .await?;
            drop(client);
            return Ok(Some(next));
        }
        match case {
            Case::Occupied => {
                sqlx::query(
                    "INSERT INTO game_house_bed_sleepers
                     VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,32310,32804,7,1,'male',1,NULL,NULL)",
                )
                .bind(other.as_slice()).bind(id(42).as_slice()).bind(HOUSE).execute(&h.pool).await?;
            }
            Case::RevokedAcl => {
                // Install a coherent historical ownership change after the offer.
                let mut tx = h.pool.begin().await?;
                sqlx::query("SET LOCAL session_replication_role=replica")
                    .execute(&mut *tx)
                    .await?;
                sqlx::query(
                    "UPDATE game_house_properties p SET owner_character_id=r.character_id,
                        owner_account_id=r.account_id,ownership_generation=p.ownership_generation+1,
                        revision=p.revision+1,acl_revision=p.acl_revision+1
                     FROM game_character_roots r WHERE r.character_id=encode($1,'hex')::uuid
                       AND p.world_id=r.world_id AND p.house_key=$2",
                )
                .bind(other.as_slice())
                .bind(HOUSE)
                .execute(&mut *tx)
                .await?;
                sqlx::query(
                    "UPDATE game_house_ownership o SET owner_character_id=r.character_id,
                        ownership_revision=o.ownership_revision+1
                     FROM game_character_roots r WHERE r.character_id=encode($1,'hex')::uuid
                       AND o.world_id=r.world_id AND o.house_key=$2",
                )
                .bind(other.as_slice())
                .bind(HOUSE)
                .execute(&mut *tx)
                .await?;
                sqlx::query(
                    "UPDATE game_account_housing_slots s SET account_id=r.account_id
                     FROM game_character_roots r WHERE r.character_id=encode($1,'hex')::uuid
                       AND s.world_id=r.world_id AND s.house_key=$2",
                )
                .bind(other.as_slice())
                .bind(HOUSE)
                .execute(&mut *tx)
                .await?;
                tx.commit().await?;
            }
            Case::ExpiredPremium => expire(),
            Case::LostReply => return Err("sleep reply loss was not exercised".into()),
        }

        let before = reserved(h).await?;
        if matches!(case, Case::ExpiredPremium) {
            assert!(
                !owner
                    .session_premium_gate(admitted.game_session_id)
                    .await
                    .premium_current()
            );
        }
        assert_eq!(before.len(), usize::from(matches!(case, Case::Occupied)));
        assert_eq!(
            command(
                &mut client,
                admitted,
                &mut next,
                COMMAND_TYPE_SERVER_MODAL_ANSWER,
                &answer.encode().map_err(debug)?
            )
            .await?,
            (CommandStatus::Rejected, Vec::new())
        );
        // Refusal retains the same offered dialog and live connection.
        assert_eq!(
            command(
                &mut client,
                admitted,
                &mut next,
                COMMAND_TYPE_SERVER_MODAL_QUERY,
                &[]
            )
            .await?,
            (CommandStatus::Accepted, bytes)
        );
        assert_eq!(reserved(h).await?, before);
        let durable: (i16, i64) = sqlx::query_as(
            "SELECT session_state,(SELECT count(*) FROM game_house_bed_sleep_receipts)
             FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid",
        )
        .bind(admitted.game_session_id.as_bytes().as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(durable, (2, 0));
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(None)
    };
    let (end, result) = tokio::time::timeout(
        Duration::from_secs(30),
        super::fixture::join_two(serving, driving),
    )
    .await?;
    if let Some(command_id) = result? {
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenLoggedOut(_)),
            "{end:?}"
        );
        let committed: (i16, i64, i64) = sqlx::query_as(
            "SELECT session_state,(SELECT count(*) FROM game_house_bed_sleep_receipts),
              (SELECT count(*) FROM game_house_bed_sleepers WHERE freed_at IS NULL)
             FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid",
        )
        .bind(admitted.game_session_id.as_bytes().as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(committed, (3, 1, 1));
        assert_eq!(
            owner.reconcile_terminal_session(admitted).await,
            crate::gameplay_transport::connection::GraceExpiryResult::Released
        );
        let mut support = admitted
            .continuity
            .selected_capabilities
            .as_slice()
            .to_vec();
        support.push(oteryn_protocol_oteryn::server_modal::CAPABILITY_BED_RECEIPT_V1);
        let mut fresh_support = admitted;
        fresh_support.continuity.selected_capabilities =
            crate::gameplay_transport::connection::fresh_capability_selection(&owner, &support)
                .await
                .ok_or("successor receipt selection")?;
        let fresh =
            super::hireling_lifecycle_fixtures::bed_rest_fresh(&owner, fresh_support).await?;
        assert_ne!(fresh.game_session_id, admitted.game_session_id);
        assert!(
            fresh
                .item_fence
                .ok_or("successor fence")?
                .character_lease_generation
                > admitted
                    .item_fence
                    .ok_or("predecessor fence")?
                    .character_lease_generation
        );
        let item = crate::gameplay_transport::item_view::ItemKey::MapBase {
            bundle_digest: owner
                .bundle_map()
                .ok_or("active bed map")?
                .overlay
                .base()
                .digest(),
            reset_epoch: owner.reset_epoch,
            placement_key: crate::map::view::placement_key(
                crate::map::overlay::TilePos {
                    x: 32311,
                    y: 32804,
                    floor: -7,
                },
                1,
            )
            .ok_or("predecessor bed placement")?,
        };
        let outcome = owner
            .production_bed_skill(
                actor,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: command_id + 1,
                    item_fence: admitted.item_fence,
                },
                6,
                item,
                None,
            )
            .await
            .map_err(debug)?;
        assert_eq!(outcome.disposition, UseDisposition::Rejected);
        assert!(reserved(h).await?.is_empty());
        let wake_receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_bed_regen_receipts")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(wake_receipts, 1);
        super::server_modal_bed::check_receipt(
            h,
            &owner,
            fresh,
            admitted.game_session_id,
            command_id,
        )
        .await?;
    }
    Ok(())
}

async fn reserved(h: &Harness) -> TestResult<Vec<serde_json::Value>> {
    Ok(sqlx::query_scalar(
        "SELECT to_jsonb(s) FROM game_house_bed_sleepers s
         WHERE freed_at IS NULL ORDER BY character_id LIMIT 2",
    )
    .fetch_all(&h.pool)
    .await?)
}

async fn command(
    client: &mut tokio::io::DuplexStream,
    admitted: AdmittedSession,
    next: &mut u64,
    kind: u32,
    payload: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let command_id = *next;
    *next += 1;
    send(client, admitted, command_id, kind, payload).await?;
    loop {
        let bytes = read_frame(client).await?;
        let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(result.command_id, command_id);
            return Ok((result.status, result.payload.to_vec()));
        }
    }
}

async fn send(
    client: &mut tokio::io::DuplexStream,
    admitted: AdmittedSession,
    command_id: u64,
    kind: u32,
    payload: &[u8],
) -> TestResult {
    let frame = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id,
            command_type: kind,
            payload,
        },
    )
    .map_err(debug)?;
    write_frame(client, &frame).await?;
    Ok(())
}

async fn bed_target(client: &mut tokio::io::DuplexStream) -> TestResult<UseTarget> {
    let mut target = None;
    loop {
        let bytes = read_frame(client).await?;
        let frame = decode_wire_envelope(&bytes).map_err(debug)?;
        if frame.message_type() == MessageType::SnapshotCommit {
            return target.ok_or_else(|| "visible reciprocal bed foot".into());
        }
        if frame.message_type() != MessageType::SnapshotChunk {
            continue;
        }
        for domain in decode_snapshot_chunk(frame.payload()).map_err(debug)?.1 {
            if domain.domain_id != STATE_DOMAIN_WORLD_MAP_VIEW {
                continue;
            }
            let map = decode_world_map_snapshot(domain.payload).map_err(debug)?;
            let Some(tile) = map.tiles.iter().find(|tile| {
                (tile.position.x, tile.position.y, tile.position.floor) == (32311, 32804, 7)
            }) else {
                continue;
            };
            let item = tile.items.get(1).ok_or("bed foot in map snapshot")?;
            let MapOrigin::BaseOrdinal {
                ordinal,
                object_revision,
            } = item.origin
            else {
                return Err("static bed foot expected".into());
            };
            let placement_key = crate::map::view::placement_key(
                crate::map::overlay::TilePos {
                    x: 32311,
                    y: 32804,
                    floor: -7,
                },
                ordinal,
            )
            .ok_or("bed placement")?;
            let mut placement = map.header.bundle_digest.to_vec();
            placement.extend(placement_key.to_be_bytes());
            target = Some(UseTarget::WorldObject(WorldObjectTarget {
                placement,
                expected_revision: object_revision,
            }));
        }
    }
}
fn bed_map(
    world: crate::foundation::WorldId,
    channel: crate::foundation::ChannelId,
    bed_index: &crate::content::item_ref::ItemDefinitionIndex,
) -> TestResult<crate::map::boot::BundleWorld> {
    use crate::map::boot::{self, tests as fixture};
    use oteryn_world_bundle::bundle;
    let (bytes, mut pins) =
        fixture::bundle_with_items("oteryn:item.tibia.i1629", "oteryn:item.tibia.i1000");
    let mut data = bundle::read(&bytes).map_err(debug)?;
    let sector = data.sectors.first_mut().ok_or("sector")?;
    let mut entrance = sector
        .tiles
        .iter()
        .find(|t| t.x == 3)
        .ok_or("grass tile")?
        .clone();
    for tile in &mut sector.tiles {
        if tile.x == 7 {
            tile.house = 3437;
            tile.items.truncate(1);
        }
        if tile.x == 6 {
            tile.house = 3437;
            tile.items.last_mut().ok_or("door")?.attrs.door = Some(42);
        }
        tile.x += 32303;
        tile.y += 32804;
    }
    let mut furniture_cell = entrance.clone();
    furniture_cell.x = 32311;
    furniture_cell.y = 32804;
    furniture_cell.house = 3437;
    furniture_cell.items.truncate(1);
    sector.tiles.push(furniture_cell);
    {
        for (key, x) in [
            ("oteryn:item.tibia.i696", 32310),
            ("oteryn:item.tibia.i697", 32311),
        ] {
            let mut entry = data.manifest.palette[3].clone();
            entry.key = key.into();
            entry.id = bed_index
                .definition_ref("Item", key, "definition-r1")
                .ok_or("bed index")?
                .get()
                - 1;
            let palette = data.manifest.palette.len() as u32;
            data.manifest.palette.push(entry);
            sector
                .tiles
                .iter_mut()
                .find(|t| t.x == x && t.y == 32804)
                .ok_or("bed tile")?
                .items
                .push(oteryn_world_bundle::sector::Item {
                    palette,
                    depth: 0,
                    attrs: Default::default(),
                });
        }
    }
    entrance.x = 32309;
    entrance.y = 32805;
    sector.tiles.push(entrance);
    sector.sx = 1009;
    sector.sy = 1025;
    data.manifest.world.min_x = 32288;
    data.manifest.world.min_y = 32800;
    data.manifest.world.max_x = 32320;
    data.manifest.world.max_y = 32832;
    let bytes = oteryn_world_bundle_compiler::bundle::write_with_npcs(
        &data.manifest,
        &data.sectors,
        &data.spawns,
        &data.npcs,
    )
    .map_err(debug)?;
    pins.digest = bundle::read(&bytes).map_err(debug)?.digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    boot::boot(
        &bytes,
        &boot::BootPins {
            bundle: pins,
            map_revision: crate::map::overlay::map_revision(&base),
            start: crate::map::overlay::TilePos {
                x: 32309,
                y: 32805,
                floor: -7,
            },
        },
        world,
        channel,
        |key| {
            if let Some(reference) = bed_index
                .definition_ref("Item", key, "definition-r1")
                .filter(|_| matches!(key, "oteryn:item.tibia.i696" | "oteryn:item.tibia.i697"))
            {
                return Some(crate::map::facts::ItemDefinition {
                    reference,
                    solid: Some(false),
                    blocks_projectile: false,
                    pickupable: false,
                    door: false,
                });
            }
            fixture::door_items(key)
        },
    )
    .map_err(debug)
}
