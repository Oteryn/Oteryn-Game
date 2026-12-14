//! T7 regression coverage for a terminal fence disappearing during a wire Inspect.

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

use crate::durability::fresh_admission::{ExpiredLossReleaseV1, FreshAdmissionStore};

struct TimedWire<'a, 'b, 'f, 's> {
    owner: &'a ComposedFreshAdmission<'b, 'f, 's>,
    inventory: InventoryItems,
}

impl FreshAdmissionAuthority for TimedWire<'_, '_, '_, '_> {
    fn session_commands(
        &self,
    ) -> Option<&crate::gameplay_transport::session_ingress::SessionCommands> {
        self.owner.session_commands()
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
        self.owner.observe(actor).await
    }

    async fn observe_character_inventory(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<InventoryItems> {
        let _ = (actor, session);
        Some(self.inventory.clone())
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
        self.owner.observe_character_equipment(actor, session).await
    }

    async fn timed_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        payload: &[u8],
        _: Option<ItemKey>,
    ) -> Option<Vec<u8>> {
        self.owner
            .timed_item(actor, command, payload, Some(ItemKey::Instance(id(70))))
            .await
    }
}

#[test]
fn t7_wire_inspect_missing_current_fence_returns_typed_refusal() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| run(case).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "timed Inspect test thread panicked")??;
    Ok(())
}

async fn case(admin: String) -> TestResult {
    let harness =
        Harness::create_with_admission_seed(admin, "t7_timed_inspect_fence", true, false).await?;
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

        let inventory = owner
            .observe_character_inventory(dependencies.actor, session)
            .await
            .ok_or("published inventory before terminal fence removal")?;

        dependencies.loss(&harness, -1).await?;
        assert!(matches!(
            FreshAdmissionStore::from_root(harness.root.clone())
                .release_expired_loss(
                    session,
                    &crate::gameplay_transport::canonical_uuid(&id(40))
                )
                .await
                .map_err(debug)?,
            ExpiredLossReleaseV1::Released { .. }
        ));
        assert!(
            owner
                .current_quest_fence(session)
                .await
                .map_err(|_| "terminal fence read")?
                .is_none()
        );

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
        let wire = TimedWire {
            owner: &owner,
            inventory,
        };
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
        eprintln!("POSTGRES_CASE_COMPLETED t7_timed_inspect_missing_fence");
        Ok(())
    }
    .await;
    harness.cleanup().await?;
    result
}
