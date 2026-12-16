// The shared fixture offers additional admission variants to its other callers.
#[allow(dead_code)]
#[path = "support/world_item_actions.rs"]
mod support;

use oteryn_client_runtime::world_interaction::{Action, Command, Target, send};
use oteryn_session::{container_tree, read_frame, write_frame};
use support::{
    BoxError, GAME_SESSION, envelope, field, handle, joined_with_capabilities, message, run, scalar,
};
use tokio::io::AsyncReadExt;

#[test]
fn native_look_replays_multiline_inscription_and_spellbook_and_dismisses_removed_item()
-> Result<(), BoxError> {
    run(|| async {
        // Command-result payload bytes, including the LOOK text field and its wire length.
        let inscription = b"\x0a\x3bYou see a golden goblet.\nIt weighs 2.10 oz.\nAwarded to Ada.";
        let spellbook = b"\x0a\x6aSpells for Level 8\n  exura - Light Healing : 20\n\nSpells for Level 14\n  utevo gran lux - Great Light : 60\n\n";
        let (mut session, mut peer) = joined_with_capabilities(None, &[28]).await?;
        let inscription_target = Command {
            target: Target::Item(handle(10)),
            action: Action::Look,
            selection: None,
        };
        let spellbook_target = Command {
            target: Target::Item(handle(2)),
            ..inscription_target.clone()
        };

        let server = tokio::spawn(async move {
            for (command, item, payload) in [
                (7, 10, inscription.as_slice()),
                (8, 2, spellbook.as_slice()),
            ] {
                let request = message(&[
                    scalar(1, command),
                    scalar(2, 30),
                    field(4, &scalar(1, item)),
                    field(16, &GAME_SESSION),
                ]);
                assert_eq!(read_frame(&mut peer).await?, envelope(7, 1, 0, &request));
                let result = message(&[scalar(1, command), scalar(2, 1), field(5, payload)]);
                write_frame(&mut peer, &envelope(8, 1, 34 + command, &result)).await?;
            }
            let replacement = container_tree::encode_container_views(&support::views(11))
                .map_err(|error| format!("container replacement: {error:?}"))?;
            let delta = message(&[
                scalar(1, 14),
                scalar(2, 1),
                scalar(3, 2),
                scalar(4, 1),
                field(5, &replacement),
            ]);
            write_frame(&mut peer, &envelope(9, 1, 43, &delta)).await?;
            Ok::<_, BoxError>(peer)
        });

        assert_eq!(
            send(&mut session, &inscription_target).await?,
            "You see a golden goblet.\nIt weighs 2.10 oz.\nAwarded to Ada."
        );
        assert_eq!(
            send(&mut session, &spellbook_target).await?,
            "Spells for Level 8\n  exura - Light Healing : 20\n\nSpells for Level 14\n  utevo gran lux - Great Light : 60\n\n"
        );
        let mut peer = server.await??;
        assert_eq!(
            send(&mut session, &inscription_target).await?,
            "Target changed"
        );
        assert_eq!(session.next_command_id(), 9);
        drop(session);
        let mut sent = Vec::new();
        peer.read_to_end(&mut sent).await?;
        assert!(sent.is_empty(), "stale LOOK was written");
        Ok(())
    })
}
