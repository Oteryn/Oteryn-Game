//! I05 timed-item routes and the durable equipment clock.
use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::RecoverySource;
use super::item_look_fixtures::{seed_character_backpack, seed_main_backpack};
use super::item_mutation_receipt::{reserve, resume_replay_command};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::item_timed_runtime::{TimedOperation, TimedRequest};
use crate::foundation::{
    ChannelContentPin, MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements, WorldId,
};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::{
    AdmittedSession, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
    SessionContinuity, UseCommand,
};
use crate::gameplay_transport::item_view::ItemKey;
use oteryn_protocol_oteryn::item_view::ItemHandle;
use oteryn_protocol_oteryn::timed_item::{
    TimedAction, TimedDisposition, TimedItemIntent, TimedItemResult, decode_timed_item_result,
    encode_timed_item_intent,
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::time::Duration;

const WORN_BOOTS: &str = "oteryn:item.tibia.i6530";
const ACTIVE_BOOTS: &str = "oteryn:item.tibia.i6529";
const AMULET: &str = "oteryn:item.tibia.i3081";
const GOLD: &str = "oteryn:item.tibia.i3031";

#[derive(Clone, Copy)]
enum Scenario {
    Refusals,
    LostExpiry,
    Deadline,
    Conjure,
}

#[test]
fn f_i05_repair_refusals_preserve_item_and_funds() -> TestResult {
    postgres(
        Scenario::Refusals,
        "f_i05_repair_refusals_preserve_item_and_funds",
    )
}

#[test]
fn f_i05_reconnect_replays_a_lost_expiry_once_and_fences_the_old_session() -> TestResult {
    postgres(
        Scenario::LostExpiry,
        "f_i05_reconnect_replays_a_lost_expiry_once_and_fences_the_old_session",
    )
}

#[test]
fn f_i05_soft_boots_keep_custody_at_the_reference_duration_boundary() -> TestResult {
    postgres(
        Scenario::Deadline,
        "f_i05_soft_boots_keep_custody_at_the_reference_duration_boundary",
    )
}

#[test]
fn f_i05_cast_grants_a_decaying_item_and_reloads_its_terminal_form() -> TestResult {
    postgres(
        Scenario::Conjure,
        "f_i05_cast_grants_a_decaying_item_and_reloads_its_terminal_form",
    )
}

fn postgres(scenario: Scenario, name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async move |admin| {
                let h =
                    Harness::create_with_admission_seed(admin, "f_i05_timed", true, false).await?;
                let result = exercise(&h, scenario).await;
                h.cleanup().await?;
                result
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "I05 timed item thread panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn exercise(h: &Harness, scenario: Scenario) -> TestResult {
    prepare_current_session(h).await?;
    let recovery = if matches!(scenario, Scenario::LostExpiry) {
        Some(RecoverySource::start(h).await?)
    } else {
        None
    };
    if matches!(scenario, Scenario::Refusals) {
        h.seed_pvp_target().await?;
    }
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = if matches!(scenario, Scenario::Conjure) {
        conjure_generation(world)?
    } else {
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None)
    };
    let room = pin.qualified_room();
    let active = controller.active().ok_or("active content")?;
    let native = active.native_gameplay().ok_or("native policies")?;
    let conjure = matches!(scenario, Scenario::Conjure);
    let deps = Dependencies::with_content(
        ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            pin.qualified_room().map_revision_digest(),
            if conjure { (2, 11, -7) } else { (2, 0, 7) },
        ),
        if conjure {
            room.clone()
        } else {
            crate::content::qualify_native_entry_room(world).map_err(debug)?
        },
        if conjure {
            native.spell_book().clone()
        } else {
            crate::spell::cast::v1_spell_book().map_err(debug)?
        },
    )?;
    let npc = if conjure {
        None
    } else {
        Some({
            let mut runtime = deps.runtime.lock().await;
            runtime
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            let at = runtime
                .read_actor_position(deps.actor)
                .map_err(debug)?
                .position();
            runtime
                .place_npcs(
                    &NpcPlacementTable {
                        npcs: vec![NpcPlacements {
                            key: "oteryn:npc.aldo".into(),
                            placements: vec![NpcPlacement {
                                floor: -i8::try_from(at.floor)?,
                                x: u16::try_from(at.x + 1)?,
                                y: u16::try_from(at.y)?,
                                direction: MovementFacing::South,
                            }],
                        }],
                    },
                    |_| true,
                    true,
                )
                .map_err(debug)?;
            let aldo = runtime.visible_entities().npcs[0];
            EntityRef {
                identity: aldo.actor.placement_identity(),
                generation: aldo.generation,
            }
        })
    };
    if conjure {
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
    }
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    if conjure {
        owner.rooms = crate::gameplay_transport::composed_test_owner::test_rooms(Some(room), Some(room));
    }
    if let Some(recovery) = &recovery {
        owner.evidence = &recovery.evidence;
    }

    if !conjure {
        deps.initialize(&owner).await;
    }
    let timed = if matches!(scenario, Scenario::LostExpiry) {
        AMULET
    } else {
        ACTIVE_BOOTS
    };
    seed_main_backpack(h, &[(WORN_BOOTS, 1), (GOLD, 1), (timed, 1)]).await?;
    if matches!(scenario, Scenario::Refusals) {
        seed_character_backpack(h, 101, 80, &[(WORN_BOOTS, 1)]).await?;
    }
    let channel = deps.admitted.channel_id;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,$1,$2,4)")
        .bind(sqlx::types::Uuid::from_bytes(*world.as_bytes()))
        .bind(sqlx::types::Uuid::from_bytes(*channel.as_bytes()))
        .execute(&h.pool)
        .await?;
    assert!(
        h.root
            .record_content_activation(
                &crate::durability::content_activation::ContentActivationRequest {
                    world_id: world,
                    channel_id: channel,
                    activation_sequence: pin.activation_sequence(),
                    previous_sequence: None,
                    server_artifact_digest: pin.identity().server_artifact_digest(),
                    client_artifact_digest: pin.identity().client_artifact_digest(),
                    frame_binding_digest: pin.frame_binding().digest(),
                },
            )
            .await?
    );

    let session = deps.admitted.game_session_id;
    let (current, _) =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(session)
            .await?;
    deps.runtime
        .lock()
        .await
        .bind_attacker_lease(deps.actor, session, current.current_character_lease())
        .map_err(debug)?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("current fence")?;
    match scenario {
        Scenario::Deadline => seed_equipped_boots(h).await?,
        Scenario::LostExpiry => seed_last_charge(h).await?,
        Scenario::Refusals | Scenario::Conjure => {}
    }
    match scenario {
        Scenario::Refusals => repair_refusals(&owner, h, &deps, npc.ok_or("Aldo")?, fence).await,
        Scenario::LostExpiry => reconnect(&mut owner, h, &deps, npc.ok_or("Aldo")?, fence).await,
        Scenario::Deadline => deadline(&owner, h, fence).await,
        Scenario::Conjure => cast_and_decay(&mut owner, h, &deps, fence).await,
    }
}

