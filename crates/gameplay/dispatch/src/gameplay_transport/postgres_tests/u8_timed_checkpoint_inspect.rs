//! U8 regression coverage for unavailable durable timed-item reads through wire Inspect.

use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, ExactActorRef, GameSessionId};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    connection::*,
    item_view::{InventoryItems, ItemKey},
};
use oteryn_protocol_oteryn::item_view::ItemHandle;
use oteryn_protocol_oteryn::timed_item::{
    CAPABILITY_TIMED_ITEM_V1, TimedAction, TimedDisposition, TimedItemIntent, TimedItemResult,
    decode_timed_item_result, encode_timed_item_intent,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

struct TimedWire<'a, 'b, 'f, 's>(&'a ComposedFreshAdmission<'b, 'f, 's>, &'a sqlx::PgPool);

impl FreshAdmissionAuthority for TimedWire<'_, '_, '_, '_> {
    fn session_commands(
        &self,
    ) -> Option<&crate::gameplay_transport::session_ingress::SessionCommands> {
        self.0.session_commands()
    }

    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn observe(
        &self,
        actor: ExactActorRef,
    ) -> Option<crate::gameplay_transport::world_spatial::WorldSpatialObservation> {
        self.0.observe(actor).await
    }

    async fn observe_character_inventory(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<InventoryItems> {
        self.0.observe_character_inventory(actor, session).await
    }

    async fn observe_character_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<
        Vec<(
            oteryn_protocol_oteryn::item_view::EquipmentSlot,
            crate::gameplay_transport::item_view::ViewItem,
        )>,
    > {
        self.0.observe_character_equipment(actor, session).await
    }

    async fn timed_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        payload: &[u8],
        _: Option<ItemKey>,
    ) -> Option<Vec<u8>> {
        // Break only the durable timed-state read, after admission and inventory
        // publication: the join reads the same table for the carried items. The real wire
        // caller must translate that database failure into a typed refusal rather than
        // treating this read-only command as a lost write.
        sqlx::query(
            "ALTER TABLE IF EXISTS game_item_timed_states \
             RENAME TO game_item_timed_states_u8_unavailable",
        )
        .execute(self.1)
        .await
        .ok()?;
        self.0
            .timed_item(actor, command, payload, Some(ItemKey::Instance(id(71))))
            .await
    }
}

#[test]
fn u8_timed_inspect_unavailable_durable_read_returns_typed_refusal_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name("u8-timed-inspect-unavailable".into())
        .stack_size(64 << 20)
        .spawn(|| run(case).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "timed Inspect unavailable test thread panicked")??;
    Ok(())
}

async fn case(admin: String) -> TestResult {
    let harness =
        Harness::create_with_admission_seed(admin, "u8_timed_inspect_unavailable", true, false)
            .await?;
    let result = async {
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
        let active = controller.active().ok_or("active generation")?;
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            pin.qualified_room().map_revision_digest(),
            (2, 0, 7),
        );
        let dependencies = Dependencies::with_content(
            channel_pin,
            crate::content::qualify_native_entry_room(world).map_err(debug)?,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        dependencies
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(dependencies.actor)
            .map_err(debug)?;
        let mut owner = dependencies.owner(&harness, &authority);
        owner.active_generation = Some(active);
        sqlx::query(
            "INSERT INTO game_control_scope_grants(control_role,world_id,channel_id,operation) \
             VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)",
        )
        .bind(world.as_bytes().as_slice())
        .bind(dependencies.admitted.channel_id.as_bytes().as_slice())
        .execute(&harness.pool)
        .await?;
        assert!(
            harness
                .root
                .record_content_activation(
                    &crate::durability::content_activation::ContentActivationRequest {
                        world_id: world,
                        channel_id: dependencies.admitted.channel_id,
                        activation_sequence: pin.activation_sequence(),
                        previous_sequence: None,
                        server_artifact_digest: pin.identity().server_artifact_digest(),
                        client_artifact_digest: pin.identity().client_artifact_digest(),
                        frame_binding_digest: pin.frame_binding().digest(),
                    },
                )
                .await?
        );
        super::item_look_fixtures::seed_main_backpack(&harness, &[("oteryn:item.tibia.i3052", 1)])
            .await?;
        dependencies.initialize(&owner).await;
        let session = dependencies.admitted.game_session_id;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(|_| "initial fence")?
            .ok_or("current fence")?;
        let selected = crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[4, 6, CAPABILITY_TIMED_ITEM_V1],
        )
        .ok_or("timed capability")?;
        let mut admitted = dependencies.admitted;
        admitted.item_fence = Some(fence.item_fence());
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.continuity.selected_capabilities = selected;

        let payload = encode_timed_item_intent(TimedItemIntent {
            action: TimedAction::Inspect,
            target: ItemHandle::new(1).ok_or("item handle")?,
            expected_revision: 0,
            npc: None,
        })
        .map_err(debug)?;
        let command = oteryn_protocol_oteryn::encode_client_command(
            admitted.continuity.connection_generation,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id: 1,
                command_type: oteryn_protocol_oteryn::timed_item::COMMAND_TYPE_TIMED_ITEM_INTENT,
                payload: &payload,
            },
        )?;
        let (mut server, mut client) = tokio::io::duplex(1 << 16);
        client
            .write_all(&u32::try_from(command.len())?.to_be_bytes())
            .await?;
        client.write_all(&command).await?;
        client.shutdown().await?;
        let wire = TimedWire(&owner, &harness.pool);
        let end = serve_admitted(&mut server, admitted, &wire, IDLE_LIVENESS).await;
        assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
        drop(server);
        let mut bytes = Vec::new();
        client.read_to_end(&mut bytes).await?;
        let result = super::a2_timed_inspect_wire::command_result_by_id(&bytes, 1)?;
        assert_eq!(result.status, crate::foundation::CommandStatus::Rejected);
        assert_eq!(
            decode_timed_item_result(&result.payload).map_err(debug)?,
            TimedItemResult::refused(TimedDisposition::Rejected)
        );
        sqlx::query(
            "ALTER TABLE game_item_timed_states_u8_unavailable RENAME TO game_item_timed_states",
        )
        .execute(&harness.pool)
        .await?;
        eprintln!("POSTGRES_CASE_COMPLETED u8_timed_inspect_unavailable");
        Ok(())
    }
    .await;
    harness.cleanup().await?;
    result
}
