//! Q02: bind the item observed in a nested carried bag, equip over the wire, and reload its custody.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, item_look_fixtures, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::{
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    connection::{FirstEntryOutcome, IDLE_LIVENESS, serve_admitted},
    item_fence_of,
    tcp_tls::{read_frame, write_frame},
};
use oteryn_client_ui::hotkey_equip::{HotkeyEquipPanel, apply_result, assign, control_request};
use oteryn_protocol_oteryn::{
    self as wire,
    container_tree::CAPABILITY_CONTAINER_TREE_V1,
    hotkey_equip::{CAPABILITY_HOTKEY_EQUIP_CARRIED_V1, CAPABILITY_HOTKEY_EQUIP_V1},
    item_view::{CAPABILITY_ITEM_EQUIP_DROP_V1, CAPABILITY_ITEM_VIEW_MOVE_V1, EquipmentSlot},
    world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
};
use oteryn_session::{
    Admission, ItemHandle, ItemMoveOutcome, Session,
    container_tree::{ContainerView, ContainerViewIntent, ContainerViewOutcome},
};
use std::{
    cell::RefCell,
    fmt::Write as _,
    pin::Pin,
    task::{Context, Poll},
    time::Duration,
};
use tokio::io::{AsyncRead, AsyncWrite, DuplexStream, ReadBuf};

const SWORD: &str = "oteryn:item.tibia.i3264";
const BAG: &str = "oteryn:item.tibia.i2854";

#[test]
fn q02_carried_equip_postgres() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("q02-carried-equip", scenario)
}

