use super::{
    AdmittedSession, Case, ClockInput, Dependencies, Duration, FreshAdmissionAuthority, Harness,
    TestResult, debug, prepare_current_session, run, run_case,
};
use oteryn_client_ui::world_light::{ambient_rgb, clock_text};
use oteryn_dev_client::client_runtime::world_light::decode_world_clock;
use oteryn_session::{SessionError, SessionEvent, world_clock::STATE_DOMAIN_WORLD_CLOCK};

#[test]
fn client_e2e_w20a_daylight_transition_and_unavailable_clock() -> TestResult {
    run_case(
        Case::Client,
        "client_e2e_w20a_daylight_transition_and_unavailable_clock",
    )
}

pub(super) async fn exercise(
    h: &Harness,
    admitted: AdmittedSession,
    clock: &ClockInput<'_, '_, '_, '_>,
) -> TestResult {
    let (_, ()) = super::super::source_boss_handoff_fixtures::with_client_peer(clock, admitted, async |mut peer| {
        let join = peer.gated_snapshot(STATE_DOMAIN_WORLD_CLOCK).ok_or("visible clock at join")?;
        let daytime = decode_world_clock(&join.payload).map_err(|error| format!("{error:?}"))?;
        assert_eq!(clock_text(daytime), "17:26");
        assert_eq!(ambient_rgb(daytime), [250; 3]);
        peer.take_events();
        clock.minute.set(Some(1050));
        let dusk = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                peer.service_liveness(Duration::from_millis(50)).await?;
                if let Some(dusk) = peer.take_events().into_iter().find_map(|event| match event {
                    SessionEvent::WorldClock(delta) => Some(delta.value),
                    _ => None,
                }) {
                    break Ok::<_, SessionError>(dusk);
                }
            }
        }).await??;
        assert_eq!(clock_text(dusk), "17:30");
        assert_eq!(ambient_rgb(dusk), [243; 3]);
        clock.minute.set(None);
        let closed = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match peer.service_liveness(Duration::from_millis(50)).await {
                    Ok(()) => assert!(!peer.take_events().iter().any(|event| matches!(event, SessionEvent::WorldClock(_)))),
                    Err(error) => break error,
                }
            }
        }).await?;
        assert!(matches!(closed, SessionError::Io(ref e) if e.kind() == std::io::ErrorKind::UnexpectedEof), "{closed:?}");
        Ok(())
    }).await?;
    let row: (i16, String) = sqlx::query_as(
        "SELECT session_state, current_generation::text FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid",
    ).bind(admitted.game_session_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(
        row,
        (2, admitted.continuity.connection_generation.to_string())
    );
    Ok(())
}

#[test]
fn client_e2e_w20a_join_reads_the_real_world_clock() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(128 << 20)
        .spawn(|| real_clock().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "real World clock case panicked")??;
    Ok(())
}

// No ClockInput here: the composed owner supplies its own UTC fact.
fn real_clock() -> TestResult {
    run(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "f_w20a_real_clock", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let owner = deps.owner(&h, &authority);
        deps.initialize(&owner).await;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let mut admitted = deps.admitted;
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(admitted.game_session_id)
                .await?
                .0;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        admitted.first_entry = crate::gameplay_transport::connection::FirstEntryOutcome::Positioned;
        admitted.continuity.selected_capabilities =
            crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                owner.offered_capabilities(),
                &[6, 19],
            )
            .ok_or("light selection")?;
        let tibian_minutes = || crate::world_clock::now_utc_ms().map(|ms| ms / 2_500);
        let before = tibian_minutes().ok_or("wall clock")?;
        let (_, joined) = super::super::source_boss_handoff_fixtures::with_client_peer(
            &owner,
            admitted,
            async |peer| {
                let join = peer
                    .gated_snapshot(STATE_DOMAIN_WORLD_CLOCK)
                    .ok_or("visible clock at join")?;
                Ok(decode_world_clock(&join.payload).map_err(|error| format!("{error:?}"))?)
            },
        )
        .await?;
        let after = tibian_minutes().ok_or("wall clock")?;
        let since = (u64::from(joined.tibian_minute) + 1_440 - before % 1_440) % 1_440;
        assert!(
            since <= after - before,
            "join minute {} is outside the real clock",
            joined.tibian_minute
        );
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
