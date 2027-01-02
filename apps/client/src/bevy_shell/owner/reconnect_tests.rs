use super::admission_tests::{
    EXPLICIT_CHARACTER, poll_authorize_until, sign_in, sign_in_with_explicit_character,
};
use super::*;
use crate::{
    GameplayEntryError,
    account_services::test_server::{TestResult, test_thread},
    native_entry::test_support::Stack,
};
use oteryn_platform_client::native_login::PublicClass;
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

const LOST: PlayEnd = PlayEnd::Ended(PublicClass::SessionUnavailable);

fn seconds(count: u64) -> Duration {
    Duration::from_secs(count)
}

fn signed_in(stack: &Stack) -> Result<HostOwner, Box<dyn std::error::Error>> {
    stack.set_training_roster(true);
    sign_in_with_explicit_character(stack)
}

/// A session that lost its transport, or that the server ended with an error (`refused`).
fn ended_play(refused: bool) -> Result<ActivePlay, Box<dyn std::error::Error>> {
    use oteryn_protocol_oteryn::{FoundationProtocolError, encode_protocol_error};
    let refusal = encode_protocol_error(FoundationProtocolError::MalformedFrame, 1)?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let link = rt.block_on(async {
        let (link, mut peer, task) = crate::play::PlayLink::fixture_start_wire(&[6])
            .await
            .map_err(|error| error.to_string())?;
        if refused {
            oteryn_session::write_frame(&mut peer, &refusal)
                .await
                .map_err(|error| error.to_string())?;
        } else {
            drop(peer);
        }
        task.await.map_err(|error| error.to_string())?;
        Ok::<_, String>(link)
    })?;
    let report = link.terminal_report().ok_or("terminal report")?;
    assert_eq!(report.transport_lost, !refused);
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.set_preference_character([4; 16]);
    Ok(ActivePlay { view, link })
}

fn end_play(owner: &mut HostOwner, end: PlayEnd) -> TestResult {
    owner.settings.preferences.miscellaneous.stay_logged_in = true;
    owner.play = Some(ended_play(false)?);
    owner.finish_play(end);
    Ok(())
}

fn attempting(owner: &HostOwner) -> bool {
    owner.entry.as_ref().is_some_and(Reentry::is_entering)
}

/// Starts the attempt that is due at `now`.
fn start(owner: &mut HostOwner, now: Instant) {
    assert!(!attempting(owner));
    owner.poll_reconnect(now);
    assert!(attempting(owner), "{}", owner.status);
    assert_eq!(owner.status, "Connection lost. Reconnecting…");
}

/// Lets the running attempt end by itself and delivers its result at `now`.
fn settle(owner: &mut HostOwner, now: Instant) -> TestResult {
    let deadline = Instant::now() + seconds(20);
    while attempting(owner) {
        assert!(owner.selection.pending().is_none(), "a picker opened");
        owner.poll_admission(now);
        if Instant::now() >= deadline {
            return Err("the reconnect attempt did not end".into());
        }
        std::thread::yield_now();
    }
    Ok(())
}

fn assert_retry_in(owner: &HostOwner, count: u64) {
    assert_eq!(
        owner.status,
        format!("Connection lost. Trying to reconnect in {count}s.")
    );
    assert_eq!(owner.login.form.message(), owner.status);
    assert_eq!(owner.phase, Phase::Entering);
    assert!(owner.login.visible && owner.login.form.pending());
    assert!(owner.login.form.alert().is_none());
}

fn assert_stopped(owner: &mut HostOwner, later: Instant) {
    assert_eq!(owner.phase, Phase::Offline, "{}", owner.status);
    assert!(owner.login.visible && !owner.login.form.pending());
    assert!(owner.login.form.alert().is_some());
    owner.poll_reconnect(later);
    assert!(!attempting(owner), "an ended reconnect started again");
    assert_eq!(owner.phase, Phase::Offline);
}

#[test]
fn a_failed_reconnect_tries_again_after_a_longer_delay_without_a_browser() -> TestResult {
    test_thread(|| {
        let stack = Stack::start_two_channels()?;
        stack.set_training_roster(true);
        let browsers = Arc::new(AtomicUsize::new(0));
        let mut config = stack.config();
        config.character_id = EXPLICIT_CHARACTER.into();
        let (opened, open) = (browsers.clone(), config.open_browser.clone());
        config.open_browser = Arc::new(move |url| {
            opened.fetch_add(1, Ordering::SeqCst);
            open(url)
        });
        let mut owner = sign_in(&stack, config)?;
        // Nothing answers any more: every attempt fails on the network.
        stack.finish();

        let before = Instant::now();
        end_play(&mut owner, LOST)?;
        let mut now = Instant::now() + seconds(3);
        assert_retry_in(&owner, 3);
        owner.poll_reconnect(before + seconds(2));
        assert!(!attempting(&owner), "the attempt started too early");
        for delay in [5, 10, 15, 15] {
            start(&mut owner, now);
            settle(&mut owner, now)?;
            assert_retry_in(&owner, delay);
            owner.poll_reconnect(now + seconds(delay - 1));
            assert_retry_in(&owner, 1);
            assert!(!attempting(&owner), "the attempt started too early");
            now += seconds(delay);
        }
        assert_eq!(browsers.load(Ordering::SeqCst), 1, "only the sign-in");
        owner.close();
        Ok(())
    })
}

