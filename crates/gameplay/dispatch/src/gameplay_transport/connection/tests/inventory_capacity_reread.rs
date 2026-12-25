//! INVCAP-1: this connection's own item commit or a changed maximum health or mana opens the
//! bounded capacity refresh, so `Cap` follows the player's own action on the next tick.
use super::*;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, OfferedCapability,
};
use crate::gameplay_transport::item_view::{InventoryItems, ViewItem};
use oteryn_protocol_oteryn::hotkey_equip::{COMMAND_TYPE_HOTKEY_EQUIP, Request};
use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;
use oteryn_protocol_oteryn::item_view::{EquipmentSlot, ItemMoveOutcome};
use std::time::Duration;

struct RereadAuthority {
    reads: Cell<usize>,
    levelled: Cell<bool>,
    /// Reads that still find the holder busy.
    refused: Cell<usize>,
}

impl FreshAdmissionAuthority for RereadAuthority {
    fn offered_capabilities(&self) -> &'static [OfferedCapability] {
        BUNDLE_WORLD_OFFERED_CAPABILITIES
    }

    async fn admit(
        &self,
        attempt: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        let mut admitted = positioned().map_err(|_| AdmissionRefusal::Unavailable)?;
        admitted.game_session_id = attempt.game_session_id;
        Ok(admitted)
    }

    async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
        Some(at(0))
    }

    async fn observe_character_inventory(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<InventoryItems> {
        Some(InventoryItems::default())
    }

    async fn observe_character_equipment(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<Vec<(EquipmentSlot, ViewItem)>> {
        Some(Vec::new())
    }

    async fn observe_vitals(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<(u64, ActorVitals)> {
        Some(if self.levelled.get() {
            (
                2,
                ActorVitals {
                    max_health: SERENE_VITALS.max_health + 5,
                    max_mana: SERENE_VITALS.max_mana + 5,
                    ..SERENE_VITALS
                },
            )
        } else {
            (1, SERENE_VITALS)
        })
    }

    async fn hotkey_equip_wait(
        &self,
        _: ExactActorRef,
        _: UseCommand,
        _: Request,
        _: Duration,
    ) -> Option<Duration> {
        Some(Duration::ZERO)
    }

    async fn hotkey_equip(
        &self,
        _: ExactActorRef,
        _: UseCommand,
        _: Request,
    ) -> Result<
        crate::gameplay_transport::ReceiptOutcome<ItemMoveOutcome>,
        crate::durability::HolderBusy,
    > {
        Ok(crate::gameplay_transport::ReceiptOutcome::Committed(
            ItemMoveOutcome::Moved,
        ))
    }

    async fn committed_equipment_move(
        &self,
        _: ExactActorRef,
        _: UseCommand,
    ) -> crate::gameplay_transport::ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome>
    {
        crate::gameplay_transport::ReceiptOutcome::not_issued()
    }

    async fn committed_loop_move(
        &self,
        _: ExactActorRef,
        _: UseCommand,
    ) -> crate::gameplay_transport::ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome>
    {
        crate::gameplay_transport::ReceiptOutcome::not_issued()
    }

    async fn stash(
        &self,
        _: ExactActorRef,
        _: UseCommand,
        intent: oteryn_protocol_oteryn::stash::StashIntent,
        _: Option<crate::gameplay_transport::item_view::ItemKey>,
        _: bool,
    ) -> Option<oteryn_protocol_oteryn::stash::StashReply> {
        use oteryn_protocol_oteryn::stash::{StashAction, StashOutcome, StashReply};
        assert!(matches!(intent.action, StashAction::Stow(_)));
        Some(StashReply {
            outcome: StashOutcome::Committed,
            stowed_quantity: 1,
            transaction: Some([1; 16]),
            page: 0,
            has_more: false,
            rows: Vec::new(),
        })
    }

    async fn observe_inventory_capacity(&self, _: AdmittedSession) -> Option<InventoryCapacity> {
        self.reads.set(self.reads.get() + 1);
        if let Some(left) = self.refused.get().checked_sub(1) {
            self.refused.set(left);
            return None;
        }
        Some(InventoryCapacity {
            capacity: 40_000,
            free: 39_000,
        })
    }
}

#[test]
fn fresh_admission_sends_inventory_capacity_before_first_tick() -> Result<(), Box<dyn Error>> {
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use oteryn_protocol_oteryn::inventory_capacity::CAPABILITY_INVENTORY_CAPACITY_V1;
    use oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1;
    use oteryn_protocol_oteryn::world_spatial_entities::{
        DeltaSidecar, EntityFields, decode_world_spatial_entities_delta_with_sidecar,
    };

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async {
                tokio::time::pause();
                let authority = RereadAuthority {
                    reads: Cell::new(0),
                    levelled: Cell::new(false),
                    refused: Cell::new(0),
                };
                let capabilities = [
                    CAPABILITY_ITEM_VIEW_MOVE_V1,
                    CAPABILITY_WORLD_SPATIAL_ENTITIES,
                    CAPABILITY_INVENTORY_CAPACITY_V1,
                ];
                let (mut server, mut client) = tokio::io::duplex(256 * 1024);
                let serving = async {
                    let frame = read_frame(&mut server).await?;
                    let admitted = admit_frame(&mut server, &frame, &authority, &Identifiers)
                        .await
                        .map_err(|end| format!("fresh admission failed: {end:?}"))?;
                    Ok::<_, Box<dyn Error>>(
                        serve_admitted(&mut server, admitted, &authority, IDLE_LIVENESS).await,
                    )
                };
                let driving = async {
                    let bootstrap = oteryn_protocol_oteryn::encode_client_bootstrap(
                        &oteryn_protocol_oteryn::ClientBootstrapValue {
                            schema_revision: 1,
                            character_id: CharacterId::decode(&CHARACTER)?,
                            admission_material: b"grant",
                            client_build_id: "capacity-admission",
                            supported_capabilities: &capabilities,
                        },
                    )?;
                    write_frame(&mut client, &bootstrap).await?;
                    let accepted = read_frame(&mut client).await?;
                    assert_eq!(
                        decode_wire_envelope(&accepted)?.message_type(),
                        MessageType::ServerAccepted
                    );
                    loop {
                        let frame = read_frame(&mut client).await?;
                        match decode_wire_envelope(&frame)?.message_type() {
                            MessageType::SnapshotBegin | MessageType::SnapshotChunk => {}
                            MessageType::SnapshotCommit => break,
                            kind => {
                                return Err(format!("unexpected admission frame: {kind:?}").into());
                            }
                        }
                    }
                    let frame =
                        tokio::time::timeout(VISIBILITY_REFRESH / 2, read_frame(&mut client))
                            .await
                            .map_err(
                                |_| "initial capacity missing before first visibility tick",
                            )??;
                    let envelope = decode_wire_envelope(&frame)?;
                    assert_eq!(envelope.message_type(), MessageType::StateDelta);
                    assert_eq!(envelope.server_sequence(), 1);
                    let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload())?;
                    assert_eq!(delta.domain_id, STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY);
                    assert_eq!(
                        (delta.delta_type, delta.base_revision, delta.new_revision),
                        (2, 1, 2)
                    );
                    let (_, _, sidecar) = decode_world_spatial_entities_delta_with_sidecar(
                        delta.payload,
                        EntityFields::selected(&capabilities),
                    )
                    .map_err(|error| format!("{error:?}"))?;
                    assert_eq!(
                        sidecar,
                        Some(DeltaSidecar::InventoryCapacity(InventoryCapacity {
                            capacity: 40_000,
                            free: 39_000,
                        }))
                    );
                    client.shutdown().await?;
                    Ok::<_, Box<dyn Error>>(())
                };
                let (end, ()) = tokio::time::timeout(Duration::from_secs(5), async {
                    tokio::try_join!(serving, driving)
                })
                .await??;
                assert!(
                    matches!(end, ConnectionEnd::AdmittedThenDisconnected(session)
                    if session.continuity.next_command_id == 1
                        && session.continuity.server_sequence == 1)
                );
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "capacity admission connection test panicked")?
        .map_err(Into::into)
}

fn equip_frame(id: u64, definition: u32) -> Vec<u8> {
    let mut payload = Vec::new();
    scalar(&mut payload, 1, id);
    scalar(&mut payload, 2, u64::from(COMMAND_TYPE_HOTKEY_EQUIP));
    bytes(&mut payload, 4, &definition.to_be_bytes());
    envelope(7, 1, &payload)
}

/// Joins, waits past the first read, runs `act` and expects `reads` reads `wait` later; the
/// unchanged 5 s bound would allow no second read inside that window.
fn reread_case(
    act: fn(&RereadAuthority) -> Option<Vec<u8>>,
    wait: Duration,
    reads: usize,
    message: &'static str,
) -> Result<(), Box<dyn Error>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async move {
                tokio::time::pause();
                let authority = RereadAuthority {
                    reads: Cell::new(0),
                    levelled: Cell::new(false),
                    refused: Cell::new(0),
                };
                let ids = [4, 6, 12, 14, 62, 179, 508];
                let offered = ids.map(|id| OfferedCapability { id, requires: &[] });
                let mut admitted = positioned()?;
                admitted.continuity.selected_capabilities =
                    SelectedCapabilities::select(&offered, &ids).ok_or("capabilities")?;
                let (mut server, mut client) = tokio::io::duplex(256 * 1024);
                let serving = serve_admitted(&mut server, admitted, &authority, IDLE_LIVENESS);
                let driving = async {
                    loop {
                        let frame =
                            crate::gameplay_transport::tcp_tls::read_frame(&mut client).await?;
                        if decode_wire_envelope(&frame)?.message_type()
                            == MessageType::SnapshotCommit
                        {
                            break;
                        }
                    }
                    tokio::time::sleep(Duration::from_millis(1100)).await;
                    assert_eq!(authority.reads.get(), 1, "the first tick reads once");
                    if let Some(frame) = act(&authority) {
                        client.write_all(&framed(&frame)).await?;
                    }
                    let start = tokio::time::Instant::now();
                    while tokio::time::Instant::now() - start < wait {
                        // Drain frames so the server never blocks on a full duplex.
                        let _ = tokio::time::timeout(
                            Duration::from_millis(50),
                            crate::gameplay_transport::tcp_tls::read_frame(&mut client),
                        )
                        .await;
                    }
                    assert_eq!(authority.reads.get(), reads, "{message}");
                    client.shutdown().await?;
                    Ok::<_, Box<dyn Error>>(())
                };
                let (end, result) = tokio::join!(serving, driving);
                result?;
                assert!(
                    matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
                    "{end:?}"
                );
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "capacity reread connection test panicked")?
        .map_err(Into::into)
}

