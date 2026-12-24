//! The same committed owner assembly as the neighbouring mining fixture.
use super::*;
use super::super::house_transfer_fixtures::{RecoverySource, prepare_owned_session_on};

pub(super) async fn scenario(admin: String, case: Case) -> TestResult {
    let label = match case {
        Case::Client => "drome_cube_client",
        Case::FullRetry => "drome_cube_full",
        Case::HandleReplay => "drome_cube_handle",
        Case::ExistingStack => "drome_cube_stack",
        Case::ConcurrentLastUnit => "drome_cube_concurrent",
        Case::Logout => "drome_cube_logout",
        Case::KooldownAid => "kooldown_aid",
        Case::KooldownAidBusyReceipt => "kooldown_busy_receipt",
        Case::KooldownAidCommitRace => "kooldown_commit_race",
        Case::KooldownAidRouteDeadline => "kooldown_route_deadline",
        Case::KooldownAidReceiptFailureSuccessor => "kooldown_failed_receipt_successor",
        Case::KooldownAidInterruptedCommit => "kooldown_interrupted_commit",
        Case::ActionBarCooldown => "concoction_action_bar",
    };
    let action_bar = matches!(case, Case::ActionBarCooldown);
    let logout = matches!(case, Case::Logout);
    let harness =
        Harness::create_with_admission_seed(admin, label, true, !action_bar && !logout).await?;
    if logout {
        prepare_owned_session_on(&harness.root, &harness.node, &harness.pool).await?;
    }
    let recovery = if action_bar {
        let recovery = RecoverySource::start_on(&harness.root, &harness.node, None).await?;
        prepare_owned_session_on(&harness.root, &harness.node, &harness.pool).await?;
        Some(recovery)
    } else {
        None
    };
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let fence = item_fence()?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let channel = ChannelId::decode(&id(43)).map_err(debug)?;
    let session = GameSessionId::decode(&id(50)).map_err(debug)?;
    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native content")?;
    let index = native.item_index().ok_or("item index")?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(native.source_digest().as_slice())
        .bind(active.identity().client_artifact_digest().as_slice())
        .bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
    let room = pin.qualified_room().clone();
    let mut tx = harness.pool.begin().await?;
    // Fixture-only initial custody; the command itself runs with ordinary runtime guards.
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    let source_key = match case {
        Case::KooldownAid
        | Case::ActionBarCooldown
        | Case::KooldownAidBusyReceipt
        | Case::KooldownAidCommitRace
        | Case::KooldownAidRouteDeadline
        | Case::KooldownAidReceiptFailureSuccessor
        | Case::KooldownAidInterruptedCommit => {
            crate::durability::item_use::concoction::kooldown_aid::KOOLDOWN_AID_KEY
        }
        _ => DROME_CUBE_KEY,
    };
    for (seed, key) in [
        (70, "oteryn:item.tibia.i2854"),
        (80, "oteryn:item.tibia.i2854"),
        (110, source_key),
    ] {
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) \
                     VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,$4,1,1,encode($5,'hex')::uuid)")
            .bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(key).bind(index.revision(key).ok_or("seed revision")?)
            .bind(id(seed+1).as_slice()).execute(&mut *tx).await?;
    }
    sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) \
                 VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(42).as_slice()).bind(id(72).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_container_entries(item_instance_id,world_id,character_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) \
                 VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,1,encode($5,'hex')::uuid)")
        .bind(id(80).as_slice()).bind(id(42).as_slice()).bind(id(41).as_slice()).bind(id(70).as_slice())
        .bind(id(82).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) \
                 VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,encode($4,'hex')::uuid)")
        .bind(id(110).as_slice()).bind(id(42).as_slice()).bind(id(80).as_slice()).bind(id(112).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    let channel_pin = crate::content::channel_content_pin::ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        room.map_revision_digest(),
        (0, 0, 0),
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
        root: &harness.root, character: &authority, holder: &harness.node,
        evidence: recovery.as_ref().map_or(&evidence, |source| &source.evidence),
        world_id: world, channel_id: channel,
        required_capabilities: crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
            &[], crate::foundation::RuntimeScopeRefV1::channel(world, channel), 1, "policy-1",
            crate::gameplay_transport::world_required_capabilities::offered_for_scope(false, None),
        ).map_err(debug)?,
        runtime: &runtime, room: &room, door: &door, spells: &spells,
        achievements: &achievements, imported_charms: &charms,
    }.build();
    owner.active_generation = Some(active);
    if action_bar || logout {
        // These fixtures provision item custody and admission without offline training.
        std::sync::Arc::get_mut(&mut owner.states)
            .ok_or("isolated owner state")?
            .training
            .config = None;
    }
    owner.clock_origin = std::time::Instant::now()
        .checked_sub(Duration::from_secs(60))
        .ok_or("owner clock")?;
    let (facts, monk) = if action_bar {
        use crate::gameplay_transport::spell_character_facts::{
            CastFactsLoad, load_character_cast_facts,
        };
        let facts = match load_character_cast_facts(&harness.root, &authority, fence.character_id)
            .await
        {
            CastFactsLoad::Ready { facts, .. } | CastFactsLoad::NoVocation { facts, .. } => facts,
            CastFactsLoad::Unavailable => return Err("action-bar character facts".into()),
        };
        let monk = owner
            .load_monk_state(fence.character_id)
            .await
            .ok_or("action-bar monk state")?;
        (facts, monk)
    } else {
        (crate::gameplay_transport::actor_spell::tests::FACTS, (0, 0))
    };
    {
        let runtime = owner.runtime.lock().await;
        assert!(
            owner
                .states
                .spell_states
                .lock()
                .await
                .initialize(&runtime, actor, session, facts, monk, owner.owner_now())
                .is_some()
        );
    }
    super::runtime_role(&harness.root).await?;
    let result = match case {
        Case::Client => super::client_e2e::exercise(&owner, &harness, actor, session, index).await,
        Case::KooldownAid => {
            super::kooldown_aid::run(&owner, &harness, actor, session, index, false).await
        }
        Case::KooldownAidBusyReceipt => {
            super::kooldown_aid::run(&owner, &harness, actor, session, index, true).await
        }
        Case::KooldownAidCommitRace => {
            super::kooldown_aid::commit_race(&owner, &harness, actor, session).await
        }
        Case::KooldownAidRouteDeadline | Case::KooldownAidReceiptFailureSuccessor => {
            super::kooldown_aid::recover_on_successor(
                &owner,
                &harness,
                actor,
                session,
                matches!(case, Case::KooldownAidRouteDeadline),
            )
            .await
        }
        Case::KooldownAidInterruptedCommit => {
            super::kooldown_aid::interrupted_commit(&owner, &harness, actor, session).await
        }
        Case::ActionBarCooldown => {
            super::concoction_action_bar_cooldown::action_bar(
                &owner, &harness, actor, session, index,
            )
            .await
        }
        Case::Logout => super::logout::run(&owner, &harness, actor, session, index).await,
        Case::FullRetry => super::run(&owner, &harness, actor, session, index).await,
        Case::HandleReplay => super::cases::handle_replay(&owner, &harness, actor, session).await,
        Case::ExistingStack => super::cases::stack(&owner, &harness, actor, session, index).await,
        Case::ConcurrentLastUnit => {
            super::cases::concurrent(&owner, &harness, actor, session, index).await
        }
    };
    drop(owner);
    drop(authority);
    drop(seal);
    let cleanup = harness.cleanup().await;
    result?;
    cleanup
}

