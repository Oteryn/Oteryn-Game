use super::*;

/// A move refused by a busy server has no item payload; it is a refusal, not a broken session.
#[test]
fn a_move_refused_by_a_busy_server_leaves_the_session_usable() -> Result<(), BoxError> {
    block_on(async {
        let (client, peer) = item_peer(
            item_snapshot(vec![])?,
            vec![
                inventory_domain(3, &CharacterInventory::default())?,
                container_domain(4, &OpenContainer::default())?,
            ],
            vec![
                ItemStep::Send(Step::ReadCommand),
                ItemStep::Send(Step::Send(encode_command_result(
                    1,
                    41,
                    7,
                    CommandStatus::Rejected,
                    oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL,
                )?)),
            ],
        );
        let mut session = Session::admit(client, item_admission()?).await?;
        let moved = session
            .move_item(&ItemMoveIntent {
                source: handle(41),
                destination: ItemMoveDestination::MainBackpack,
            })
            .await?;
        assert_eq!(moved.outcome, ItemMoveOutcome::Rejected);
        assert_eq!(moved.status, CommandStatus::Rejected);
        assert!(session.ensure_usable().is_ok());
        drop(session);
        peer.await??;
        Ok(())
    })?
}
