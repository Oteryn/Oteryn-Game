//! PKG5 I17: server-selected equipment intent through the existing fenced owner.
use super::ComposedFreshAdmission;
use super::connection::UseCommand;
#[cfg(test)]
use super::item_move::EquipmentMove;
#[cfg(test)]
use super::item_view::ItemKey;
use crate::foundation::ExactActorRef;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::hotkey_equip::RejectionStage;
#[cfg(test)]
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::hotkey_equip::condition_allows_equip;
use oteryn_gameplay_dispatch_items::gameplay_transport::hotkey_equip as package;
#[cfg(test)]
use oteryn_gameplay_dispatch_items::gameplay_transport::hotkey_equip::{select_move, wait_action};
use oteryn_protocol_oteryn::hotkey_equip::Request;
#[cfg(test)]
use oteryn_protocol_oteryn::item_view::EquipmentSlot;
use oteryn_protocol_oteryn::item_view::ItemMoveOutcome;

macro_rules! authority_methods {
    () => {
        /// One press answered from the memory of the Channel, before every owner that asks the
        /// database. `None`: nothing has happened, and the owner decides.
        fn hotkey_equip_from_memory(
            &self,
            _actor: $crate::foundation::ExactActorRef,
            _command: $crate::gameplay_transport::connection::UseCommand,
            _request: oteryn_protocol_oteryn::hotkey_equip::Request,
            _carried: bool,
            _upgrade_tier: Option<u8>,
        ) -> impl std::future::Future<Output = Option<oteryn_protocol_oteryn::item_view::ItemMoveOutcome>> {
            async { None }
        }
        /// Read-only ordinary-slot readiness for transport coalescing. Jewelry and invalid
        /// definitions return None; the equipment owner rechecks all gates at execution.
        fn hotkey_equip_wait(
            &self,
            _actor: $crate::foundation::ExactActorRef,
            _command: $crate::gameplay_transport::connection::UseCommand,
            _request: oteryn_protocol_oteryn::hotkey_equip::Request,
            _queued_for: std::time::Duration,
        ) -> impl std::future::Future<Output = Option<std::time::Duration>> {
            async { None }
        }
        fn hotkey_equip_carried(
            &self,
            _actor: $crate::foundation::ExactActorRef,
            command: $crate::gameplay_transport::connection::UseCommand,
            _request: oteryn_protocol_oteryn::hotkey_equip::Request,
        ) -> impl std::future::Future<Output = Result<$crate::gameplay_transport::ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome>, $crate::durability::HolderBusy>> {
            async move {
                Ok($crate::gameplay_transport::ReceiptOutcome::Committed(
                    $crate::gameplay_transport::hotkey_equip::RejectionStage::AuthorityUnavailable
                        .outcome(command),
                ))
            }
        }
        /// Capability 485: the carried selection narrowed to one exact upgrade tier.
        fn hotkey_equip_tiered(
            &self,
            _actor: $crate::foundation::ExactActorRef,
            command: $crate::gameplay_transport::connection::UseCommand,
            _request: oteryn_protocol_oteryn::hotkey_equip::Request,
            _upgrade_tier: u8,
        ) -> impl std::future::Future<Output = Result<$crate::gameplay_transport::ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome>, $crate::durability::HolderBusy>> {
            async move {
                Ok($crate::gameplay_transport::ReceiptOutcome::Committed(
                    $crate::gameplay_transport::hotkey_equip::RejectionStage::AuthorityUnavailable
                        .outcome(command),
                ))
            }
        }
        fn hotkey_equip(
            &self,
            _actor: $crate::foundation::ExactActorRef,
            command: $crate::gameplay_transport::connection::UseCommand,
            _request: oteryn_protocol_oteryn::hotkey_equip::Request,
        ) -> impl std::future::Future<Output = Result<$crate::gameplay_transport::ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome>, $crate::durability::HolderBusy>> {
            async move {
                Ok($crate::gameplay_transport::ReceiptOutcome::Committed(
                    $crate::gameplay_transport::hotkey_equip::RejectionStage::AuthorityUnavailable
                        .outcome(command),
                ))
            }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn hotkey_equip_from_memory(
            &self,
            actor: $crate::foundation::ExactActorRef,
            command: $crate::gameplay_transport::connection::UseCommand,
            request: oteryn_protocol_oteryn::hotkey_equip::Request,
            carried: bool,
            upgrade_tier: Option<u8>,
        ) -> Option<oteryn_protocol_oteryn::item_view::ItemMoveOutcome> {
            $crate::gameplay_transport::hotkey_equip::from_memory(
                self, actor, command, request, carried, upgrade_tier,
            )
            .await
        }
        async fn hotkey_equip_wait(
            &self,
            actor: $crate::foundation::ExactActorRef,
            command: $crate::gameplay_transport::connection::UseCommand,
            request: oteryn_protocol_oteryn::hotkey_equip::Request,
            queued_for: std::time::Duration,
        ) -> Option<std::time::Duration> {
            $crate::gameplay_transport::hotkey_equip::ordinary_delay(
                self, actor, command, request, queued_for,
            )
            .await
        }
        async fn hotkey_equip_carried(
            &self,
            actor: $crate::foundation::ExactActorRef,
            command: $crate::gameplay_transport::connection::UseCommand,
            request: oteryn_protocol_oteryn::hotkey_equip::Request,
        ) -> Result<$crate::gameplay_transport::ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome>, $crate::durability::HolderBusy> {
            $crate::gameplay_transport::hotkey_equip::execute(
                self, actor, command, request, true, None,
            )
            .await
        }
        async fn hotkey_equip_tiered(
            &self,
            actor: $crate::foundation::ExactActorRef,
            command: $crate::gameplay_transport::connection::UseCommand,
            request: oteryn_protocol_oteryn::hotkey_equip::Request,
            upgrade_tier: u8,
        ) -> Result<$crate::gameplay_transport::ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome>, $crate::durability::HolderBusy> {
            $crate::gameplay_transport::hotkey_equip::execute(
                self,
                actor,
                command,
                request,
                true,
                Some(upgrade_tier),
            )
            .await
        }
        async fn hotkey_equip(
            &self,
            actor: $crate::foundation::ExactActorRef,
            command: $crate::gameplay_transport::connection::UseCommand,
            request: oteryn_protocol_oteryn::hotkey_equip::Request,
        ) -> Result<$crate::gameplay_transport::ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome>, $crate::durability::HolderBusy> {
            $crate::gameplay_transport::hotkey_equip::execute(
                self, actor, command, request, false, None,
            )
            .await
        }
    };
}
pub(super) use composed_methods;

pub(super) async fn ordinary_delay(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    request: Request,
    queued_for: std::time::Duration,
) -> Option<std::time::Duration> {
    package::ordinary_delay(&owner.items(), actor, command, request, queued_for).await
}

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    request: Request,
    carried: bool,
    upgrade_tier: Option<u8>,
) -> Result<super::ReceiptOutcome<ItemMoveOutcome>, super::HolderBusy> {
    package::execute(
        &owner.items(),
        actor,
        command,
        request,
        carried,
        upgrade_tier,
    )
    .await
}