#[test]
fn a_reconnect_without_a_remembered_device_stops_and_opens_no_browser() -> TestResult {
    test_thread(|| {
        let stack = Stack::start_two_channels()?;
        let mut owner = signed_in(&stack)?;
        let tokens = |stack: &Stack| {
            stack
                .requests()
                .iter()
                .filter(|request| request.starts_with("POST /oauth/token"))
                .count()
        };
        assert_eq!(tokens(&stack), 1);
        end_play(&mut owner, LOST)?;
        let now = Instant::now() + seconds(3);
        start(&mut owner, now);
        settle(&mut owner, now)?;
        let refusal = GameplayEntryError::Rejected(PublicClass::AuthenticationRequired);
        assert!(owner.status.ends_with(&error_text(refusal)));
        assert_stopped(&mut owner, now + seconds(200));
        assert_eq!(tokens(&stack), 1, "the browser sign-in ran again");
        owner.close();
        stack.finish();
        Ok(())
    })
}

#[test]
fn only_a_reason_that_can_pass_keeps_the_reconnect_running() -> TestResult {
    use GameplayEntryError as Error;
    test_thread(|| {
        let stack = Stack::start_two_channels()?;
        let mut owner = signed_in(&stack)?;
        stack.finish();
        for (again, error) in [
            (true, Error::DirectoryUnavailable),
            (true, Error::DirectoryRequestFailed),
            (true, Error::TopologyUnavailable),
            (true, Error::ChannelFull),
            (true, Error::AccountCharacterConflict),
            (true, Error::Rejected(PublicClass::TemporarilyUnavailable)),
            (true, Error::Rejected(PublicClass::SessionUnavailable)),
            (true, Error::Rejected(PublicClass::CharacterAlreadyActive)),
            (false, Error::Rejected(PublicClass::AuthenticationRequired)),
            (false, Error::Rejected(PublicClass::RetryLogin)),
            (false, Error::PremiumRequired { feature: None }),
            (false, Error::PreselectedCharacterUnavailable),
            (false, Error::CharacterWorldMismatch),
            (false, Error::WorldUnavailable),
            (false, Error::TopologySelectionRequired),
            (false, Error::DirectoryEmpty),
            (false, Error::DirectoryDisabled),
            (false, Error::DirectoryInvalid),
            (false, Error::NativeProtocolUnavailable),
            (false, Error::InvalidConfiguration),
            (
                false,
                Error::Maintenance {
                    retry_at: Instant::now() + seconds(600),
                },
            ),
            (false, Error::Rejected(PublicClass::ClientUpdateRequired)),
            (
                false,
                Error::ClientUpdateRequired {
                    manual_download_url: "https://oteryn.com/download".into(),
                    updater_started: false,
                },
            ),
        ] {
            // Each case is its own first loss.
            owner.reconnect = Default::default();
            owner.login.form.finish(Ok(()));
            end_play(&mut owner, LOST)?;
            let now = Instant::now() + seconds(3);
            start(&mut owner, now);
            let entry = owner.entry.as_mut().ok_or("entry")?;
            entry.answer_attempt(error.clone())?;
            owner.poll_admission(now);
            if again {
                assert_retry_in(&owner, 5);
            } else {
                let text = error_text(error.clone());
                assert!(owner.status.ends_with(&text), "{error:?}: {}", owner.status);
                assert_stopped(&mut owner, now + seconds(200));
            }
        }
        owner.close();
        Ok(())
    })
}

#[test]
fn an_automatic_reconnect_can_be_cancelled_while_it_waits() -> TestResult {
    test_thread(|| {
        let stack = Stack::start_two_channels()?;
        let mut owner = signed_in(&stack)?;
        end_play(&mut owner, LOST)?;
        assert_retry_in(&owner, 3);
        owner.cancel_login();
        // The explicit cancel still forgets the remembered device.
        assert!(owner.forget_intent.is_some());
        assert_stopped(&mut owner, Instant::now() + seconds(200));
        poll_authorize_until(&mut owner, |owner| owner.forget_intent.is_none())?;
        assert_stopped(&mut owner, Instant::now() + seconds(200));
        owner.close();
        stack.finish();
        Ok(())
    })
}

#[test]
fn an_automatic_reconnect_can_be_cancelled_while_it_enters() -> TestResult {
    test_thread(|| {
        let stack = Stack::start_two_channels()?;
        let mut owner = signed_in(&stack)?;
        stack.finish();
        end_play(&mut owner, LOST)?;
        start(&mut owner, Instant::now() + seconds(3));
        owner.cancel_login();
        assert!(owner.forget_intent.is_some());
        poll_authorize_until(&mut owner, |owner| owner.phase != Phase::Entering)?;
        assert_stopped(&mut owner, Instant::now() + seconds(200));
        owner.close();
        Ok(())
    })
}