async fn repair_refusals(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    deps: &Dependencies,
    npc: EntityRef,
    fence: crate::durability::character_progression::CurrentCharacterGameplayFence,
) -> TestResult {
    let session = deps.admitted.game_session_id;
    let payload = encode_timed_item_intent(TimedItemIntent {
        action: TimedAction::Repair,
        target: ItemHandle::new(7).ok_or("repair handle")?,
        expected_revision: 0,
        npc: Some(npc),
    })
    .map_err(debug)?;
    let before = snapshot(h).await?;
    for (command_id, target, expected) in [
        (1, None, TimedDisposition::Stale),
        (
            2,
            Some(ItemKey::Instance(id(81))),
            TimedDisposition::Rejected,
        ),
        (
            3,
            Some(ItemKey::Instance(id(71))),
            TimedDisposition::InsufficientFunds,
        ),
        (
            4,
            Some(ItemKey::Instance(id(71))),
            TimedDisposition::Rejected,
        ),
        (
            5,
            Some(ItemKey::Instance(id(71))),
            TimedDisposition::Rejected,
        ),
    ] {
        if command_id == 4 {
            let runtime = deps.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            states
                .apply_creature_damage_native(
                    &runtime,
                    deps.actor,
                    session,
                    u32::MAX,
                    crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                        owner.owner_now().get(),
                    ),
                )
                .ok_or("lethal hit")?;
            assert!(states.is_dead(deps.actor));
        }
        if command_id == 5 {
            owner.states.spell_states.lock().await.deaths.clear();
            let mut runtime = deps.runtime.lock().await;
            runtime.retire_owner_cycle();
            assert!(runtime.owner_fence().is_err());
        }
        let reply = owner
            .timed_item(
                deps.actor,
                UseCommand {
                    game_session_id: session,
                    command_id,
                    item_fence: Some(fence.item_fence()),
                },
                &payload,
                target,
            )
            .await
            .ok_or("repair refusal reply")?;
        assert_eq!(
            decode_timed_item_result(&reply).map_err(debug)?,
            TimedItemResult::refused(expected),
            "repair command {command_id}"
        );
        assert_eq!(snapshot(h).await?, before, "repair command {command_id}");
    }
    Ok(())
}

