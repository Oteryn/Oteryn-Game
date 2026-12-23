use std::{num::NonZeroU32, time::Duration};

use super::super::client_e2e_wait::for_events;
use super::{
    AdmittedSession, ComposedFreshAdmission, Harness, PresentationEventKind, ROCKET, TestResult,
    Use, item_rows, run_case,
};
use oteryn_dev_client::client_runtime::world_interaction::{self, Action, Command, Target};
use oteryn_session::SessionEvent;

#[test]
fn client_e2e_w19c_rocket_effect_and_spent_rocket_refusal() -> TestResult {
    run_case(
        Use::RocketClient,
        "client_e2e_w19c_rocket_effect_and_spent_rocket_refusal",
    )
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    rocket: NonZeroU32,
) -> TestResult {
    super::super::source_boss_handoff_fixtures::with_client_peer(
        owner,
        admitted,
        async |mut peer| {
            let source = peer
                .inventory()
                .ok_or("backpack")?
                .entries
                .iter()
                .find(|item| item.item_definition_ref == rocket)
                .ok_or("visible rocket")?
                .handle;
            let mut command = Command {
                action: Action::Use,
                target: Target::Item(source),
                selection: None,
            };
            assert_eq!(
                world_interaction::send(&mut peer, &command).await?,
                "Use: completed"
            );
            let events = for_events(&mut peer, "spent rocket and its effects", |peer, events| {
                peer.inventory()
                    .is_some_and(|items| items.entries.is_empty())
                    && effects(events.to_vec()).len() >= 2
            })
            .await?;
            assert!(
                peer.inventory()
                    .ok_or("backpack after use")?
                    .entries
                    .is_empty()
            );
            assert_eq!(effects(events), [7, 16]);
            let retired = item_rows(h, ROCKET).await?;
            assert_eq!(retired, [(super::id(71).to_vec(), 0, 2)]);

            command.target = Target::Definition(rocket);
            // Two refusals: the first one's publications precede the second result.
            for _ in 0..2 {
                assert_eq!(
                    world_interaction::send(&mut peer, &command).await?,
                    "Use: nothing to use here"
                );
            }
            peer.service_liveness(Duration::from_millis(300)).await?;
            assert!(effects(peer.take_events()).is_empty());
            assert_eq!(item_rows(h, ROCKET).await?, retired);
            Ok(())
        },
    )
    .await?;
    Ok(())
}

fn effects(events: Vec<SessionEvent>) -> Vec<u32> {
    events
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::ItemEffects(delta) => Some(delta.value),
            _ => None,
        })
        .flatten()
        .filter_map(|event| match event.kind {
            PresentationEventKind::MagicEffect { effect_id, .. } => Some(effect_id),
            _ => None,
        })
        .collect()
}
