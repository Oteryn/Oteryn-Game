use std::num::NonZeroU32;

use super::super::{
    TestResult, client_e2e_combat_wait as combat_wait,
    fixture::Harness,
    item_cosmetics_fixtures::{self, positive},
    source_boss_handoff_fixtures::with_client_peer,
};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_dev_client::client_runtime::world_interaction::{self, Action, Command, Target};

#[test]
fn client_e2e_w19d_mount_token_unlock_and_spent_token_refusal() -> TestResult {
    item_cosmetics_fixtures::run_all(
        false,
        false,
        Some(positive::Case::ClientMount(|owner, h, admitted, source| {
            Box::pin(exercise(owner, h, admitted, source))
        })),
    )
}

async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: AdmittedSession,
    source: NonZeroU32,
) -> TestResult {
    let (end, ()) = with_client_peer(owner, admitted, async |mut peer| {
        let token = peer
            .inventory()
            .ok_or("backpack")?
            .entries
            .iter()
            .find(|entry| entry.item_definition_ref == source)
            .ok_or("mount token")?;
        let mut use_token = Command {
            action: Action::Use,
            target: Target::Item(token.handle),
            selection: None,
        };
        assert_eq!(
            world_interaction::send(&mut peer, &use_token).await?,
            "Use: completed"
        );
        combat_wait::for_client_state(&mut peer, "spent mount token", |peer| {
            peer.inventory().is_some_and(|items| {
                items
                    .entries
                    .iter()
                    .all(|entry| entry.item_definition_ref != source)
            })
        })
        .await?;
        assert!(
            peer.inventory()
                .ok_or("updated backpack")?
                .entries
                .iter()
                .all(|entry| entry.item_definition_ref != source)
        );
        assert_eq!(positive::item_quantity(h, 71).await?, 0);
        assert_eq!(positive::grant_count(h).await?, 1);
        assert_eq!(positive::receipt_count(h).await?, 1);

        use_token.target = Target::Definition(source);
        assert_eq!(
            world_interaction::send(&mut peer, &use_token).await?,
            "Use: nothing to use here"
        );
        assert!(
            peer.inventory()
                .ok_or("backpack after refusal")?
                .entries
                .iter()
                .all(|entry| entry.item_definition_ref != source)
        );
        assert_eq!(positive::grant_count(h).await?, 1);
        assert_eq!(positive::receipt_count(h).await?, 1);
        Ok(())
    })
    .await?;
    let crate::gameplay_transport::connection::ConnectionEnd::AdmittedThenDisconnected(retained) =
        end
    else {
        return Err(format!("mount token connection ended: {end:?}").into());
    };
    assert!(
        positive::appearance(owner, &retained)
            .await?
            .catalogue
            .mounts
            .iter()
            .any(|key| key == "oteryn:content.mount.sparkion_mount")
    );
    Ok(())
}