async fn snapshot(h: &Harness) -> TestResult<(serde_json::Value, i64, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT jsonb_agg(to_jsonb(i) ORDER BY item_instance_id)
                  FROM game_item_instances i WHERE definition_production_key IN ($1, $2)),
                (SELECT count(*) FROM game_item_timed_states),
                (SELECT count(*) FROM game_item_timed_state_writes),
                (SELECT count(*) FROM game_item_fee_burns),
                (SELECT COALESCE(sum(balance), 0)::bigint FROM game_account_bank_balances)",
    )
    .bind(WORN_BOOTS)
    .bind(GOLD)
    .fetch_one(&h.pool)
    .await?)
}

// Setup only. All duration writes and reads use the production owners.
async fn seed_equipped_boots(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let boots = sqlx::types::Uuid::from_bytes(id(73));
    let character = sqlx::types::Uuid::from_bytes(id(41));
    sqlx::query("DELETE FROM game_item_container_entries WHERE item_instance_id=$1")
        .bind(boots)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES($1,1)")
        .bind(character)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_character_equipment_slots(character_id,slot,item_instance_id,world_id,placed_transaction_id) VALUES($1,4,$2,$3,$4)")
        .bind(character).bind(boots)
        .bind(sqlx::types::Uuid::from_bytes(id(42)))
        .bind(sqlx::types::Uuid::from_bytes(id(74)))
        .execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

// Setup only. The expiry of this last charge is written by the production owner.
async fn seed_last_charge(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_timed_states(item_instance_id,charges,state_revision) VALUES($1,1,1)")
        .bind(sqlx::types::Uuid::from_bytes(id(73)))
        .execute(&mut *tx).await?;
    // The join of the resumed session reads the equipment, which every admission creates.
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES($1,1)")
        .bind(sqlx::types::Uuid::from_bytes(id(41)))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// Lifecycle, stored charges and revision, write count and backpack custody of the amulet.
async fn amulet_row(h: &Harness) -> TestResult<(i16, Option<i32>, String, i64, bool)> {
    Ok(sqlx::query_as(
        "SELECT i.lifecycle,t.charges,t.state_revision::text,
                (SELECT count(*) FROM game_item_timed_state_writes w WHERE w.item_instance_id=i.item_instance_id),
                EXISTS(SELECT 1 FROM game_item_container_entries e WHERE e.item_instance_id=i.item_instance_id)
         FROM game_item_instances i JOIN game_item_timed_states t USING(item_instance_id)
         WHERE i.item_instance_id=$1",
    )
    .bind(sqlx::types::Uuid::from_bytes(id(73)))
    .fetch_one(&h.pool)
    .await?)
}

async fn expiry_row(h: &Harness) -> TestResult<(String, Option<i64>, String, i64, Option<i16>)> {
    Ok(sqlx::query_as(
        "SELECT i.definition_production_key,t.remaining_ms,t.state_revision::text,
                (SELECT count(*) FROM game_item_timed_state_writes w WHERE w.item_instance_id=i.item_instance_id),
                e.slot
         FROM game_item_instances i JOIN game_item_timed_states t USING(item_instance_id)
         LEFT JOIN game_character_equipment_slots e USING(item_instance_id)
         WHERE i.item_instance_id=$1",
    )
    .bind(sqlx::types::Uuid::from_bytes(id(73)))
    .fetch_one(&h.pool)
    .await?)
}

async fn reconnect(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    deps: &Dependencies,
    npc: EntityRef,
    fence: crate::durability::character_progression::CurrentCharacterGameplayFence,
) -> TestResult {
    let session = deps.admitted.game_session_id;
    let admitted = AdmittedSession {
        item_fence: Some(fence.item_fence()),
        first_entry: FirstEntryOutcome::Positioned,
        continuity: SessionContinuity {
            selected_capabilities:
                crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                    crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
                    &[
                        4,
                        6,
                        12,
                        oteryn_protocol_oteryn::timed_item::CAPABILITY_TIMED_ITEM_V1,
                    ],
                )
                .ok_or("timed item capability selection")?,
            ..SessionContinuity::FRESH
        },
        ..deps.admitted
    };
    // A use expires an item by its last charge; an item without charges ends by the owner
    // clock only, so its use is refused.
    let payload = encode_timed_item_intent(TimedItemIntent {
        action: TimedAction::Use,
        target: ItemHandle::new(7).ok_or("amulet handle")?,
        expected_revision: 1,
        npc: None,
    })
    .map_err(debug)?;
    let (stream, reference) = reserve(owner, &admitted, &payload)?;
    let command = UseCommand {
        game_session_id: session,
        command_id: reference.command_id().get(),
        item_fence: admitted.item_fence,
    };
    let reply = crate::gameplay_transport::timed_item::TIMED_ITEM_LOST_ACK
        .scope(
            (),
            owner.timed_item(
                deps.actor,
                command,
                &payload,
                Some(ItemKey::Instance(id(73))),
            ),
        )
        .await;
    assert!(
        reply.is_none(),
        "the first connection lost the committed expiry reply"
    );
    let expired = (2, Some(1), "1".to_owned(), 1, false);
    assert_eq!(amulet_row(h).await?, expired);
    // The first route lost its reply after issuing the write. Record the same
    // unresolved delivery state as the framed connection at transport loss.
    let ingress = &owner.states.command_ingress;
    ingress.record_write(
        reference,
        crate::gameplay_transport::session_ingress::WriteState::IssuedUnknown,
    );
    ingress.wait_for_use_receipt(reference);
    drop(stream);
    owner.root.await_ready().await?;
    assert_eq!(
        owner
            .lose_control_for_cause(admitted, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded,
    );
    use crate::gameplay_transport::resume::{PREPARE_TEST_BARRIER, PrepareTestBarrier};
    let barrier = std::sync::Arc::new(PrepareTestBarrier {
        pause_before_house_placement: true,
        ..PrepareTestBarrier::default()
    });
    let resumed = PREPARE_TEST_BARRIER.scope(
        barrier.clone(),
        resume_replay_command(
            owner,
            admitted,
            reference,
            oteryn_protocol_oteryn::timed_item::COMMAND_TYPE_TIMED_ITEM_INTENT,
            &payload,
            admitted.continuity.server_sequence,
        ),
    );
    let ticking = async {
        barrier.ready.notified().await;
        owner.tick_timed_items().await;
        let row = amulet_row(h).await;
        barrier.release.notify_one();
        assert_eq!(row?, expired);
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let ((), (resumed, replay)) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::try_join!(ticking, resumed)
    })
    .await??;
    assert_ne!(resumed.item_fence, admitted.item_fence);
    assert_eq!(
        decode_timed_item_result(&replay).map_err(debug)?,
        TimedItemResult {
            disposition: TimedDisposition::Ok,
            revision: 1,
            retired: true,
            ..TimedItemResult::refused(TimedDisposition::Ok)
        },
    );
    let repair = encode_timed_item_intent(TimedItemIntent {
        action: TimedAction::Repair,
        target: ItemHandle::new(8).ok_or("worn pair handle")?,
        expected_revision: 0,
        npc: Some(npc),
    })
    .map_err(debug)?;
    let before = snapshot(h).await?;
    let stale = owner
        .timed_item(
            deps.actor,
            UseCommand {
                command_id: reference.command_id().get() + 1,
                ..command
            },
            &repair,
            Some(ItemKey::Instance(id(71))),
        )
        .await
        .ok_or("stale session reply")?;
    assert_eq!(
        decode_timed_item_result(&stale).map_err(debug)?,
        TimedItemResult::refused(TimedDisposition::Rejected)
    );
    owner.clock_origin -= Duration::from_secs(61);
    owner.tick_timed_items().await;
    assert_eq!(amulet_row(h).await?, expired);
    assert_eq!(snapshot(h).await?, before);
    Ok(())
}

async fn deadline(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    fence: crate::durability::character_progression::CurrentCharacterGameplayFence,
) -> TestResult {
    // Crystal 201189f8 data/items/items.xml:11083–11093 and
    // https://tibia.fandom.com/wiki/Soft_Boots give four hours of equipped wear.
    const FULL_MS: u64 = 4 * 60 * 60 * 1000;
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native timed item data")?;
    let definition = crate::durability::item_mint::TypedDefinitionRef {
        family: "Item".into(),
        production_key: ACTIVE_BOOTS.into(),
        revision_ref: "definition-r1".into(),
    };
    let (definition, target) = crate::gameplay_transport::timed_item::facts(native, &definition)
        .ok_or("soft boots duration")?;
    assert_eq!(definition.full.remaining_ms(), Some(FULL_MS));
    let permit = owner.spell_lane_permit().await?;
    for (tag, elapsed, expected) in [
        (
            90,
            FULL_MS - 1,
            (ACTIVE_BOOTS.to_owned(), Some(1), "1".into(), 1, Some(4)),
        ),
        (92, 1, (WORN_BOOTS.to_owned(), None, "2".into(), 2, Some(4))),
    ] {
        let revision = u64::from(tag == 92);
        let result = owner
            .root
            .commit_timed_action(
                owner.character,
                owner.holder,
                fence,
                TimedRequest {
                    transaction_id: id(tag),
                    event_id: id(tag + 1),
                    binding: [tag; 32],
                    content_digest: native.source_digest(),
                    item: id(73),
                    expected_revision: revision,
                    definition: definition.clone(),
                    target: target.clone(),
                    operation: TimedOperation::Advance(elapsed),
                    occurred_at_unix_ms: crate::gameplay_transport::npc_trade_command::unix_ms_now(
                    ),
                },
            )
            .await
            .map_err(debug)?;
        assert_eq!(result.disposition, TimedDisposition::Ok);
        assert_eq!(result.revision, revision + 1);
        assert_eq!(expiry_row(h).await?, expected);
    }
    drop(permit);
    Ok(())
}

fn conjure_generation(
    world: WorldId,
) -> TestResult<(
    crate::content::ContentActivationController,
    crate::content::NativeEntryContentPin,
)> {
    use sha2::{Digest, Sha256};
    let digest = |bytes: &[u8]| {
        Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    };
    let mut input = super::death_ml_loss_composed_fixtures::production_input_with_source(
        "content-1",
        Some(include_bytes!(
            "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
        )),
    )?;
    // Supply a test-only grant through the real authored cast pipeline. The pot
    // and both successor definitions come from the unchanged native item data.
    let mut catalog: serde_json::Value = serde_json::from_slice(&input.catalog.bytes)?;
    let arrow_call = catalog["bundles"]
        .as_array_mut()
        .ok_or("spell bundles")?
        .iter_mut()
        .find(|entry| entry["bundle"]["spell"]["name"] == "Arrow Call")
        .ok_or("Arrow Call fixture")?;
    let pot = serde_json::json!({
        "family": "Item",
        "key": "oteryn:item.tibia.i324",
        "revision": "definition-r1",
    });
    let conjure = &mut arrow_call["bundle"]["spell"]["execution"]["conjure"];
    conjure["count"] = 1.into();
    conjure["result"] = pot.clone();
    arrow_call["catalog"]["definitions"] = serde_json::json!([pot]);
    input.catalog.bytes = serde_json::to_vec(&catalog)?;
    input.catalog.sha256 = digest(&input.catalog.bytes);
    let mut selection: serde_json::Value = serde_json::from_slice(&input.source_selection.bytes)?;
    selection["catalog_sha256"] = serde_json::json!(&input.catalog.sha256);
    input.source_selection.bytes = serde_json::to_vec(&selection)?;
    input.source_selection.sha256 = digest(&input.source_selection.bytes);
    crate::content::native_gameplay::test_support::try_activate_input(world, &input).map_err(debug)
}

async fn cast_and_decay(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    deps: &Dependencies,
    fence: crate::durability::character_progression::CurrentCharacterGameplayFence,
) -> TestResult {
    use crate::durability::character_build::{
        BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
    };
    use crate::gameplay_transport::capabilities::{
        BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
    };
    use oteryn_protocol_oteryn::actor_spell::{
        COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT, SpellCastDisposition, SpellCastIntent,
        SpellTarget, decode_spell_cast_result, encode_spell_cast_intent,
    };
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native content")?;
    let formula = native.training_formula().ok_or("owned build formula")?;
    let build =
        convert_vocation(formula, &DurableBuildState::default(), "paladin").map_err(debug)?;
    owner
        .root
        .commit_character_build(
            owner.character,
            owner.holder,
            fence,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                before: DurableBuildState::default(),
                after: build.clone(),
                pruned_stance: None,
            },
            formula,
        )
        .await
        .map_err(debug)?;
    let level = owner
        .root
        .read_character_progression(owner.character, fence.character_id)
        .await?
        .ok_or("durable caster progression")?
        .level;
    let session = deps.admitted.game_session_id;
    {
        let runtime = deps.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        states
            .initialize(
                &runtime,
                deps.actor,
                session,
                crate::spell::cast::CharacterCastFacts {
                    vocation: crate::spell::Vocation::Paladin,
                    level,
                    max_mana: 2000,
                    ..crate::gameplay_transport::actor_spell::tests::FACTS
                },
                (0, 0),
                owner.owner_now(),
            )
            .ok_or("paladin caster")?;
        assert!(states.load_owned_build(&runtime, deps.actor, session, &build));
        states
            .get_mut(&runtime, deps.actor, session)
            .ok_or("paladin caster")?
            .enable_owned_training(&build, formula)
            .map_err(debug)?;
    }
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES($1,1)")
        .bind(sqlx::types::Uuid::from_bytes(id(41)))
        .execute(&h.pool)
        .await?;
    let spell = (1..=u32::try_from(native.spell_book().source_len())?)
        .filter_map(std::num::NonZeroU32::new)
        .find(|index| {
            native
                .spell_book()
                .source_indexed(*index)
                .is_some_and(|(spell, enabled)| {
                    enabled
                        && matches!(
                            spell.execution,
                            crate::spell::Execution::Conjure {
                                result: 324,
                                count: 1,
                                ..
                            }
                        )
                })
        })
        .ok_or("decaying grant spell")?;
    let mut admitted = AdmittedSession {
        item_fence: Some(fence.item_fence()),
        first_entry: FirstEntryOutcome::Positioned,
        continuity: SessionContinuity {
            selected_capabilities: SelectedCapabilities::select(
                BUNDLE_WORLD_OFFERED_CAPABILITIES,
                &[4, 6],
            )
            .ok_or("spell and inventory capabilities")?,
            ..SessionContinuity::FRESH
        },
        ..deps.admitted
    };
    assert!(
        crate::gameplay_transport::AdmissionRetryBudget::for_root(&session, owner.root)
            .retry_until(async || owner.ensure_source_map_initialized().await)
            .await,
        "initialize source map for cast"
    );
    let intent = encode_spell_cast_intent(&SpellCastIntent {
        spell,
        target: SpellTarget::None,
        aim_at_target: false,
    });
    let (results, _) = super::parameter_spell_fixtures::exchange(
        owner,
        &mut admitted,
        &[(COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT, intent)],
        false,
        false,
    )
    .await?;
    let [(status, bytes)] = results.as_slice() else {
        return Err(format!("expected a single cast reply, got {results:?}").into());
    };
    assert_eq!(*status, oteryn_protocol_oteryn::CommandStatus::Accepted);
    assert_eq!(
        decode_spell_cast_result(bytes).map_err(debug)?,
        SpellCastDisposition::Cast
    );
    let item: sqlx::types::Uuid = sqlx::query_scalar(
        "SELECT i.item_instance_id FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id)
         WHERE i.definition_production_key='oteryn:item.tibia.i324' AND i.quantity=1 AND i.lifecycle=1",
    ).fetch_one(&h.pool).await?;
    let stages: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT s.definition_production_key,s.target_production_key,s.expires_at_unix_ms-r.occurred_at_unix_ms
         FROM game_spell_field_temporal_schedules s JOIN game_spell_item_receipts r ON r.transaction_id=s.source_transaction_id
         WHERE s.item_instance_id=$1 ORDER BY s.source_stage",
    ).bind(item).fetch_all(&h.pool).await?;
    // Crystal 201189f8 data/items/items.xml:573–578 and :613–618.
    assert_eq!(
        stages,
        [
            (
                "oteryn:item.tibia.i324".into(),
                "oteryn:item.tibia.i330".into(),
                72_000_000
            ),
            (
                "oteryn:item.tibia.i330".into(),
                "oteryn:item.tibia.i306".into(),
                144_000_000
            ),
        ]
    );
    let custody = |key: &'static str, writes: i64| async move {
        let row: (String, i64, sqlx::types::Uuid, i64) = sqlx::query_as(
            "SELECT i.definition_production_key,i.quantity,e.parent_item_instance_id,
                    (SELECT count(*) FROM game_spell_field_temporal_receipts r WHERE r.item_instance_id=i.item_instance_id)
             FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id)
             WHERE i.item_instance_id=$1 AND i.lifecycle=1",
        ).bind(item).fetch_one(&h.pool).await?;
        assert_eq!(
            row,
            (key.into(), 1, sqlx::types::Uuid::from_bytes(id(70)), writes)
        );
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    custody("oteryn:item.tibia.i324", 0).await?;
    // Age each persisted deadline independently in the disposable database so
    // the real wall-clock drain can observe a due stage without a twenty-hour wait.
    for (stage, key) in [
        (1_i32, "oteryn:item.tibia.i330"),
        (2_i32, "oteryn:item.tibia.i306"),
    ] {
        let mut aging = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *aging)
            .await?;
        let changed = sqlx::query(
            "UPDATE game_spell_field_temporal_schedules SET expires_at_unix_ms=source_stage+1
             WHERE item_instance_id=$1 AND source_stage=$2",
        )
        .bind(item)
        .bind(stage)
        .execute(&mut *aging)
        .await?;
        assert_eq!(changed.rows_affected(), 1);
        aging.commit().await?;
        owner.clock_origin -= Duration::from_secs(2);
        owner.drain_source_item_deadlines().await;
        custody(key, i64::from(stage)).await?;
    }
    let terminal = native
        .item_index()
        .ok_or("item index")?
        .definition_ref("Item", "oteryn:item.tibia.i306", "definition-r1")
        .ok_or("empty flower pot definition")?;
    let (actor, _) = super::corpse_decay_fixtures::restart_rat_session(owner, h, session).await?;
    let visible = owner
        .observe_character_inventory(actor, session)
        .await
        .ok_or("reloaded inventory")?;
    let visible_pot = visible
        .entries
        .iter()
        .find(|entry| entry.key == ItemKey::Instance(*item.as_bytes()))
        .ok_or("reloaded pot")?;
    assert_eq!(visible_pot.item_definition_ref, terminal);
    assert_eq!(visible_pot.count.get(), 1);
    custody("oteryn:item.tibia.i306", 2).await?;
    Ok(())
}