#[test]
fn a_logout_a_server_end_or_the_option_off_starts_no_reconnect() -> TestResult {
    test_thread(|| {
        let stack = Stack::start_two_channels()?;
        let mut owner = signed_in(&stack)?;
        // A kick or another refusal by the server.
        owner.play = Some(ended_play(true)?);
        owner.settings.preferences.miscellaneous.stay_logged_in = true;
        owner.finish_play(LOST);
        assert_stopped(&mut owner, Instant::now() + seconds(200));

        end_play(&mut owner, PlayEnd::LogoutUnconfirmed)?;
        assert_stopped(&mut owner, Instant::now() + seconds(200));

        owner.settings.preferences.miscellaneous.stay_logged_in = false;
        owner.play = Some(ended_play(false)?);
        owner.finish_play(LOST);
        assert_stopped(&mut owner, Instant::now() + seconds(200));

        // Switched off during the wait.
        end_play(&mut owner, LOST)?;
        assert!(owner.reconnect.waiting());
        owner.settings.preferences.miscellaneous.stay_logged_in = false;
        owner.poll_reconnect(Instant::now() + seconds(3));
        assert_stopped(&mut owner, Instant::now() + seconds(200));

        // A confirmed logout opens the character picker, not a reconnect.
        end_play(&mut owner, PlayEnd::LoggedOut)?;
        assert!(!owner.reconnect.waiting());
        assert!(!owner.status.starts_with("Connection lost."));
        owner.close();
        stack.finish();
        Ok(())
    })
}

#[test]
fn a_return_resets_the_delays_but_a_new_loss_waits_out_the_minute() -> TestResult {
    test_thread(|| {
        let stack = Stack::start_two_channels()?;
        let mut owner = signed_in(&stack)?;
        stack.finish();
        end_play(&mut owner, LOST)?;
        let attempt = Instant::now() + seconds(3);
        start(&mut owner, attempt);
        settle(&mut owner, attempt)?;
        assert_retry_in(&owner, 5);

        let ActivePlay { view, link } = ended_play(false)?;
        owner.finish_admission(Ok((view, link)), None);
        assert_eq!(owner.phase, Phase::Playing);
        assert!(!owner.reconnect.waiting());

        end_play(&mut owner, LOST)?;
        assert_eq!(owner.phase, Phase::Entering);
        owner.poll_reconnect(attempt + seconds(59));
        assert_retry_in(&owner, 1);
        assert!(!attempting(&owner), "the drop loop was not slowed down");
        start(&mut owner, attempt + seconds(60));
        settle(&mut owner, attempt + seconds(60))?;
        assert_retry_in(&owner, 5);
        owner.close();
        Ok(())
    })
}

#[test]
fn a_reconnect_past_its_limit_ends_in_the_login_form() -> TestResult {
    test_thread(|| {
        let stack = Stack::start_two_channels()?;
        let mut owner = signed_in(&stack)?;
        stack.finish();
        let before = Instant::now();
        end_play(&mut owner, LOST)?;
        let after = Instant::now();
        start(&mut owner, after + seconds(3));
        // The next attempt still fits into five minutes, the one after it does not.
        settle(&mut owner, before + seconds(290))?;
        assert_retry_in(&owner, 5);
        start(&mut owner, before + seconds(295));
        settle(&mut owner, after + seconds(296))?;
        let text = error_text(GameplayEntryError::DirectoryRequestFailed);
        assert!(owner.status.ends_with(&text), "{}", owner.status);
        assert_stopped(&mut owner, after + seconds(900));
        owner.close();
        Ok(())
    })
}

#[test]
fn an_overdue_reconnect_does_not_start_after_its_limit() -> TestResult {
    test_thread(|| {
        let stack = Stack::start_two_channels()?;
        let mut owner = signed_in(&stack)?;
        stack.finish();
        end_play(&mut owner, LOST)?;
        assert_retry_in(&owner, 3);
        // The client stood still from here until the five minutes were over.
        let late = Instant::now() + seconds(301);
        owner.poll_reconnect(late);
        assert!(!attempting(&owner), "an attempt started after the limit");
        assert!(!owner.reconnect.waiting());
        assert_stopped(&mut owner, late + seconds(200));
        owner.close();
        Ok(())
    })
}

#[test]
fn the_countdown_keeps_telling_what_may_have_happened_before_the_loss() -> TestResult {
    test_thread(|| {
        let stack = Stack::start_two_channels()?;
        let mut owner = signed_in(&stack)?;
        owner.settings.preferences.miscellaneous.stay_logged_in = true;
        let play = ended_play(false)?;
        play.link.fixture_uncertain_sale();
        let advice = play.link.outcome_advice();
        assert!(!advice.is_empty());
        owner.play = Some(play);
        owner.finish_play(LOST);
        assert!(owner.status.starts_with("Connection lost."));
        assert!(owner.status.contains(&advice), "{}", owner.status);
        assert!(owner.login.form.message().contains(&advice));
        owner.poll_reconnect(Instant::now() + seconds(3));
        assert!(owner.status.contains(&advice), "{}", owner.status);
        owner.close();
        stack.finish();
        Ok(())
    })
}