pub(super) async fn fill_main_backpack(
    harness: &Harness,
    index: &ItemDefinitionIndex,
    full: bool,
) -> TestResult {
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    for (ordinal, seed) in (2_i64..).zip(130_u8..149) {
        if full {
            sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) \
                         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item','oteryn:item.tibia.i3031',$3,1,1,encode($4,'hex')::uuid)")
                .bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(index.revision("oteryn:item.tibia.i3031").ok_or("coin")?)
                .bind(id(seed+1).as_slice()).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_item_container_entries(item_instance_id,world_id,character_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) \
                         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5,encode($6,'hex')::uuid)")
                .bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(id(41).as_slice()).bind(id(70).as_slice())
                .bind(ordinal).bind(id(seed+2).as_slice()).execute(&mut *tx).await?;
        } else {
            sqlx::query("DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(id(seed).as_slice()).execute(&mut *tx).await?;
            sqlx::query(
                "DELETE FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
            )
            .bind(id(seed).as_slice())
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

/// Fixture-only: seed a second physical Cube after the first command was reconciled.
pub(super) async fn another_cube(harness: &Harness, index: &ItemDefinitionIndex) -> TestResult {
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_item_instances(item_instance_id,world_id,definition_family, \
         definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) \
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,$4,1,1,encode($5,'hex')::uuid)",
    )
    .bind(id(114).as_slice())
    .bind(id(42).as_slice())
    .bind(DROME_CUBE_KEY)
    .bind(index.revision(DROME_CUBE_KEY).ok_or("cube revision")?)
    .bind(id(115).as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id, \
         placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid, \
         encode($2,'hex')::uuid,encode($3,'hex')::uuid,2,encode($4,'hex')::uuid)",
    )
    .bind(id(114).as_slice())
    .bind(id(42).as_slice())
    .bind(id(80).as_slice())
    .bind(id(116).as_slice())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}
