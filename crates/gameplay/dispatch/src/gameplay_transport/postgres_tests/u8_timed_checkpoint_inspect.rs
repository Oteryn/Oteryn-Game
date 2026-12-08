//! U8 regression coverage for unavailable durable timed-item reads through wire Inspect.

use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ExactActorRef, GameSessionId, MessageType};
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

struct TimedWire<'a, 'b, 'f, 's>(&'a ComposedFreshAdmission<'b, 'f, 's>);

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
        let dependencies = Dependencies::new()?;
        let owner = dependencies.owner(&harness, &authority);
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
            &[CAPABILITY_TIMED_ITEM_V1],
        )
        .ok_or("timed capability")?;
        let mut admitted = dependencies.admitted;
        admitted.item_fence = Some(fence.item_fence());
        admitted.continuity.selected_capabilities = selected;

        // Break only the durable timed-state read after admission and inventory
        // publication. The real wire caller must translate that database failure into
        // a typed refusal rather than treating this read-only command as a lost write.
        sqlx::query(
            "ALTER TABLE game_item_timed_states RENAME TO game_item_timed_states_u8_unavailable",
        )
        .execute(&harness.pool)
        .await?;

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
        let end = serve_admitted(&mut server, admitted, &TimedWire(&owner), IDLE_LIVENESS).await;
        assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
        drop(server);
        let mut bytes = Vec::new();
        client.read_to_end(&mut bytes).await?;
        let length =
            u32::from_be_bytes(bytes.get(..4).ok_or("wire result length")?.try_into()?) as usize;
        let envelope = crate::foundation::decode_wire_envelope(
            bytes.get(4..4 + length).ok_or("wire result frame")?,
        )?;
        assert_eq!(envelope.message_type(), MessageType::CommandResult);
        let result = oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
        assert_eq!(result.command_id, 1);
        assert_eq!(result.status, crate::foundation::CommandStatus::Rejected);
        assert_eq!(
            decode_timed_item_result(result.payload).map_err(debug)?,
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
