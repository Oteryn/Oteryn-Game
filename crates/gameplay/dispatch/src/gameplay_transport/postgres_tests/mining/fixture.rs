//! Shared owner assembly for MINING-1 real-wire PostgreSQL cases.
use super::*;

pub(super) async fn scenario(admin: String, lost_ack: bool) -> TestResult {
    let harness = Harness::create_with_admission_seed(admin, "mining_wire", true, false).await?;
    prepare_current_session(&harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let recovery = if lost_ack {
        Some(super::super::house_transfer_fixtures::RecoverySource::start_on(&harness.root, &harness.node, None).await?)
    } else {
        None
    };
    let fence = item_fence()?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let channel = ChannelId::decode(&id(43)).map_err(debug)?;
    let session = GameSessionId::decode(&id(50)).map_err(debug)?;
    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
    let active = controller.active().expect("active generation");
    let native = active.native_gameplay().expect("native content");
    let index = native.item_index().expect("item index");
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(native.source_digest().as_slice())
        .bind(active.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
    let room = pin.qualified_room().clone();
    let map = crate::map::spell_tiles::tests::movement_arena::rectangle((96, 96), (104, 104), -7);
    let cells = map.movement_cells(room.movement_cells()).map_err(debug)?;
    let food_key = "oteryn:item.tibia.i3456";
    let potion_key = "oteryn:item.tibia.i10310";
    let bag_key = "oteryn:item.tibia.i2854";
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    for (seed, key, quantity) in [
        (70, bag_key, 1_i64),
        (80, bag_key, 1),
        (90, bag_key, 1),
        (100, food_key, 1),
        (110, potion_key, 2),
    ] {
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,$4,$5,1,encode($6,'hex')::uuid)")
            .bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(key).bind(index.revision(key).expect("production revision"))
            .bind(quantity).bind(id(seed + 1).as_slice()).execute(&mut *tx).await?;
    }
    sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(42).as_slice()).bind(id(72).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_container_entries(item_instance_id,world_id,character_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,1,encode($5,'hex')::uuid)")
        .bind(id(80).as_slice()).bind(id(42).as_slice()).bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(82).as_slice()).execute(&mut *tx).await?;
    for (seed, parent, ordinal) in [(90, 80, 1_i64), (100, 90, 1), (110, 90, 2)] {
        sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4,encode($5,'hex')::uuid)")
            .bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(id(parent).as_slice()).bind(ordinal).bind(id(seed + 2).as_slice()).execute(&mut *tx).await?;
    }
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice())
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    let channel_pin = crate::content::channel_content_pin::ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        room.map_revision_digest(),
        (100, 100, 7),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        channel,
        NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        channel_pin,
    )
    .map_err(debug)?;
    let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
    let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
        harness.root.clone(),
    )
    .current_session(session)
    .await?;
    runtime
        .bind_attacker_lease(actor, session, current.current_character_lease())
        .map_err(debug)?;
    runtime
        .initialize_first_entry_position(actor)
        .map_err(debug)?;
    let door_content = crate::world_runtime::ReferenceContentGeneration::from_content(room.door())
        .map_err(debug)?;
    let door_fence = crate::world_runtime::ScopeContentGenerationFence::for_test(
        fence.runtime_scope,
        fence.scope_ownership_generation,
        door_content,
    );
    let door = crate::world_runtime::bind_native_entry_door(
        room.door(),
        &door_fence,
        fence.runtime_scope,
        fence.scope_ownership_generation,
    )
    .map_err(debug)?;
    let descriptor = crate::native_admission_source::descriptor::ProducerDescriptor::new(
        "platform-test".into(), ("127.0.0.1".into(), 1), "source.test".into(), "source.test".into(),
        vec![rustls::pki_types::CertificateDer::from(include_bytes!("../../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/ca.der").to_vec())],
        vec![rustls::pki_types::CertificateDer::from(include_bytes!("../../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client.der").to_vec())],
        rustls::pki_types::PrivateKeyDer::try_from(include_bytes!("../../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client-key.der").to_vec())?,
    ).map_err(debug)?;
    let evidence = crate::gameplay_transport::fresh_evidence::FreshEvidenceSource::new(descriptor);
    let spells = crate::spell::cast::v1_spell_book().map_err(debug)?;
    let achievements =
        crate::achievement_catalogue::AchievementCatalogue::embedded().map_err(debug)?;
    let charms =
        crate::content::charm_source::CanonicalCharmCatalogue::embedded().map_err(debug)?;
    let runtime = Mutex::new(runtime);
    let door = Mutex::new(door);
    let mut owner = crate::gameplay_transport::composed_test_owner::ComposedTestOwner {
        root: &harness.root,
        character: &authority,
        holder: &harness.node,
        evidence: recovery.as_ref().map_or(&evidence, |source| &source.evidence),
        world_id: world,
        channel_id: channel,
        // Gameplay-only fixture: it never admits through this owner, so the ADMIT0 binding
        // declares nothing and only has to be a valid Channel boot binding.
        required_capabilities: crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
            &[],
            crate::foundation::RuntimeScopeRefV1::channel(world, channel),
            1,
            "policy-1",
            crate::gameplay_transport::world_required_capabilities::offered_for_scope(false, None),
        )
        .expect("an empty declared set binds"),
        runtime: &runtime,
        room: &room,
        door: &door,
        spells: &spells,
        achievements: &achievements,
        imported_charms: &charms,
    }
    .build();
    owner.active_generation = Some(active);
    // The full WORLD_INTERACTION offer also selects the bundle map domain.
    owner.movement_cells = (&cells).into();
    // In the past, so the owner clock already stands well after the swing clock's origin.
    owner.clock_origin = std::time::Instant::now()
        .checked_sub(Duration::from_secs(60))
        .expect("a monotonic clock older than a minute");
    {
        let runtime = owner.runtime.lock().await;
        assert!(
            owner
                .states
                .spell_states
                .lock()
                .await
                .initialize(
                    &runtime,
                    actor,
                    session,
                    crate::gameplay_transport::actor_spell::tests::FACTS,
                    (0, 0),
                    owner.owner_now()
                )
                .is_some()
        );
    }
    super::restart::runtime_role(&harness.root).await?;
    run(&owner, &harness, actor, session, index, lost_ack).await?;
    drop(owner);
    drop(authority);
    drop(seal);
    harness.cleanup().await
}

