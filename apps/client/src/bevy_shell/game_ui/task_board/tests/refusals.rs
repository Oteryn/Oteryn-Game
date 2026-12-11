use super::*;

#[test]
fn native_refusal_legacy_task_board_receipt_reaches_the_panel()
-> std::result::Result<(), crate::bevy_shell::game_ui::refusal_tests::Error> {
    use crate::bevy_shell::game_ui::refusal_tests::{Error, play, run, wait_for};
    use oteryn_client_ui::task_board::{Intent, task_board as wire};
    use oteryn_session::CommandStatus;
    run(|| {
        oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
            let (link, commands, outbox) = crate::play::play_channel();
            let request =
                wire::encode_task_board_request(&wire::TaskBoardRequest { action: 2, task: 1 })
                    .map_err(|error| format!("{error:?}"))?;
            let peer = play(
                commands,
                outbox,
                &[72],
                None,
                &[],
                vec![(89, request, CommandStatus::Rejected, vec![])],
            )
            .await?;
            wait_for(|| link.task_board_panel().selected).await?;
            link.task_board_request(Intent::Claim(1));
            wait_for(|| !link.task_board_panel().pending).await?;
            let _transport = peer.await??;
            let panel = link.task_board_panel();
            assert!(panel.selected);
            assert_eq!(
                panel.feedback(),
                Some("The server refused the Task Board action")
            );
            assert!(panel.state.is_none());
            Ok::<(), Error>(())
        })?
    })
}
