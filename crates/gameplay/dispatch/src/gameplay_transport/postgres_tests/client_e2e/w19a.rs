use std::{num::NonZeroU32, time::Duration};

use super::super::client_e2e_combat_wait as combat_wait;
use super::{Case, TestResult, run_cases_with_client};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_dev_client::client_runtime::world_interaction::{self, Action, Command, Target};

#[test]
fn client_e2e_w19a_music_box_reward_and_consumed_source_refusal() -> TestResult {
    run_cases_with_client(
        "client_e2e_w19a_music_box_reward_and_consumed_source_refusal",
        [Case::Weighted {
            nonce: 150,
            item: "oteryn:item.tibia.i3420",
            count: 1,
        }],
        true,
    )
}

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    source: NonZeroU32,
    rewards: &[(NonZeroU32, u32)],
) -> TestResult {
    super::super::source_boss_handoff_fixtures::with_client_peer(
        owner,
        admitted,
        async |mut peer| {
            let source_handle = peer
                .inventory()
                .ok_or("initial backpack")?
                .entries
                .iter()
                .find(|item| item.item_definition_ref == source)
                .ok_or("visible reward box")?
                .handle;
            let opened = world_interaction::send(
                &mut peer,
                &Command {
                    action: Action::Use,
                    target: Target::Item(source_handle),
                    selection: None,
                },
            )
            .await?;
            assert_eq!(opened, "Use: completed");
            let inventory =
                |peer: &oteryn_session::Session<tokio::io::DuplexStream>| -> TestResult<Vec<_>> {
                    Ok(peer
                        .inventory()
                        .ok_or("backpack")?
                        .entries
                        .iter()
                        .map(|item| (item.item_definition_ref, item.count.get()))
                        .collect())
                };
            combat_wait::for_client_state(
                &mut peer,
                "reward in backpack",
                |peer| matches!(inventory(peer), Ok(items) if items == rewards),
            )
            .await?;
            assert_eq!(inventory(&peer)?, rewards);
            // Two refusals: the first one's publications precede the second result.
            for _ in 0..2 {
                let refused = world_interaction::send(
                    &mut peer,
                    &Command {
                        action: Action::Use,
                        target: Target::Definition(source),
                        selection: None,
                    },
                )
                .await?;
                assert_eq!(refused, "Use: nothing to use here");
            }
            peer.service_liveness(Duration::from_millis(100)).await?;
            assert_eq!(inventory(&peer)?, rewards);
            Ok(())
        },
    )
    .await?;
    Ok(())
}
