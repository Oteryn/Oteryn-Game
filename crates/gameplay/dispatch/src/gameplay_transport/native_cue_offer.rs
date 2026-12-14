//! Native map presentation negotiation; it grants no cast or map mutation authority.
use super::capabilities::OfferedCapability;
use crate::content::{ActiveGeneration, QualifiedNativeEntryRoom};
use crate::foundation::ChannelContentPin;

pub(super) fn source_available(
    active: &ActiveGeneration,
    room: &QualifiedNativeEntryRoom,
    pin: &ChannelContentPin,
) -> bool {
    matches!(
        room.movement_cells().index(),
        crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(_)
    ) && active
        .native_gameplay()
        .is_some_and(|native| native.source_digest() == pin.server_artifact_digest())
        && active.identity().world_id() == pin.world_id()
        && active.activation_sequence() == pin.activation_sequence()
        && active.identity().server_artifact_digest() == pin.server_artifact_digest()
        && active.identity().client_artifact_digest() == pin.client_artifact_digest()
        && room.frame_binding().digest() == pin.frame_binding_digest()
        && room.map_revision_digest() == pin.map_revision_digest()
}

pub(super) fn offered(
    base: &[OfferedCapability],
    source_available: bool,
) -> Vec<OfferedCapability> {
    use oteryn_protocol_oteryn::presentation::{
        CAPABILITY_ACTOR_COOLDOWN_DELTAS_V1, CAPABILITY_ACTOR_COOLDOWN_DELTAS_V1_REQUIRES,
        CAPABILITY_PRESENTATION_V1, CAPABILITY_PRESENTATION_V1_REQUIRES,
    };
    let mut result = base.to_vec();
    if source_available
        && !result
            .iter()
            .any(|offer| offer.id == CAPABILITY_PRESENTATION_V1)
    {
        let at = result.partition_point(|offer| offer.id < CAPABILITY_PRESENTATION_V1);
        result.insert(
            at,
            OfferedCapability {
                id: CAPABILITY_PRESENTATION_V1,
                requires: &CAPABILITY_PRESENTATION_V1_REQUIRES,
            },
        );
    }
    if source_available
        && result.iter().any(|offer| offer.id == 30)
        && !result.iter().any(|offer| {
            offer.id == oteryn_protocol_oteryn::native_map_cues::CAPABILITY_NATIVE_MAP_CUES_V1
        })
    {
        use oteryn_protocol_oteryn::native_map_cues::{
            CAPABILITY_NATIVE_MAP_CUES_V1, CAPABILITY_NATIVE_MAP_CUES_V1_REQUIRES,
        };
        let at = result.partition_point(|offer| offer.id < CAPABILITY_NATIVE_MAP_CUES_V1);
        result.insert(
            at,
            OfferedCapability {
                id: CAPABILITY_NATIVE_MAP_CUES_V1,
                requires: &CAPABILITY_NATIVE_MAP_CUES_V1_REQUIRES,
            },
        );
    }
    if source_available
        && !result
            .iter()
            .any(|offer| offer.id == CAPABILITY_ACTOR_COOLDOWN_DELTAS_V1)
    {
        let at = result.partition_point(|offer| offer.id < CAPABILITY_ACTOR_COOLDOWN_DELTAS_V1);
        result.insert(
            at,
            OfferedCapability {
                id: CAPABILITY_ACTOR_COOLDOWN_DELTAS_V1,
                requires: &CAPABILITY_ACTOR_COOLDOWN_DELTAS_V1_REQUIRES,
            },
        );
    }
    {
        use oteryn_protocol_oteryn::presentation::CAPABILITY_PERFECT_SHOT_PRESENTATION_V1;
        if source_available
            && !result
                .iter()
                .any(|offer| offer.id == CAPABILITY_PERFECT_SHOT_PRESENTATION_V1)
        {
            let at =
                result.partition_point(|offer| offer.id < CAPABILITY_PERFECT_SHOT_PRESENTATION_V1);
            result.insert(
                at,
                OfferedCapability {
                    id: CAPABILITY_PERFECT_SHOT_PRESENTATION_V1,
                    requires: &[CAPABILITY_PRESENTATION_V1],
                },
            );
        }
    }
    result
}

