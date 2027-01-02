//! One outstanding reservation can name its durable receipt owner.
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::{ItemMutationReceipt, RotationReply, TerrainQuestController, TimedReply, UseReceipt};
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::MapPickupReply;
#[cfg(test)]
#[allow(unused_imports)]
use super::{CommandId, SessionCommands};
#[cfg(test)]
#[allow(unused_imports)]
use crate::foundation::{CommandRef, GameSessionId};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foundation::{ChannelId, WorldId};
    use crate::gameplay_transport::connection::{FirstEntryOutcome, SessionContinuity};
    use crate::gameplay_transport::session_ingress::{CommandAction, SessionCommandStream};

    fn id(seed: u8) -> [u8; 16] {
        let mut bytes = [seed; 16];
        bytes[6] = 0x70;
        bytes[8] = 0x80;
        bytes
    }

    fn session() -> Result<super::super::AdmittedSession, Box<dyn std::error::Error>> {
        Ok(super::super::AdmittedSession {
            game_session_id: GameSessionId::decode(&id(1))?,
            world_id: WorldId::decode(&id(2))?,
            channel_id: ChannelId::decode(&id(3))?,
            runtime_actor: None,
            first_entry: FirstEntryOutcome::NotApplicable,
            controller: None,
            continuity: SessionContinuity::FRESH,
            item_fence: None,
        })
    }

    fn pending() -> Result<
        (
            SessionCommands,
            super::super::AdmittedSession,
            SessionCommandStream,
        ),
        Box<dyn std::error::Error>,
    > {
        let owner = SessionCommands::default();
        let admitted = session()?;
        let mut stream = SessionCommandStream::open(Some(&owner), &admitted).ok_or("open")?;
        assert!(matches!(
            stream.begin(1, 1, 0, false),
            Ok(CommandAction::Execute)
        ));
        Ok((owner, admitted, stream))
    }

    fn retained_receipt(
        owner: &SessionCommands,
        admitted: super::super::AdmittedSession,
    ) -> Option<(CommandRef, Vec<u8>, UseReceipt)> {
        owner
            .pending_use_receipt(admitted.game_session_id, admitted.item_fence)
            .flatten()
    }

    #[test]
    fn remember_then_bind_assigns_owner() -> Result<(), Box<dyn std::error::Error>> {
        let (owner, admitted, stream) = pending()?;
        let command = CommandRef::new(admitted.game_session_id, CommandId::new(1)?);
        let wire = [3, 7];
        assert_eq!(owner.remember_use_wire(command, &wire), Some(()));
        assert_eq!(
            owner.bind_use_receipt(command, &wire, UseReceipt::TaskBoard),
            Some(())
        );
        drop(stream);
        assert!(matches!(
            retained_receipt(&owner, admitted),
            Some((retained, payload, UseReceipt::TaskBoard))
                if retained == command && payload == wire
        ));
        Ok(())
    }

    #[test]
    fn matching_wire_replaces_owner() -> Result<(), Box<dyn std::error::Error>> {
        let (owner, admitted, stream) = pending()?;
        let command = CommandRef::new(admitted.game_session_id, CommandId::new(1)?);
        let wire = [3, 7];
        assert_eq!(owner.remember_use_wire(command, &wire), Some(()));
        assert_eq!(
            owner.bind_use_receipt(command, &wire, UseReceipt::TaskBoard),
            Some(())
        );
        assert_eq!(
            owner.bind_use_receipt(command, &wire, UseReceipt::CrystalPackage),
            Some(())
        );
        drop(stream);
        assert!(matches!(
            retained_receipt(&owner, admitted),
            Some((_, _, UseReceipt::CrystalPackage))
        ));
        Ok(())
    }

    #[test]
    fn declining_probe_does_not_drop_owner() -> Result<(), Box<dyn std::error::Error>> {
        let (owner, admitted, stream) = pending()?;
        let command = CommandRef::new(admitted.game_session_id, CommandId::new(1)?);
        let wire = [3, 7];
        assert_eq!(owner.remember_use_wire(command, &wire), Some(()));
        assert_eq!(
            owner.bind_use_receipt(command, &wire, UseReceipt::TaskBoard),
            Some(())
        );
        assert_eq!(owner.bind_use(command, &wire, None, None), Some(()));
        drop(stream);
        assert!(matches!(
            retained_receipt(&owner, admitted),
            Some((_, _, UseReceipt::TaskBoard))
        ));
        Ok(())
    }

    #[test]
    fn mismatched_wire_is_refused_without_changing_owner() -> Result<(), Box<dyn std::error::Error>>
    {
        let (owner, admitted, stream) = pending()?;
        let command = CommandRef::new(admitted.game_session_id, CommandId::new(1)?);
        let wire = [3, 7];
        assert_eq!(owner.remember_use_wire(command, &wire), Some(()));
        assert_eq!(
            owner.bind_use_receipt(command, &wire, UseReceipt::TaskBoard),
            Some(())
        );
        assert_eq!(
            owner.bind_use_receipt(command, &[3, 8], UseReceipt::CrystalPackage),
            None
        );
        drop(stream);
        assert!(matches!(
            retained_receipt(&owner, admitted),
            Some((_, payload, UseReceipt::TaskBoard)) if payload == wire
        ));
        Ok(())
    }

    #[test]
    fn direct_timed_bind_retains_wire_and_owner() -> Result<(), Box<dyn std::error::Error>> {
        let (owner, admitted, stream) = pending()?;
        let command = CommandRef::new(admitted.game_session_id, CommandId::new(1)?);
        let wire = [3, 7];
        let transaction = [4; 16];
        let binding = [5; 32];
        assert_eq!(
            owner.bind_use_receipt(
                command,
                &wire,
                UseReceipt::TimedItem {
                    transaction,
                    binding,
                    reply: TimedReply::Standalone,
                },
            ),
            Some(())
        );
        drop(stream);
        assert!(matches!(
            retained_receipt(&owner, admitted),
            Some((retained, payload, UseReceipt::TimedItem {
                transaction: retained_transaction,
                binding: retained_binding,
                reply: TimedReply::Standalone,
            })) if retained == command && payload == wire
                && retained_transaction == transaction && retained_binding == binding
        ));
        Ok(())
    }

    #[test]
    fn canonical_use_owners_wait_only_until_a_definitive_result()
    -> Result<(), Box<dyn std::error::Error>> {
        use oteryn_protocol_oteryn::world_object::UseDisposition as D;
        for receipt in [
            UseReceipt::ConsumeTransform(vec![1, 2, 3]),
            UseReceipt::ImbuementItem { binding: [4; 32] },
        ] {
            for disposition in [
                D::Committed,
                D::StaleState,
                D::Occupied,
                D::Rejected,
                D::NotPossible,
            ] {
                let (owner, admitted, _stream) = pending()?;
                let command = CommandRef::new(admitted.game_session_id, CommandId::new(1)?);
                assert_eq!(
                    owner.bind_use_receipt(command, &[1, 2, 3], receipt.clone()),
                    Some(())
                );
                assert!(owner.awaiting_use_receipt(command));
                owner.wait_for_use_receipt(command);
                assert_eq!(owner.complete_item_use(command, disposition), Some(()));
                assert!(!owner.awaiting_use_receipt(command));
            }
        }
        Ok(())
    }

    fn t1_drive_targeted_use_then_craft_fallback(
        receipt: UseReceipt,
    ) -> Result<UseReceipt, Box<dyn std::error::Error>> {
        let (owner, admitted, stream) = pending()?;
        let command = CommandRef::new(admitted.game_session_id, CommandId::new(1)?);
        let wire = [0x55, 0x53, 0x45];

        // This is the same ingress sequence driven by USE routing: retain the real wire,
        // let the selected writer claim it, then let mining delegate to craft after the
        // writer's post-COMMIT acknowledgement disappears.
        assert_eq!(owner.remember_use_wire(command, &wire), Some(()));
        assert_eq!(owner.bind_use_receipt(command, &wire, receipt), Some(()));
        assert_eq!(
            owner.bind_use_receipt(command, &wire, UseReceipt::Craft),
            Some(())
        );
        drop(stream);

        owner
            .pending_use_receipt(admitted.game_session_id, admitted.item_fence)
            .flatten()
            .map(|(_, retained, receipt)| {
                assert_eq!(retained, wire);
                receipt
            })
            .ok_or_else(|| "targeted USE owner was terminalized by craft fallback".into())
    }

    #[test]
    fn t1_filled_scroll_apply_use_keeps_imbuement_item_owner_through_craft_fallback()
    -> Result<(), Box<dyn std::error::Error>> {
        assert!(matches!(
            t1_drive_targeted_use_then_craft_fallback(UseReceipt::ImbuementItem {
                binding: [0x41; 32]
            })?,
            UseReceipt::ImbuementItem { binding } if binding == [0x41; 32]
        ));
        Ok(())
    }

    #[test]
    fn t1_etcher_use_keeps_imbuement_item_owner_through_craft_fallback()
    -> Result<(), Box<dyn std::error::Error>> {
        assert!(matches!(
            t1_drive_targeted_use_then_craft_fallback(UseReceipt::ImbuementItem {
                binding: [0x45; 32]
            })?,
            UseReceipt::ImbuementItem { binding } if binding == [0x45; 32]
        ));
        Ok(())
    }

    #[test]
    fn t1_named_house_destroy_use_keeps_house_owner_through_craft_fallback()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::durability::house_furniture_destroy::HouseDestroyCommand;
        use crate::durability::house_scope_handoff::HouseId;
        use crate::durability::item_mint::TypedDefinitionRef;

        let admitted = session()?;
        let definition = |item| TypedDefinitionRef {
            family: "Item".into(),
            production_key: format!("oteryn:item.tibia.i{item}"),
            revision_ref: "definition-r1".into(),
        };
        let input = HouseDestroyCommand {
            house: HouseId::new(admitted.world_id, "oteryn:content.house.t1_named")
                .ok_or("named house")?,
            command: 1,
            game_session_id: admitted.game_session_id,
            source: [2; 16],
            source_definition: definition(2295),
            target: [3; 16],
            target_definition: definition(2295),
            expected_revision: 1,
            expected_acl_revision: 1,
            roll: 1,
            attack: 40,
            expected_success: true,
            remains: definition(4996),
            decay_target: definition(4995),
            duration_ms: 300_000,
        };
        assert!(matches!(
            t1_drive_targeted_use_then_craft_fallback(UseReceipt::HouseDestroy(
                std::sync::Arc::new(input)
            ))?,
            UseReceipt::HouseDestroy(retained)
                if retained.source_definition.production_key == "oteryn:item.tibia.i2295"
        ));
        Ok(())
    }

    #[test]
    fn t1_craft_fallback_cannot_overwrite_targeted_use_owner()
    -> Result<(), Box<dyn std::error::Error>> {
        assert!(matches!(
            t1_drive_targeted_use_then_craft_fallback(UseReceipt::Imbuement {
                binding: [0x43; 32]
            })?,
            UseReceipt::Imbuement { binding } if binding == [0x43; 32]
        ));
        Ok(())
    }
}
