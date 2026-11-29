//! Malformed inventory updates must leave the applied inventory intact.
use super::*;

#[test]
fn m09_malformed_inventory_retains_last_applied_value() -> Result<(), BoxError> {
    block_on(async {
        let decoded = CharacterInventory {
            main_backpack: Some(entry(1, 2854, 1)),
            entries: vec![entry(3, 3578, 1)],
            equipment: vec![],
        };
        let (client, peer) = item_peer(
            item_snapshot(vec![])?,
            vec![inventory_domain(3, &decoded)?],
            vec![
                ItemStep::Send(Step::ReadCommand),
                ItemStep::Send(use_result(41, 7, UseDisposition::NothingToUse)?),
                ItemStep::Send(Step::Send(encode_state_delta(
                    1,
                    42,
                    STATE_DOMAIN_CHARACTER_INVENTORY,
                    3,
                    4,
                    item_view::DELTA_TYPE_CHARACTER_INVENTORY_V1,
                    &[0xff],
                )?)),
            ],
        );
        let mut session = Session::admit(client, item_admission()?).await?;
        let outcome = session.use_object(b"water", 1).await?;
        assert_eq!(outcome.disposition, UseDisposition::NothingToUse);
        assert!(
            session
                .service_liveness(Duration::from_millis(200))
                .await
                .is_err()
        );
        assert_eq!(session.inventory(), Some(&decoded));
        drop(session);
        peer.await??;
        Ok(())
    })?
}
