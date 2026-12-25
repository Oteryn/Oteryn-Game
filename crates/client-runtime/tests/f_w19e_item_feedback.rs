// This test reuses admission and frame helpers from the item-action fixture.
#[allow(dead_code)]
#[path = "support/world_item_actions.rs"]
mod support;

use oteryn_client_runtime::world_interaction::{self, Action, Command, Target};
use oteryn_session::{Session, SessionStream, read_frame, write_frame};
use std::time::Duration;
use support::{BoxError, GAME_SESSION, envelope, field, handle, joined, message, run, scalar};

struct Exchange {
    source: u64,
    target: Option<u64>,
    before: &'static [u8],
    intent: &'static [u8],
    result: &'static [u8],
    after: &'static [u8],
    carried_before: &'static [(u64, u32, u32)],
    carried_after: &'static [(u64, u32, u32)],
    text: &'static str,
}

// Captured from f_w19e_lottery's PostgreSQL cases with OTERYN_W19E_RECORD=1.
// The inventory tuples pin the captured handle, native definition reference, and count.
const TICKET_BEFORE: &[u8] = &[
    10, 8, 8, 1, 16, 239, 128, 1, 24, 1, 18, 8, 8, 2, 16, 189, 232, 1, 24, 1,
];
const EXCHANGES: &[Exchange] = &[
    Exchange {
        source: 2,
        target: None,
        before: TICKET_BEFORE,
        intent: &[18, 2, 8, 2],
        result: &[8, 1],
        after: &[
            10, 8, 8, 1, 16, 239, 128, 1, 24, 1, 18, 8, 8, 4, 16, 190, 232, 1, 24, 1,
        ],
        carried_before: &[(2, 29757, 1)],
        carried_after: &[(4, 29758, 1)],
        text: "Use: completed",
    },
    Exchange {
        source: 2,
        target: None,
        before: TICKET_BEFORE,
        intent: &[18, 2, 8, 2],
        result: &[8, 1],
        after: &[10, 8, 8, 1, 16, 239, 128, 1, 24, 1],
        carried_before: &[(2, 29757, 1)],
        carried_after: &[],
        text: "Use: completed",
    },
    Exchange {
        source: 3,
        target: Some(2),
        before: &[
            10, 8, 8, 1, 16, 239, 128, 1, 24, 1, 18, 8, 8, 2, 16, 183, 129, 2, 24, 1, 18, 8, 8, 3,
            16, 189, 130, 2, 24, 2,
        ],
        intent: &[18, 2, 8, 3, 34, 4, 26, 2, 8, 2],
        result: &[8, 1],
        after: &[
            10, 8, 8, 1, 16, 239, 128, 1, 24, 1, 18, 8, 8, 5, 16, 201, 159, 1, 24, 1, 18, 8, 8, 3,
            16, 189, 130, 2, 24, 1,
        ],
        carried_before: &[(2, 32951, 1), (3, 33085, 2)],
        carried_after: &[(5, 20425, 1), (3, 33085, 1)],
        text: "Use with: completed",
    },
];

#[test]
fn f_w19e_winning_losing_and_rust_removal_use_replies_update_client_inventory()
-> Result<(), BoxError> {
    run(|| async {
        for exchange in EXCHANGES {
            let (mut session, mut peer) = joined().await?;
            let source = handle(exchange.source);
            let command = Command {
                target: Target::Item(exchange.target.map_or(source, handle)),
                action: exchange
                    .target
                    .map_or(Action::Use, |_| Action::UseOn(source)),
                selection: None,
            };

            write_frame(&mut peer, &inventory_delta(41, 1, 2, exchange.before)).await?;
            session.wait_for_events(Duration::from_secs(1)).await?;
            assert_eq!(carried(&session)?, exchange.carried_before);

            let server = tokio::spawn(async move {
                let request = message(&[
                    scalar(1, 7),
                    scalar(2, 2),
                    field(4, exchange.intent),
                    field(16, &GAME_SESSION),
                ]);
                assert_eq!(read_frame(&mut peer).await?, envelope(7, 1, 0, &request));
                let result = message(&[scalar(1, 7), scalar(2, 1), field(5, exchange.result)]);
                write_frame(&mut peer, &envelope(8, 1, 42, &result)).await?;
                write_frame(&mut peer, &inventory_delta(43, 2, 3, exchange.after)).await?;
                Ok::<_, BoxError>(peer)
            });
            assert_eq!(
                world_interaction::send(&mut session, &command).await?,
                exchange.text
            );
            let _peer = server.await??;
            session.wait_for_events(Duration::from_secs(1)).await?;
            assert_eq!(carried(&session)?, exchange.carried_after);
        }
        Ok(())
    })
}

fn inventory_delta(sequence: u64, base: u64, new: u64, payload: &[u8]) -> Vec<u8> {
    envelope(
        9,
        1,
        sequence,
        &message(&[
            scalar(1, 9),
            scalar(2, base),
            scalar(3, new),
            scalar(4, 1),
            field(5, payload),
        ]),
    )
}

fn carried<S: SessionStream>(session: &Session<S>) -> Result<Vec<(u64, u32, u32)>, BoxError> {
    Ok(session
        .inventory()
        .ok_or("admitted inventory")?
        .entries
        .iter()
        .map(|entry| {
            (
                entry.handle.get(),
                entry.item_definition_ref.get(),
                entry.count.get(),
            )
        })
        .collect())
}
