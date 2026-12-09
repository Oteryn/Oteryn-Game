//! First-entry relocation and the snapshot served after the placement commits.
use super::character_home_town_fixtures::towns;
use super::fixture::{Harness, debug, fence, id};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::durability::premium_fence::EntitlementState;
use crate::foundation::{
    AuthenticatedTransportRefV1, CharacterLease, MessageType, MovementLocalPosition,
};
use crate::gameplay_transport::connection::{
    ConnectionEnd, FirstEntryOutcome, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_protocol_oteryn::world_spatial::{ActorPosition, decode_world_spatial};
use oteryn_protocol_oteryn::{decode_snapshot_chunk, decode_wire_envelope};
use tokio::io::AsyncWriteExt;

#[test]
fn renewal_after_edron_relocation_publishes_thais_once() -> TestResult {
    const NAME: &str = "p20_renewal_after_relocation";
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, NAME, false, false).await?;
        let result = relocate(&h).await;
        let cleanup = h.cleanup().await;
        result.and(cleanup)?;
        println!("POSTGRES_CASE_COMPLETED {NAME}");
        Ok(())
    })
}

async fn relocate(h: &Harness) -> TestResult {
    let request = prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = fence(1)?.runtime_scope.world_id();
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_source(
            world_id,
            "content-1",
            None,
        )?;
    let active = controller.active().ok_or("active generation")?;
    let bundle = world(world_id)?;
    let cells = bundle
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let room = pin
        .qualified_room()
        .bundle_view(
            cells.clone(),
            bundle.frame_binding_digest(world_id),
            bundle.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: 2,
                y: 11,
                floor: 7,
            },
        )
        .ok_or("bundle room")?;
    let channel_pin = crate::foundation::ChannelContentPin::from_activation(
        world_id,
        1,
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (2, 11, 7),
    );
    // Real first entry independently verifies this activation before P20 placement.
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                .bind(id(42).as_slice()).bind(id(43).as_slice())
                .bind(channel_pin.server_artifact_digest().as_slice())
                .bind(channel_pin.client_artifact_digest().as_slice())
                .bind(channel_pin.frame_binding_digest().as_slice()).execute(&h.pool).await?;
    let mut deps = Dependencies::with_content(
        channel_pin,
        room,
        active
            .native_gameplay()
            .ok_or("native")?
            .spell_book()
            .clone(),
    )?;
    deps.combat_room = Some(deps.room.clone());

    let (consumer, clock, activation, mut proof) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await?;
    let coordinator = SpellPremiumCoordinator::new(
        consumer.clone(),
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    owner.premium_coordinator = Some(&coordinator);
    let actor = deps.actor;
    let session = deps.admitted.game_session_id;
    let mut admitted = deps.admitted;
    owner.admit_progression_session(&mut admitted).await;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(
                    crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                    2,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
    }
    deps.initialize(&owner).await;
    assert_eq!(owner.home_town(session, Some((actor, 11))).await, Some(11));
    let edron = MovementLocalPosition {
        x: 14,
        y: 11,
        floor: 7,
    };
    let saved = {
        let runtime = owner.runtime.lock().await;
        owner.placed_record(&runtime, edron)
    };
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("position fence")?;
    assert_eq!(
        h.root
            .write_character_last_position(
                &authority,
                &h.node,
                fence,
                saved.write_sequence,
                saved.record
            )
            .await?,
        crate::durability::character_last_position::LastPositionWrite::Written
    );
    assert!(owner.premium_gate(id(40)).await.premium_current());
    consumer.prove_for_test(crate::durability::premium_fence::PremiumEvidence {
        state: EntitlementState::Expired,
        ..proof.clone()
    });

    let pin = deps.runtime.lock().await.content_pin().clone();
    let mut fresh = Dependencies::with_content(pin, deps.room.clone(), deps.spells.clone())?;
    fresh.combat_room = deps.combat_room.clone();
    let mut login = fresh.owner(h, &authority);
    login.active_generation = Some(active);
    login.movement_cells = (&cells).into();
    login.premium_coordinator = Some(&coordinator);
    let (outcome, item_fence, _) = Box::pin(login.initialize_first_entry(
        &request,
        session,
        AuthenticatedTransportRefV1::decode(&[9; 16]).map_err(debug)?,
        fresh.actor,
    ))
    .await;
    assert_eq!(outcome, FirstEntryOutcome::Positioned);
    // Character Login at Crystal 201189f8, data/scripts/creaturescripts/player/login.lua:5-15,
    // assigns Thais when an expired account's town is outside the free-account set.
    let thais = MovementLocalPosition {
        x: 2,
        y: 11,
        floor: 7,
    };
    let durable: (i32, i32, i32, i16, i64) = sqlx::query_as(
        "SELECT t.town_id, p.tile_x, p.tile_y, p.tile_floor,
                (SELECT count(*) FROM game_character_home_town_receipts
                 WHERE character_id=t.character_id AND town_before=11 AND town_after=8)
         FROM game_character_home_towns t JOIN game_character_last_positions p USING (character_id)
         WHERE t.character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(durable, (8, thais.x, thais.y, thais.floor, 1));
    // The runtime actor and durable relocation now exist. Renew before the server
    // publishes the snapshot so the transport observes the committed placement.
    proof.lifecycle_revision += 1;
    proof.authority_revision += 1;
    consumer.prove_for_test(proof);
    assert!(login.premium_gate(id(40)).await.premium_current());

    let mut admitted = fresh.admitted;
    admitted.item_fence = item_fence;
    admitted.first_entry = outcome;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, admitted, &login, IDLE_LIVENESS).await;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end:?}"
        );
    };
    let reading = async {
        let mut position = None;
        loop {
            let frame = oteryn_session::read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame)?;
            if envelope.message_type() == MessageType::SnapshotCommit {
                break;
            }
            if envelope.message_type() == MessageType::SnapshotChunk {
                for domain in decode_snapshot_chunk(envelope.payload())?.1 {
                    if domain.domain_id == 1 {
                        assert!(position.is_none());
                        position = Some(
                            decode_world_spatial(domain.payload)
                                .map_err(debug)?
                                .actor_position,
                        );
                    }
                }
            }
        }
        assert_eq!(
            position,
            Some(ActorPosition {
                x: thais.x,
                y: thais.y,
                floor: thais.floor
            })
        );
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (_, wire) = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        super::fixture::join_two(serving, reading),
    )
    .await?;
    wire?;
    let relocations: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_home_town_receipts WHERE town_before=11 AND town_after=8",
    ).fetch_one(&h.pool).await?;
    assert_eq!(relocations, 1);
    Ok(())
}