async fn prepare_current_session(harness: &Harness) -> TestResult {
    use crate::durability::admission_authority_guards::AdmissionGuardStore;
    use crate::durability::fresh_admission::FreshAdmissionStore;
    use crate::foundation::admission_authority_publication::{
        AdmissionAuthorityGuardKeyV1, AdmissionAuthorityPublicationV1,
    };
    use crate::foundation::fresh_admission_durability::FreshAdmissionDurableOutcomeV1;

    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&harness.pool)
            .await?;
    let mut runtime_source = super::super::fresh_fixture::fresh::Source::new(now)?;
    runtime_source.rows.retain(|row| {
        matches!(
            row.key,
            AdmissionAuthorityGuardKeyV1::Runtime(_)
        )
    });
    let runtime_publication =
        AdmissionAuthorityPublicationV1::prepare(&runtime_source, now).map_err(debug)?;
    harness
        .root
        .publish_runtime_readiness(&harness.node, &runtime_publication)
        .await
        .map_err(debug)?;

    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&harness.pool)
            .await?;
    let mut source = super::super::fresh_fixture::fresh::Source::appearance_observer(
        now,
        crate::gameplay_transport::canonical_uuid(&id(40)),
        crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
    )?;
    let runtime = source
        .rows
        .iter_mut()
        .find(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)))
        .ok_or("runtime observation")?;
    *runtime = runtime_publication
        .changes()
        .first()
        .ok_or("runtime publication")?
        .clone();
    let request = source.request()?;
    source
        .rows
        .retain(|row| !matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
    let publication = AdmissionAuthorityPublicationV1::prepare(&source, now).map_err(debug)?;
    AdmissionGuardStore::from_root(harness.root.clone())
        .publish(&publication)
        .await
        .map_err(debug)?;
    let outcome = FreshAdmissionStore::from_root(harness.root.clone())
        .commit(&request)
        .await
        .map_err(debug)?;
    if !matches!(outcome, FreshAdmissionDurableOutcomeV1::Committed(_)) {
        return Err(format!("fresh mining admission outcome: {outcome:?}").into());
    }
    Ok(())
}