#[test]
fn inventory_capacity_rereads_after_own_item_move() -> Result<(), Box<dyn Error>> {
    reread_case(
        |_| Some(equip_frame(1, 1)),
        Duration::from_millis(600),
        2,
        "an own committed item move rereads on the next tick",
    )
}

#[test]
fn inventory_capacity_rereads_soon_after_a_refused_read() -> Result<(), Box<dyn Error>> {
    reread_case(
        |authority| {
            authority.refused.set(1);
            Some(equip_frame(1, 1))
        },
        Duration::from_millis(1600),
        3,
        "a read refused after an own change is tried again long before the 5 s bound",
    )
}

#[test]
fn inventory_capacity_keeps_bound_while_reads_are_refused() -> Result<(), Box<dyn Error>> {
    reread_case(
        |authority| {
            authority.refused.set(usize::MAX);
            Some(equip_frame(1, 1))
        },
        Duration::from_millis(4000),
        3,
        "only the first read after a change comes early",
    )
}

#[test]
fn inventory_capacity_rereads_after_max_vitals_change() -> Result<(), Box<dyn Error>> {
    reread_case(
        |authority| {
            authority.levelled.set(true);
            None
        },
        Duration::from_millis(1600),
        2,
        "a changed maximum health or mana rereads",
    )
}

#[test]
fn inventory_capacity_keeps_bound_without_own_change() -> Result<(), Box<dyn Error>> {
    reread_case(
        |_| None,
        Duration::from_millis(1600),
        1,
        "no own change keeps the 5 s bound",
    )
}

#[test]
fn inventory_capacity_rereads_after_stash_commit() -> Result<(), Box<dyn Error>> {
    reread_case(
        |_| {
            use oteryn_protocol_oteryn::stash::{
                COMMAND_TYPE_STASH_INTENT, StashAction, StashIntent, encode_stash_intent,
            };
            let intent = encode_stash_intent(StashIntent {
                action: StashAction::Stow(std::num::NonZeroU64::new(1)?),
                page: 0,
            })
            .ok()?;
            let mut payload = Vec::new();
            scalar(&mut payload, 1, 1);
            scalar(&mut payload, 2, u64::from(COMMAND_TYPE_STASH_INTENT));
            bytes(&mut payload, 4, &intent);
            Some(envelope(7, 1, &payload))
        },
        Duration::from_millis(600),
        2,
        "a committed stow rereads capacity on the next tick",
    )
}
