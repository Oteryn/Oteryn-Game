//! What a terminal release checks again when it is repeated, or when the world went on meanwhile.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, track};
use crate::durability::character_last_position::LastPositionCell;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::channel_journal::{ChannelJournal, Play, Timing};
use crate::gameplay_transport::connection::{
    ControlLossResult, FreshAdmissionAuthority, GraceExpiryResult,
};
use crate::gameplay_transport::{
    FenceHold, FenceStep, ReleaseAttempt, TerminalRelease, item_fence_of,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::last_position::Saved;

/// Run `drive` with an admitted player who stands in the world.
fn with_player(
    name: &'static str,
    schema: &'static str,
    drive: impl AsyncFnOnce(&Harness, &ComposedFreshAdmission<'_, '_, '_>, &Dependencies) -> TestResult
    + Send
    + 'static,
) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        run(async move |admin| {
            let h = Harness::create_with_admission_seed(admin, schema, true, false).await?;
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
            owner
                .runtime
                .lock()
                .await
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            track(&owner, &deps)?;
            drive(&h, &owner, &deps).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}

async fn logout_hold(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
) -> TestResult<(TerminalRelease, FenceHold)> {
    let controller = deps.admitted.controller.ok_or("controller")?;
    let release = TerminalRelease::Logout(controller.transport);
    let token = release
        .fence(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    Ok((
        release,
        FenceHold::new(deps.admitted.game_session_id, token),
    ))
}

#[test]
fn a_repeated_release_does_not_stop_the_equipment_clock_again_postgres() -> TestResult {
    with_player("release-clock-once", "release_clock_once", clock_once)
}

async fn clock_once(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
) -> TestResult {
    let session = deps.admitted.game_session_id;
    let (release, mut hold) = logout_hold(owner, deps).await?;
    assert!(matches!(
        owner
            .fence_transition(deps.actor, &mut hold, true, true)
            .await,
        FenceStep::Fenced
    ));
    // The first attempt stopped the clock and fenced; a refresh came after it. This owner has no
    // content, so a second checkpoint could only refuse.
    owner
        .states
        .timed_items
        .sessions
        .lock()
        .await
        .entry(session)
        .or_default()
        .refresh_equipment = true;
    assert!(!owner.stop_timed_actor(deps.actor, session).await);
    let store = FreshAdmissionStore::from_root(h.root.clone());
    assert!(matches!(
        Box::pin(owner.release_attempt(
            &deps.admitted,
            &store,
            release,
            &mut hold,
            &mut None,
            &mut None,
        ))
        .await,
        ReleaseAttempt::Done(GraceExpiryResult::Released)
    ));
    Ok(())
}

#[test]
fn a_hit_after_the_preflight_keeps_the_player_in_the_world_postgres() -> TestResult {
    with_player("release-late-hit", "release_late_hit", late_hit)
}

async fn late_hit(
    _h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
) -> TestResult {
    let session = deps.admitted.game_session_id;
    let (_, mut hold) = logout_hold(owner, deps).await?;
    {
        let runtime = owner.runtime.lock().await;
        assert!(owner.states.attack.lock().await.restore_in_fight(
            &runtime,
            deps.actor,
            session,
            owner.owner_now(),
            60_000_000,
        ));
    }
    for logout in [true, false] {
        assert!(matches!(
            owner
                .fence_transition(deps.actor, &mut hold, logout, true)
                .await,
            FenceStep::Wait
        ));
        assert!(!hold.held);
    }
    // A staff kick does not wait for the fight.
    assert!(matches!(
        owner
            .fence_transition(deps.actor, &mut hold, false, false)
            .await,
        FenceStep::Fenced
    ));
    Ok(())
}

#[test]
fn a_collected_step_is_as_old_as_the_look_before_it_postgres() -> TestResult {
    with_player("step-age", "step_age", step_age)
}

async fn step_age(
    _h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
) -> TestResult {
    let before = std::time::Instant::now()
        .checked_sub(std::time::Duration::from_secs(8))
        .ok_or("clock")?;
    {
        let mut tracks = owner
            .states
            .last_positions
            .tracks
            .lock()
            .map_err(|_| "tracks")?;
        let track = tracks
            .get_mut(&deps.admitted.game_session_id)
            .ok_or("tracked")?;
        (track.checked, track.stood_at, track.written) = (before, before, None);
    }
    let journal = {
        let runtime = owner.runtime.lock().await;
        let binding = runtime.binding();
        ChannelJournal::new(
            true,
            binding.runtime_scope(),
            binding.scope_generation(),
            None,
            Timing::default(),
        )
    };
    owner.record_positions(&journal).await;
    assert_eq!(journal.play(), Play::Brake);
    Ok(())
}

#[test]
fn a_place_that_no_look_can_take_is_told_and_never_stops_the_channel_postgres() -> TestResult {
    with_player("left-place-age", "left_place_age", left_place_age)
}

async fn left_place_age(
    _h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
) -> TestResult {
    let session = deps.admitted.game_session_id;
    let before = std::time::Instant::now()
        .checked_sub(std::time::Duration::from_secs(11))
        .ok_or("clock")?;
    // Another flow holds the place back.
    let held = (deps.actor, session);
    let mut states = owner.states.spell_states.lock().await;
    states.enchanting_pending.push(held);
    drop(states);
    for (moved, told) in [(1, true), (0, false)] {
        let (at, journal) = {
            let runtime = owner.runtime.lock().await;
            let binding = runtime.binding();
            let journal = ChannelJournal::new(
                true,
                binding.runtime_scope(),
                binding.scope_generation(),
                None,
                Timing::default(),
            );
            let at = runtime.read_actor_position(deps.actor).map_err(debug)?;
            (at.position(), journal)
        };
        {
            let positions = &owner.states.last_positions;
            let mut tracks = positions.tracks.lock().map_err(|_| "tracks")?;
            let track = tracks.get_mut(&session).ok_or("tracked")?;
            (track.checked, track.stood_at, track.unsure) = (before, before, false);
            track.written = Some(Saved {
                cell: LastPositionCell {
                    x: at.x + moved,
                    y: at.y,
                    floor: at.floor,
                },
                vitals: None,
                rest: None,
            });
        }
        owner.record_positions(&journal).await;
        assert_eq!(journal.play(), Play::Normal);
        // The look has told it already, or there is nothing to tell.
        assert_eq!(!journal.tells_left_out(before.into()), told);
    }
    Ok(())
}

#[test]
fn a_cancelled_save_of_a_mute_is_repeated_postgres() -> TestResult {
    with_player("mute-save-repeat", "mute_save_repeat", cancelled_mute)
}

async fn cancelled_mute(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
) -> TestResult {
    let session = deps.admitted.game_session_id;
    muted(h, owner, session).await?;
    // Only the first write is cancelled; a sequence keeps its value over the rollback.
    sqlx::raw_sql(
        "CREATE SEQUENCE cancelled_mute_saves; \
         CREATE FUNCTION cancel_first_mute_save() RETURNS trigger LANGUAGE plpgsql \
         SECURITY DEFINER SET search_path FROM CURRENT AS $$ BEGIN \
         IF nextval('cancelled_mute_saves')=1 THEN \
         RAISE EXCEPTION 'cancelled' USING ERRCODE='57014'; END IF; RETURN NEW; END $$; \
         CREATE TRIGGER cancel_first_mute_save BEFORE INSERT ON game_character_chat_mutes \
         FOR EACH ROW EXECUTE FUNCTION cancel_first_mute_save()",
    )
    .execute(&h.pool)
    .await?;
    assert!(owner.persist_chat_mute(session).await);
    assert_eq!(saved_mutes(h).await?, 1);
    Ok(())
}

/// Mute the player in memory only, as a command whose save failed left it.
async fn muted(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: crate::foundation::GameSessionId,
) -> TestResult {
    let db_now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp())*1000000)::bigint")
            .fetch_one(&h.pool)
            .await?;
    let db_now = u64::try_from(db_now)?;
    let now = owner.owner_now();
    owner.states.chat.admit(session, "Muted", now);
    let mut sessions = owner
        .states
        .chat
        .sessions
        .lock()
        .map_err(|_| "chat sessions")?;
    let chat = sessions.get_mut(&session).ok_or("chat session")?;
    chat.limiter
        .restore_mute(now, db_now, vec![db_now], Some(db_now + 600_000_000));
    assert!(chat.limiter.mute_deadline().is_some());
    assert_eq!(chat.saved_mute_deadline, None);
    Ok(())
}

async fn saved_mutes(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_character_chat_mutes WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

#[test]
fn the_end_of_the_grace_saves_a_mute_that_its_command_could_not_postgres() -> TestResult {
    with_player("release-grace-mute", "release_grace_mute", grace_mute)
}

async fn grace_mute(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
) -> TestResult {
    muted(h, owner, deps.admitted.game_session_id).await?;
    assert_eq!(
        owner
            .lose_control(deps.admitted, std::time::Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    assert_eq!(
        owner.release_after_grace(deps.admitted).await,
        GraceExpiryResult::Released
    );
    assert_eq!(saved_mutes(h).await?, 1, "the mute outlives the session");
    Ok(())
}

#[test]
fn a_war_notice_cursor_that_was_not_written_is_written_by_the_next_poll_postgres() -> TestResult {
    with_player("war-notice-cursor", "war_notice_cursor", war_notice_cursor)
}

async fn war_notice_cursor(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
) -> TestResult {
    let session = deps.admitted.game_session_id;
    let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(session)
        .await?;
    let mut admitted = deps.admitted;
    admitted.item_fence = item_fence_of(current);
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[6, 7, 36])
            .ok_or("guild capability selected")?;
    deps.bind_lease(admitted.item_fence.ok_or("item fence")?)
        .await?;
    let guild = &owner.states.chat.guild;
    guild.bind(admitted);
    // A statement trigger also fires when no notice is due.
    sqlx::raw_sql(
        "CREATE FUNCTION refuse_notice_cursor() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN \
         RAISE EXCEPTION 'cancelled' USING ERRCODE='57014'; END $$; \
         CREATE TRIGGER refuse_notice_cursor BEFORE INSERT ON game_guild_war_notice_cursors \
         FOR EACH STATEMENT EXECUTE FUNCTION refuse_notice_cursor()",
    )
    .execute(&h.pool)
    .await?;
    owner.ack_guild_war_chat_notice(admitted, 999).await;
    assert_eq!(guild.unacked_war_notice(session), Some(999));
    sqlx::raw_sql("DROP TRIGGER refuse_notice_cursor ON game_guild_war_notice_cursors")
        .execute(&h.pool)
        .await?;
    assert!(owner.guild_war_chat_notice(admitted).await.is_none());
    assert_eq!(guild.unacked_war_notice(session), None);
    Ok(())
}
