use super::e2e_eqp_wire::*;
use super::{
    Dependencies, TestResult,
    death_ml_loss_composed_fixtures::{current_fence, production_generation_with_pin},
    fixture::{Harness, debug, id},
    house_transfer_fixtures::{RecoverySource, prepare_owned_session},
    item_look_fixtures::seed_main_backpack,
    kill_reward_e2e_fixtures::scenario_thread,
    prepare_current_session,
};
use crate::gameplay_transport::connection::{FirstEntryOutcome, IDLE_LIVENESS, serve_admitted};
use oteryn_protocol_oteryn::{CommandStatus, hotkey_equip, item_view as items};
use std::time::{Duration, Instant};

const SWORD: &str = "oteryn:item.tibia.i3264";
pub(super) const RING: &str = "oteryn:item.tibia.i3052";
const BAG: &str = "oteryn:item.tibia.i2854";
pub(super) const GOLD: &str = "oteryn:item.tibia.i3031";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Case {
    Hotkey,
    Container,
    Ring,
}

pub(super) fn run(case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    eprintln!("EQP start case={case:?} elapsed_ms=0");
    let result = scenario_thread::run_async(async move |admin| {
        tokio::time::timeout(Duration::from_secs(120), exercise(admin, case)).await?
    });
    eprintln!(
        "EQP end case={case:?} elapsed_ms={}",
        start.elapsed().as_millis()
    );
    result
}