fn current_actor_frame(
    runtime: &crate::foundation::ChannelRuntimeV1,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
    native_source: bool,
) -> Option<bool> {
    runtime.owner_fence().ok()?;
    if runtime.house_actor_state(actor, session).is_ok() {
        runtime.house_player_control_facts(actor, session).ok()?;
        return Some(false);
    }
    runtime.player_control_facts(actor, session).ok()?;
    native_source.then_some(true)
}

impl super::ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn current_actor_map_cue_frame(
        &self,
        actor: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
    ) -> Option<bool> {
        let runtime = self.runtime.lock().await;
        let room = self.effective_rooms().gate_wire_position();
        let native_source = self
            .active_generation
            .zip(room)
            .is_some_and(|(active, room)| source_available(active, room, runtime.content_pin()));
        // The cue basis must match the WORLD_SPATIAL frame (`WirePositionFrame`), which is
        // native only in a pinned activity source room; ordinary Bundle rooms stay legacy.
        let pinned = room.is_some_and(|room| room.pinned_activity_source_room().is_some());
        current_actor_frame(&runtime, actor, session, native_source).map(|native| native && pinned)
    }

    pub(super) async fn native_map_cue_source_frame(&self) -> Option<bool> {
        let active = self.active_generation?;
        let room = self.effective_rooms().gate_wire_position()?;
        let runtime = self.runtime.lock().await;
        (runtime.owner_fence().is_ok() && source_available(active, room, runtime.content_pin()))
            .then_some(room.pinned_activity_source_room().is_some())
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod boot_tests {
    #[test]
    fn house_map_cue_frame_uses_current_custody_and_rejects_foreign_session() -> Result<(), String>
    {
        std::thread::Builder::new().stack_size(64 << 20).spawn(|| -> Result<(), String> {
            use crate::foundation::{CharacterId, CharacterLease, GameSessionId, LocalPosition, ScopeOwnershipGeneration};
            use oteryn_gameplay_entities::carrier::house_custody::HouseActorState;
            let (mut runtime, actor, _, source) = crate::gameplay_transport::spell_presentations::tests::runtime();
            let physical = runtime.read_actor_position(actor).map_err(|e| format!("{e:?}"))?.position();
            assert_eq!(super::current_actor_frame(&runtime, actor, source, true), Some(true));
            let mut bytes = *source.as_bytes();
            bytes[15] = 90;
            let destination = GameSessionId::decode(&bytes).map_err(|e| format!("{e:?}"))?;
            assert_eq!(super::current_actor_frame(&runtime, actor, destination, true), None);
            let mut character_bytes = *source.as_bytes();
            character_bytes[15] = 89;
            let character = CharacterId::decode(&character_bytes).map_err(|e| format!("{e:?}"))?;
            let lease = CharacterLease::new(character, 1).map_err(|e| format!("{e:?}"))?;
            runtime.bind_attacker_lease(actor, source, lease).map_err(|e| format!("{e:?}"))?;
            let house = crate::durability::house_scope_handoff::HouseId::new(
                runtime.binding().world_id(), "oteryn:content.house.cue_fixture").ok_or("House identity")?;
            let lease = CharacterLease::new(character, 2).map_err(|e| format!("{e:?}"))?;
            let position = LocalPosition { x: physical.x, y: physical.y, floor: physical.floor };
            let actor = runtime.restore_transfer_actor(source, destination, lease, position,
                Some(HouseActorState {
                    house: house.house_key().into(), scope: house.runtime_scope().map_err(|e| format!("{e:?}"))?,
                    generation: ScopeOwnershipGeneration::new(1).map_err(|e| format!("{e:?}"))?,
                    position, lease, origin_position: position,
                })).map_err(|e| format!("{e:?}"))?;
            assert_eq!(super::current_actor_frame(&runtime, actor, destination, true), Some(false),
                "House custody retains positive floors even when the origin has native Bundle cues");
            assert_eq!(super::current_actor_frame(&runtime, actor, source, true), None);
            Ok(())
        }).map_err(|e| e.to_string())?.join().map_err(|_| "House cue test thread panicked")?
    }

    #[test]
    fn srx3_qualified_native_cue_boot_and_resume_preserve_exact_selection() -> Result<(), String> {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| -> Result<(), String> {
                use crate::gameplay_transport::{
                    capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES as BASE,
                    world_required_capabilities::{
                        BoundRequiredCapabilities, with_native_map_presentation_offer,
                    },
                };
                let scene = crate::gameplay_transport::wire_position::test_scene::source_scene()?;
                let active = scene
                    .controller
                    .active()
                    .ok_or("actual native activation")?;
                let pin = scene.runtime.content_pin();
                let id = |tag: u8| {
                    let mut bytes = [tag; 16];
                    bytes[6] = 0x70;
                    bytes[8] = 0x80;
                    bytes
                };
                let boot = crate::foundation::ChannelRuntimeV1::from_committed_assignment(
                    pin.world_id(),
                    crate::foundation::ChannelId::decode(&id(0x71)).map_err(|e| format!("{e:?}"))?,
                    crate::foundation::NodeId::decode(&id(0x72)).map_err(|e| format!("{e:?}"))?,
                    1, 1, 1, "runtime-scope-assignment:1", 8, pin.clone(),
                ).map_err(|e| format!("{e:?}"))?;
                boot.owner_fence().map_err(|e| format!("{e:?}"))?;
                let offered = with_native_map_presentation_offer(
                    BASE, Some(active), Some(&scene.room), boot.content_pin());
                assert!(
                    offered.iter().any(|offer| offer.id == 23),
                    "BOOT must bind the same qualified presentation offer as fresh Session"
                );
                assert!(
                    offered.iter().any(|offer| offer.id == 385 && offer.requires == [23, 30]),
                    "qualified native BOOT must retain explicit-basis support through later scope handoff"
                );
                let bound = BoundRequiredCapabilities::for_channel_boot(
                    &[11, 18, 30],
                    boot.binding().runtime_scope(),
                    1,
                    "source-cue-boot",
                    offered,
                )
                .map_err(|e| format!("{e:?}"))?;
                let supported = offered.iter().map(|offer| offer.id).collect::<Vec<_>>();
                let first = bound
                    .authenticate_support(&supported)
                    .map_err(|e| format!("{e:?}"))?;
                assert!(first.selected().contains(23));
                assert!(first.selected().contains(385), "both required dependencies select the explicit-basis capability");
                let perfect_shot =
                    oteryn_protocol_oteryn::presentation::CAPABILITY_PERFECT_SHOT_PRESENTATION_V1;
                assert!(offered.iter().any(|offer| offer.id == perfect_shot && offer.requires == [23]));
                assert!(first.selected().contains(perfect_shot));
                let legacy = supported.iter().copied().filter(|id| *id != perfect_shot).collect::<Vec<_>>();
                let legacy = bound.authenticate_support(&legacy).map_err(|e| format!("{e:?}"))?;
                assert!(legacy.selected().contains(23));
                assert!(!legacy.selected().contains(perfect_shot));
                assert!(matches!(scene.runtime.binding().runtime_scope(),
                    crate::foundation::RuntimeScopeRefV1::Instance { .. }),
                    "wire fixture remains the actual destination Instance");
                assert_eq!(with_native_map_presentation_offer(
                    BASE, Some(active), Some(&scene.room), scene.runtime.content_pin()), offered,
                    "qualified destination supports the SAME immutable BOOT selection");
                let restored = bound
                    .authenticate_resume_support(&supported, first.selected())
                    .map_err(|e| format!("{e:?}"))?;
                assert_eq!(
                    restored.selected(),
                    first.selected(),
                    "House/Instance resume keeps immutable acknowledged selection"
                );
                assert_eq!(
                    with_native_map_presentation_offer(BASE, None, Some(&scene.room), pin),
                    BASE,
                    "no active Native proof cannot add23"
                );
                assert_eq!(
                    with_native_map_presentation_offer(BASE, Some(active), None, pin),
                    BASE,
                    "no actual qualified Bundle cannot add23"
                );
                let wrong = crate::foundation::ChannelContentPin::from_activation(
                    pin.world_id(),
                    pin.activation_sequence(),
                    pin.server_artifact_digest(),
                    pin.client_artifact_digest(),
                    [99; 32],
                    pin.map_revision_digest(),
                    (scene.physical.x, scene.physical.y, scene.physical.floor),
                );
                assert_eq!(
                    with_native_map_presentation_offer(
                        BASE,
                        Some(active),
                        Some(&scene.room),
                        &wrong
                    ),
                    BASE,
                    "stale frame must not reuse a cached qualified offer"
                );
                Ok(())
            })
            .map_err(|e| e.to_string())?
            .join()
            .map_err(|_| "native BOOT cue test thread panicked")?
    }
}