/// One press answered from what the Character wears and carries in memory. `None`: nothing has
/// happened, and [`execute`] decides. Ammunition goes into a quiver, which is stored.
pub(super) async fn from_memory(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    request: Request,
    carried: bool,
    upgrade_tier: Option<u8>,
) -> Option<ItemMoveOutcome> {
    package::from_memory(
        &owner.items(),
        actor,
        command,
        request,
        carried,
        upgrade_tier,
    )
    .await
}

/// As [`from_memory`] for a command that has no receipt.
#[cfg(test)]
#[allow(dead_code)]
pub(super) async fn pressed(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    request: Request,
    carried: bool,
    upgrade_tier: Option<u8>,
) -> Option<ItemMoveOutcome> {
    package::pressed(
        &owner.items(),
        actor,
        command,
        request,
        carried,
        upgrade_tier,
    )
    .await
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    #[test]
    fn ordinary_exhaust_waits_but_jewelry_refuses_without_waiting()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::time::Duration;
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()?
            .block_on(async {
                tokio::time::pause();
                let start = tokio::time::Instant::now();
                for slot in [7, 8] {
                    assert!(!wait_action(slot, Some(Duration::from_millis(200))).await);
                }
                assert_eq!(tokio::time::Instant::now(), start);
                assert!(wait_action(5, None).await);
                let mut queued = Box::pin(wait_action(5, Some(Duration::from_millis(200))));
                assert!(
                    tokio::time::timeout(Duration::from_millis(199), &mut queued)
                        .await
                        .is_err()
                );
                tokio::time::advance(Duration::from_millis(1)).await;
                assert!(queued.await);
                // Tokio's timer wheel may round the wake up by one tick. The rule is a
                // minimum delay; the exact ready boundary is covered by the gate test.
                assert!(tokio::time::Instant::now() - start >= Duration::from_millis(200));
            });
        Ok(())
    }

    #[test]
    fn equip_timers_share_ordinary_slots_and_isolate_ring_necklace_and_actors()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::time::Duration;
        let (mut runtime, actor, _) = super::super::actor_spell::tests::runtime_with_player(0x95);
        let (_, _, other_session) = super::super::actor_spell::tests::runtime_with_player(0x96);
        let reservation = runtime
            .reserve_fresh_session(other_session)
            .map_err(|e| format!("{e:?}"))?;
        let other = runtime
            .commit_fresh_session(reservation)
            .map_err(|e| format!("{e:?}"))?;
        let mut gate = super::super::map_door::WorldActionGate::default();
        let at = Duration::from_millis(1000);
        for slot in 1..=10 {
            assert_eq!(gate.equip_delay(actor, slot, at), None);
        }
        gate.equip_committed(actor, 5, at);
        for slot in [1, 2, 3, 4, 5, 6, 10] {
            assert_eq!(
                gate.equip_delay(actor, slot, at),
                Some(Duration::from_millis(200))
            );
            assert_eq!(
                gate.equip_delay(actor, slot, at + Duration::from_millis(199)),
                Some(Duration::from_millis(1))
            );
            assert_eq!(
                gate.equip_delay(actor, slot, at + Duration::from_millis(200)),
                None
            );
        }
        assert_eq!(gate.equip_delay(actor, 7, at), None);
        assert_eq!(gate.equip_delay(actor, 8, at), None);
        assert_eq!(gate.equip_delay(other, 5, at), None);
        gate.equip_committed(actor, 7, at + Duration::from_millis(50));
        assert_eq!(
            gate.equip_delay(actor, 7, at + Duration::from_millis(200)),
            Some(Duration::from_millis(50))
        );
        assert_eq!(
            gate.equip_delay(actor, 8, at + Duration::from_millis(200)),
            None
        );
        gate.equip_committed(actor, 8, at + Duration::from_millis(100));
        assert_eq!(
            gate.equip_delay(actor, 8, at + Duration::from_millis(200)),
            Some(Duration::from_millis(100))
        );
        assert_eq!(
            gate.equip_delay(actor, 7, at + Duration::from_millis(250)),
            None
        );
        assert_eq!(
            gate.equip_delay(actor, 5, at + Duration::from_millis(250)),
            None
        );
        assert_eq!(
            gate.equip_delay(actor, 8, at + Duration::from_millis(300)),
            None
        );
        // World-object use and ordinary equip share the existing action clock in both directions.
        assert!(gate.admit(actor, at + Duration::from_millis(300)));
        assert_eq!(
            gate.equip_delay(actor, 5, at + Duration::from_millis(300)),
            Some(Duration::from_millis(200))
        );
        assert_eq!(
            gate.equip_delay(actor, 7, at + Duration::from_millis(300)),
            None
        );
        gate.equip_committed(actor, 5, at + Duration::from_millis(350));
        assert!(!gate.admit(actor, at + Duration::from_millis(549)));
        assert!(gate.admit(actor, at + Duration::from_millis(550)));
        Ok(())
    }

    #[test]
    fn feared_refuses_equipment_until_expiry_but_rooted_does_not()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::foundation::StatusKind;
        use oteryn_simulation_determinism::SemanticTimeMicros;
        for kind in [StatusKind::Rooted, StatusKind::Feared] {
            let (mut runtime, actor, session) =
                super::super::actor_spell::tests::runtime_with_player(0x95);
            assert!(condition_allows_equip(&runtime, actor, session, 0));
            apply_status(
                &mut runtime,
                actor,
                session,
                kind,
                SemanticTimeMicros::from_micros(100),
            )?;
            assert!(!condition_allows_equip(&runtime, actor, session, 99));
            assert_eq!(
                condition_allows_equip(&runtime, actor, session, 100),
                kind != StatusKind::Feared
            );
            assert_eq!(
                condition_allows_equip(&runtime, actor, session, 60_000_099),
                kind != StatusKind::Feared
            );
            assert!(condition_allows_equip(&runtime, actor, session, 60_000_100));
            let (_, stale_actor, stale_session) =
                super::super::actor_spell::tests::runtime_with_player(0x96);
            assert!(!condition_allows_equip(
                &runtime,
                stale_actor,
                stale_session,
                60_000_100
            ));
        }
        Ok(())
    }

    pub(in crate::gameplay_transport) fn apply_status(
        runtime: &mut crate::foundation::ChannelRuntimeV1,
        actor: ExactActorRef,
        session: crate::foundation::GameSessionId,
        status: crate::foundation::StatusKind,
        now: oteryn_simulation_determinism::SemanticTimeMicros,
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::foundation::{
            ActorConditionTransition, ApplicationFacts, ConditionDefinition, ConditionSource,
            ConditionSourceKind, ConditionValues,
        };
        use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};
        let definition = ConditionDefinition::new(
            "test.hotkey.status",
            1,
            ConditionValues::TimedStatus {
                kind: status,
                duration_ms: 60_000,
            },
        )
        .ok_or("status definition")?;
        let root = GameplayDecisionRoot::from_bytes([81; 32]);
        let plan = runtime
            .prepare_actor_condition(
                actor,
                Some(session),
                ActorConditionTransition::Apply {
                    definition: &definition,
                    source: ConditionSource {
                        actor,
                        session: Some(session),
                        kind: ConditionSourceKind::Player,
                    },
                    immunities: &[],
                    facts: ApplicationFacts {
                        now: now.get(),
                        base_speed: 110,
                        mana_shield_capacity: 0,
                        target_reentry_protected: false,
                        source_reentry_protected: false,
                        target_is_player: true,
                        decision_root: &root,
                        occurrence: DecisionOccurrenceId::from_bytes([81; 16]),
                    },
                },
                now,
            )
            .map_err(|e| format!("{e:?}"))?;
        if !runtime
            .commit_actor_condition(&plan, now)
            .map_err(|e| format!("{e:?}"))?
        {
            return Err("status not committed".into());
        }
        Ok(())
    }

    #[test]
    fn worn_match_always_unequips_including_when_a_spare_is_carried() {
        let worn = ItemKey::Instance([1; 16]);
        for spare in [None, Some(ItemKey::Instance([2; 16]))] {
            assert_eq!(
                select_move(Some(worn), spare, EquipmentSlot::RightHand),
                Some(EquipmentMove::Unequip {
                    item: worn,
                    from: EquipmentSlot::RightHand,
                })
            );
        }
    }

    #[test]
    fn carried_copy_equips_only_without_a_worn_match() {
        let spare = ItemKey::Instance([2; 16]);
        assert_eq!(
            select_move(None, Some(spare), EquipmentSlot::RightHand),
            Some(EquipmentMove::Equip {
                item: spare,
                to: EquipmentSlot::RightHand,
            })
        );
        assert_eq!(select_move(None, None, EquipmentSlot::RightHand), None);
    }
}