async fn exercise(admin: String, case: Case) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, "eqp_continuity", true, false).await?;
    if case == Case::Ring {
        prepare_owned_session(&h).await?;
    } else {
        prepare_current_session(&h).await?;
    }
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = {
        // Match node boot's bounded recovery pass for the cold spell-item chain scan.
        let _boot = h.root.boot_pass_deadline(Duration::from_secs(15));
        h.root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?
    };
    let recovery = RecoverySource::start(&h).await?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = production_generation_with_pin(world, "content-1")?;
    let active = controller.active().ok_or("active generation")?;
    let index = active
        .native_gameplay()
        .and_then(|native| native.item_index())
        .ok_or("item index")?;
    let frame = pin.frame_binding().digest();
    let room = pin.qualified_room().clone();
    let deps = Dependencies::with_content(
        pin.into_channel_pin(),
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    deps.runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(active);
    owner.evidence = &recovery.evidence;
    deps.initialize(&owner).await;
    let mut admitted = deps.admitted;
    let (current, _) =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?;
    let fence = current_fence(&owner, admitted.game_session_id).await?;
    deps.runtime
        .lock()
        .await
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            current.current_character_lease(),
        )
        .map_err(debug)?;
    admitted.item_fence = Some(fence.item_fence());
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities = select_capabilities()?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(active.identity().server_artifact_digest().as_slice())
        .bind(active.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;

    let key = match case {
        Case::Hotkey | Case::Container => SWORD,
        Case::Ring => RING,
    };
    seed_main_backpack(&h, &[(key, 1), (BAG, 1), (GOLD, 37)]).await?;
    let before = durable(&h.pool, admitted.game_session_id).await?;
    assert_eq!(before.placement, (1, 0, 0));
    let definition = index
        .definition_ref("Item", key, "definition-r1")
        .ok_or("item definition")?;
    let bag_definition = index
        .definition_ref("Item", BAG, "definition-r1")
        .ok_or("bag definition")?;
    let gold_definition = index
        .definition_ref("Item", GOLD, "definition-r1")
        .ok_or("gold definition")?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let serve = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS);
        let (end, lost_ack) = match case {
            Case::Hotkey => {
                crate::durability::character_equipment::with_lost_equipment_move_ack(serve).await
            }
            Case::Container => lose_container_commit_ack(&h.pool, serve).await?,
            Case::Ring => (serve.await, false),
        };
        drop(server);
        assert_eq!(lost_ack, case != Case::Ring, "COMMIT fault reached");
        disconnected(end, "original")
    };
    let driving = async {
        let inventory = read_inventory_snapshot(&mut client).await?;
        assert_inventory(&inventory, gold_definition, definition, 1, 0);
        let (kind, payload) = if case == Case::Container {
            let item = inventory
                .entries
                .iter()
                .find(|item| item.item_definition_ref == definition)
                .ok_or("sword handle")?;
            let bag = inventory
                .entries
                .iter()
                .find(|item| item.item_definition_ref == bag_definition)
                .ok_or("bag handle")?;
            (
                items::COMMAND_TYPE_ITEM_MOVE_INTENT,
                items::encode_item_move_intent_for(
                    &items::ItemMoveIntent {
                        source: item.handle,
                        destination: items::ItemMoveDestination::Container(bag.handle, None),
                    },
                    items::ItemMoveSelection {
                        container_tree: true,
                        equip_drop: true,
                        ..Default::default()
                    },
                )
                .map_err(debug)?,
            )
        } else {
            (
                hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP,
                hotkey_equip::Request { definition }.encode().to_vec(),
            )
        };
        let ordinal = admitted.continuity.next_command_id;
        send_command(
            &mut client,
            admitted.continuity.connection_generation,
            ordinal,
            kind,
            &payload,
        )
        .await?;
        if case == Case::Ring {
            let reply = read_result(
                &mut client,
                admitted.continuity.connection_generation,
                ordinal,
                CommandStatus::Accepted,
            )
            .await?;
            assert_eq!(
                reply,
                items::encode_item_move_result(items::ItemMoveOutcome::Moved).map_err(debug)?
            );
            tokio::io::AsyncWriteExt::shutdown(&mut client).await?;
        }
        assert_no_result(&mut client, ordinal).await?;
        Ok::<_, Box<dyn std::error::Error>>((kind, payload))
    };
    let (lost, (kind, payload)) = tokio::try_join!(serving, driving)?;
    let committed = durable(&h.pool, admitted.game_session_id).await?;
    let placement = if case == Case::Container {
        (0, 1, 0)
    } else {
        (0, 0, 1)
    };
    assert_eq!(committed.placement, placement);
    assert_eq!(before.gold, 37);
    assert_eq!(before.equipment_revision, 1);
    assert_eq!(before.bag_occupancy, (3, 0));
    assert_eq!(before.move_capacity, None);
    assert_eq!(
        committed.unchanged_values, before.unchanged_values,
        "move/equip charges no gold and reserves no inbox entries"
    );
    assert_eq!(
        committed.equipment_revision,
        before.equipment_revision + i64::from(case != Case::Container)
    );
    assert_eq!(
        committed.bag_occupancy,
        (
            before.bag_occupancy.0 - 1,
            i64::from(case == Case::Container)
        )
    );
    let native = active.native_gameplay().ok_or("native item rules")?;
    let bag = crate::durability::item_mint::TypedDefinitionRef {
        family: "Item".into(),
        production_key: BAG.into(),
        revision_ref: "definition-r1".into(),
    };
    let bag_facts =
        crate::gameplay_transport::item_ref_admission::generation_item_facts(native, &bag)
            .map_err(debug)?;
    let capacity = i16::try_from(
        bag_facts
            .container_capacity
            .ok_or("destination capacity")?
            .min(20),
    )?;
    assert_eq!(
        committed.move_capacity,
        (case == Case::Container).then_some(capacity),
        "durable destination capacity"
    );
    assert_eq!(
        committed.audit["item"], before.audit["item"],
        "ordinary custody transfers write zero game_item_audit_outbox rows"
    );
    let equipment_audits = |rows: &Durable| rows.audit["equipment"].as_array().map(Vec::len);
    assert_eq!(equipment_audits(&before), Some(0));
    assert_eq!(
        equipment_audits(&committed),
        Some(usize::from(case != Case::Container))
    );
    assert_eq!((committed.gold, committed.instances), (37, 1));
    let expected_receipts = if case == Case::Container {
        (0, 1)
    } else {
        (1, 0)
    };
    assert_eq!(committed.receipts, expected_receipts);
    let ordinal = admitted.continuity.next_command_id;
    let reference = command_ref(lost, ordinal)?;
    if case != Case::Ring {
        assert!(
            owner
                .states
                .command_ingress
                .pending_reconciliation(reference)
        );
    }
    if case == Case::Ring {
        super::e2e_eqp_restart::exercise(
            &h,
            &deps,
            owner,
            lost,
            (
                &recovery,
                &Replay {
                    ordinal,
                    kind,
                    payload: &payload,
                    target: None,
                },
            ),
            (gold_definition, definition),
            committed,
        )
        .await?;
    } else {
        publish_loss(&owner, lost).await?;
        assert_eq!(durable(&h.pool, admitted.game_session_id).await?, committed);
        let original = Replay {
            ordinal,
            kind,
            payload: &payload,
            target: (case == Case::Container).then_some((bag_definition, definition)),
        };
        let token = refuse_resume(&h, &owner, lost, 72, true).await?;
        assert!(
            owner
                .states
                .command_ingress
                .pending_reconciliation(reference)
        );
        assert_eq!(durable(&h.pool, admitted.game_session_id).await?, committed);
        let (_, inventory, replay) =
            signed_successor(&h.pool, &owner, lost, (72, &token), &original).await?;
        let expected =
            items::encode_item_move_result(items::ItemMoveOutcome::Moved).map_err(debug)?;
        assert_eq!(replay, expected, "exact successful response bytes");
        assert_inventory(
            &inventory,
            gold_definition,
            definition,
            0,
            u32::from(case == Case::Hotkey),
        );
        assert_eq!(durable(&h.pool, admitted.game_session_id).await?, committed);
        assert!(
            owner
                .states
                .command_ingress
                .original_terminalized(reference)
        );
    }
    eprintln!("EQP assertions completed case={case:?}");
    drop(authority);
    drop(seal);
    h.cleanup().await
}