fn scenario() -> TestResult {
    // The shared runner returns Ok(()) when the PostgreSQL admin route is absent.
    run(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "q02_carried_equip", true, false).await?;
        let fresh = prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world,
                "content-1",
            )?;
        let generation = controller.active().ok_or("active content")?;
        let index = generation
            .native_gameplay()
            .and_then(|native| native.item_index())
            .ok_or("item index")?;
        let sword_revision = index.revision(SWORD).ok_or("sword revision")?;
        let definition = index
            .definition_ref("Item", SWORD, sword_revision)
            .ok_or("sword definition")?;
        let frame_digest = pin.frame_binding().digest();
        let start = pin.entry_start();
        let room = pin.qualified_room().clone();
        let deps = Dependencies::with_content(
            pin.into_channel_pin(),
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        deps.runtime
            .lock()
            .await
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: start.x,
                    y: start.y,
                    floor: -start.floor,
                },
            )
            .map_err(debug)?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(generation);
        deps.initialize(&owner).await;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice())
            .bind(frame_digest.as_slice()).execute(&h.pool).await?;
        seed_placement(&h, sword_revision).await?;
        let current = FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(deps.admitted.game_session_id)
            .await?
            .0;
        let mut admitted = deps.admitted;
        let fence = item_fence_of(current).ok_or("item fence")?;
        deps.bind_lease(fence).await?;
        h.root
            .initialize_admission_equipment(
                &authority,
                &h.node,
                &fence,
                generation.identity().server_artifact_digest(),
                fresh.operation(),
            )
            .await
            .map_err(debug)?;
        admitted.item_fence = Some(fence);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let supported = &[
            CAPABILITY_ITEM_VIEW_MOVE_V1,
            CAPABILITY_WORLD_SPATIAL_ENTITIES,
            CAPABILITY_ITEM_EQUIP_DROP_V1,
            CAPABILITY_CONTAINER_TREE_V1,
            CAPABILITY_HOTKEY_EQUIP_V1,
            CAPABILITY_HOTKEY_EQUIP_CARRIED_V1,
        ];
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, supported)
                .ok_or("bundle capability selection")?;

        let (mut server, stream) = tokio::io::duplex(1 << 20);
        let bytes = RefCell::new(Vec::new());
        let sent = RefCell::new(Vec::new());
        let serving = async {
            let bootstrap = read_frame(&mut server).await?;
            assert_eq!(
                wire::decode_wire_envelope(&bootstrap)
                    .map_err(debug)?
                    .message_type(),
                wire::MessageType::ClientBootstrap
            );
            // Start from the harness's committed admission, then use the production serve loop.
            let accepted = wire::encode_server_accepted(&wire::ServerAcceptedValue {
                game_session_id: admitted.game_session_id,
                world_id: admitted.world_id,
                channel_id: admitted.channel_id,
                connection_generation: admitted.continuity.connection_generation,
                current_server_sequence: admitted.continuity.server_sequence,
                next_command_id: admitted.continuity.next_command_id,
                schema_revision: 1,
                selected_capabilities: admitted.continuity.selected_capabilities.as_slice(),
            })
            .map_err(debug)?;
            write_frame(&mut server, &accepted).await?;
            let end = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
            Ok::<_, Box<dyn std::error::Error>>(end)
        };
        let driving = async {
            let mut session = Session::admit(
                Capture {
                    stream,
                    bytes: &bytes,
                    sent: &sent,
                },
                Admission {
                    appearance_items: None,
                    schema_revision: 1,
                    character_id: wire::CharacterId::decode(&id(41)).map_err(debug)?,
                    admission_material: b"committed Q02 fixture admission",
                    client_build_id: "q02-carried-equip",
                    supported_capabilities: supported,
                    deadline: Duration::from_secs(10),
                },
            )
            .await?;
            assert!(session.is_selected(CAPABILITY_HOTKEY_EQUIP_CARRIED_V1));
            let inventory = session.inventory().ok_or("initial inventory")?;
            assert!(inventory.equipment.is_empty());
            assert!(
                inventory
                    .entries
                    .iter()
                    .all(|item| item.item_definition_ref != definition)
            );
            let main = inventory.main_backpack.ok_or("main backpack")?.handle;
            let admission = bytes.take();
            sent.take();
            open(&mut session, main).await?;
            let bag = view(&session, main)?
                .entries
                .first()
                .ok_or("carried bag")?
                .handle;
            let main_open = bytes.take();
            let main_request = sent.take();
            open(&mut session, bag).await?;
            let nested = view(&session, bag)?;
            assert_eq!(nested.parent_handle, Some(main));
            assert_eq!(nested.entries.len(), 1);
            let sword = nested.entries[0];
            assert_eq!(sword.item_definition_ref, definition);
            let bag_open = bytes.take();
            let bag_request = sent.take();

            let mut panel = HotkeyEquipPanel {
                selected: session.is_selected(CAPABILITY_HOTKEY_EQUIP_V1),
                smart_active: session.is_selected(CAPABILITY_HOTKEY_EQUIP_CARRIED_V1),
                items: vec![sword.item_definition_ref.get()],
                ..Default::default()
            };
            assert!(assign(&mut panel, 0, sword.item_definition_ref.get()));
            panel.item_definition = panel.bindings[0].ok_or("F1 binding")?.get();
            let command = control_request(&mut panel).ok_or("F1 request")?;
            let reply = session
                .gated_command(command.capability, command.command_type, &command.payload)
                .await?;
            assert_eq!(reply.status, wire::CommandStatus::Accepted);
            apply_result(&mut panel, &reply);
            assert_eq!(
                panel.outcome,
                Some(ItemMoveOutcome::Moved),
                "{:?}",
                panel.feedback
            );

            while !session.inventory().is_some_and(|inventory| {
                inventory.equipment.iter().any(|entry| {
                    entry.slot == EquipmentSlot::RightHand
                        && entry.item.item_definition_ref == definition
                })
            }) || !view(&session, bag)?.entries.is_empty()
            {
                session.wait_for_events(Duration::from_secs(3)).await?;
            }
            let equipped = bytes.take();
            Ok::<_, Box<dyn std::error::Error>>([
                admission,
                main_request,
                main_open,
                bag_request,
                bag_open,
                sent.take(),
                equipped,
            ])
        };
        let (end, transcript) = tokio::time::timeout(Duration::from_secs(30), async {
            tokio::try_join!(serving, driving)
        })
        .await??;
        assert!(
            matches!(
                end,
                crate::gameplay_transport::connection::ConnectionEnd::AdmittedThenDisconnected(_)
            ),
            "{end:?}"
        );

        drop(owner);
        let mut reloaded = deps.owner(&h, &authority);
        reloaded.active_generation = Some(generation);
        let equipment = crate::gameplay_transport::equipment_move::read_current_equipment(
            &reloaded,
            admitted.game_session_id,
        )
        .await
        .ok_or("durable equipment reload")?;
        assert_eq!(equipment.items.len(), 1);
        assert_eq!(equipment.items[0].item_instance_id, id(100));
        assert_eq!(
            wire::item_view::wire_slot(equipment.items[0].slot),
            Some(EquipmentSlot::RightHand)
        );
        let custody: (i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_item_nested_entries WHERE item_instance_id=encode($1,'hex')::uuid),
                    (SELECT count(*) FROM game_equipment_nested_removals WHERE item_instance_id=encode($1,'hex')::uuid
                       AND parent_item_instance_id=encode($2,'hex')::uuid AND character_id=encode($3,'hex')::uuid)"
        ).bind(id(100).as_slice()).bind(id(71).as_slice()).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(custody, (0, 1));

        // Optional regeneration of the native replay fixture from the proven journey.
        if let Some(path) = std::env::var_os("OTERYN_Q02_CAPTURE") {
            let mut capture = format!("definition={}\n", definition.get());
            for (name, bytes) in [
                "admission",
                "main_request",
                "main_open",
                "bag_request",
                "bag_open",
                "equip_request",
                "equipped",
            ]
            .into_iter()
            .zip(transcript)
            {
                write!(capture, "{name}=")?;
                for byte in bytes {
                    write!(capture, "{byte:02x}")?;
                }
                capture.push('\n');
            }
            std::fs::write(path, capture)?;
        }
        drop(reloaded);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!("POSTGRES_CASE_COMPLETED q02_carried_equip_postgres");
        Ok(())
    })
}