fn world(world: crate::foundation::WorldId) -> TestResult<crate::map::boot::BundleWorld> {
    use oteryn_world_bundle::sector::{Attrs, Item, Tile};
    use oteryn_world_bundle::writer::{
        self, BuildClass, Extent, Family, Identity, Manifest, PaletteEntry, Sector, Terrain,
        TerrainKind,
    };
    let manifest = Manifest {
        subareas: towns(),
        format: writer::FORMAT.into(),
        min_reader_version: writer::VERSION,
        projection_class: "server".into(),
        compiler_version: "p20-renewal-test".into(),
        build_class: BuildClass::Production,
        identity: Identity {
            project_format_version: "OTERYN_WORLD_PROJECT/v2".into(),
            world_schema_version: "world-schema-1".into(),
            content_revision: "rev-1".into(),
            ..Default::default()
        },
        world: Extent {
            min_x: 0,
            min_y: 0,
            max_x: 32,
            max_y: 32,
            floors: vec![-7],
        },
        palette: vec![PaletteEntry {
            family: Family::Terrain,
            key: "oteryn:item.tibia.i100".into(),
            id: 0,
            terrain: Some(Terrain {
                kind: TerrainKind::Ground,
                walkable: Some(true),
                ground_speed: Some(150),
                blocks_projectile: None,
            }),
        }],
        draft_areas: vec![],
        skipped_provisional_keys: vec![],
        dropped_teleports: vec![],
        spawns: Default::default(),
        npcs: Default::default(),
    };
    // The P20 restart case saves a real walkable cell in the premium town, Edron (14, 11).
    let tiles = [(2, 0), (3, 0), (8, 0), (14, 0)]
        .into_iter()
        .map(|(x, flags)| Tile {
            x,
            y: 11,
            flags,
            house: 0,
            zones: vec![],
            items: vec![Item {
                palette: 0,
                depth: 0,
                attrs: Attrs {
                    action: (x == 9).then_some(4253),
                    unique: (x == 3).then_some(9056),
                    ..Attrs::default()
                },
            }],
        })
        .collect();
    let bytes = writer::write(
        &manifest,
        &[Sector {
            floor: -7,
            sx: 0,
            sy: 0,
            tiles,
        }],
        &Default::default(),
    )
    .map_err(debug)?;
    let pins = crate::map::BundlePins {
        digest: oteryn_world_bundle::bundle::read(&bytes)
            .map_err(debug)?
            .digest,
        project_format_version: "OTERYN_WORLD_PROJECT/v2".into(),
        world_schema_version: "world-schema-1".into(),
        content_revision: "rev-1".into(),
        production: false,
    };
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    crate::map::boot::boot(
        &bytes,
        &crate::map::boot::BootPins {
            bundle: pins,
            map_revision: crate::map::overlay::map_revision(&base),
            start: crate::map::overlay::TilePos {
                x: 2,
                y: 11,
                floor: -7,
            },
        },
        world,
        crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?,
        |_| None,
    )
    .map_err(debug)
}
