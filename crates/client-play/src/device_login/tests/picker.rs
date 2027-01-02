//! The character list after play, on the device sign-in that this run still holds.
use super::*;
use crate::character_selection::SelectionAction;
use crate::native_entry::test_support::{Stack, authorize_selection};
use crate::reentry::Reentry;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Enters the owned character from the list that follows a session, `services` first.
fn enter_from_the_list(
    services: bool,
    change: impl FnOnce(&mut crate::NativeLoginConfig) + Send + 'static,
) -> TestResult {
    on_large_stack(move || {
        let stack = Stack::start_two_channels()?;
        let mut config = stack.config();
        tokio::runtime::Runtime::new()?.block_on(async {
            let mut responses = vec![(200, changed_response(&credential('A'), false)?)];
            if services {
                responses.push((200, changed_response(&credential('I'), false)?));
            }
            responses.push((200, changed_response(&credential('E'), true)?));
            let server = Server::start(responses).await?;
            let root = tempfile::tempdir()?;
            let vault = Arc::new(MemoryVault::default());
            vault::Vault::write(vault.as_ref(), &enrollment_response()?)
                .map_err(std::io::Error::other)?;
            let character = config.character_id.clone();
            let chosen = character.clone();
            let lists = Arc::new(AtomicUsize::new(0));
            let shown = lists.clone();
            config.select_character = Arc::new(move |_, _, _| {
                if shown.fetch_add(1, Ordering::SeqCst) == 0 && services {
                    SelectionAction::AccountServices
                } else {
                    SelectionAction::Play {
                        character_id: chosen.clone(),
                        channel_id: None,
                    }
                }
            });
            // The services sign-in is not completed; the player goes back to the list.
            config.open_browser = Arc::new(|_| false);
            config.account_services = Arc::new(|_, _| crate::account_services::Action::Back);
            config.device_sessions = Arc::new(manager(vault, root.path().into()));
            config.session_options = Some(options());
            config.preference_path = None;
            change(&mut config);
            let config = Reentry::prepare_attempt(config, true);

            let (entered, _) = authorize_selection(&server.client, &config).await?;
            assert_eq!(entered, character);
            assert_eq!(lists.load(Ordering::SeqCst), 1 + usize::from(services));
            server.finish().await?;
            Ok(())
        })
    })
}

#[test]
fn the_list_after_play_enters_another_character_than_the_configured_one() -> TestResult {
    enter_from_the_list(false, |config| {
        config.character_id = "01890a5d-ac96-774b-bcce-b302099a805b".into();
    })
}

#[test]
fn back_from_account_services_returns_to_the_list_of_a_lost_session() -> TestResult {
    enter_from_the_list(true, |config| config.reconnect_only = true)
}