async fn seed_placement(h: &Harness, sword_revision: &str) -> TestResult {
    // Fixture placement only: backpack -> bag -> pinned sword. All equipment state is built
    // by the production admission initializer and hotkey writer.
    item_look_fixtures::seed_main_backpack(h, &[(BAG, 1)]).await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::raw_sql(sqlx::AssertSqlSafe(
        crate::durability::item_fee_burn::test_support::item(100, SWORD, sword_revision, 1),
    ))
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id)
                 VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,encode($1,'hex')::uuid)")
        .bind(id(100).as_slice()).bind(id(42).as_slice()).bind(id(71).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn open(session: &mut Session<Capture<'_>>, handle: ItemHandle) -> TestResult {
    assert_eq!(
        session
            .container_view(ContainerViewIntent::Open {
                handle,
                replace_view: None
            })
            .await?,
        Some(ContainerViewOutcome::Opened)
    );
    while view(session, handle).is_err() {
        session.wait_for_events(Duration::from_secs(3)).await?;
    }
    Ok(())
}

fn view<'a>(
    session: &'a Session<Capture<'_>>,
    handle: ItemHandle,
) -> TestResult<&'a ContainerView> {
    session
        .container_views()
        .and_then(|views| {
            views
                .views
                .iter()
                .find(|view| view.container_handle == handle)
        })
        .ok_or_else(|| format!("missing view for {handle}").into())
}

// Record the production Session exchange with its original length prefixes.
struct Capture<'a> {
    stream: DuplexStream,
    bytes: &'a RefCell<Vec<u8>>,
    sent: &'a RefCell<Vec<u8>>,
}

impl AsyncRead for Capture<'_> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let before = buf.filled().len();
        let result = Pin::new(&mut self.stream).poll_read(cx, buf);
        if let Poll::Ready(Ok(())) = result {
            self.bytes
                .borrow_mut()
                .extend_from_slice(&buf.filled()[before..]);
        }
        result
    }
}

impl AsyncWrite for Capture<'_> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        let result = Pin::new(&mut self.stream).poll_write(cx, buf);
        if let Poll::Ready(Ok(written)) = result {
            self.sent.borrow_mut().extend_from_slice(&buf[..written]);
        }
        result
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}
