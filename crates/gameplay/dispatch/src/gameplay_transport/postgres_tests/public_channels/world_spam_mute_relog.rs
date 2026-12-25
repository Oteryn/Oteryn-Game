//! S04c: the real CHAT_INTENT World command before and after a relogged mute expires.
use super::super::TestResult;
use super::super::fixture::{Harness, debug, id};
use super::command;
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{
        AdmittedSession, ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority,
        SessionContinuity,
    },
};
use oteryn_gameplay_social_rules::spam::BUCKET_LINES;
use oteryn_protocol_oteryn::chat::{ChatDisposition, ChatIntent, ChatRoom};
use std::sync::Arc;

#[test]
fn world_spam_mute_postgres_survives_fresh_relog_until_expiry() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run("world-mute-relog", || {
        super::super::run(async |admin| {
            super::super::reset();
            let h =
                Harness::create_with_admission_seed(admin, "world_mute_relog", true, false).await?;
            let result = verify_world_mute_relog(&h).await;
            h.cleanup().await?;
            result
        })
    })
}

async fn verify_world_mute_relog(h: &Harness) -> TestResult {
    use crate::chat::relay::{RelayKey, RelayKeyRing};
    use crate::durability::fresh_admission::FreshAdmissionStore;
    use crate::gameplay_transport::{chat_relay::ChatRelay, item_fence_of, logout::LogoutReply};
    use oteryn_protocol_oteryn::logout::LogoutResult;

    super::super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = super::super::Dependencies::new()?;
    let owner = deps.owner(h, &authority);
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let mut admitted = deps.admitted;
    let current = store.current_session(admitted.game_session_id).await?;
    deps.runtime
        .lock()
        .await
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            current.current_character_lease(),
        )
        .map_err(debug)?;
    deps.runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = item_fence_of(current);
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[6, 7, 80, 259],
    )
    .ok_or("public channel selection")?;
    // Freeze the clock first: moving it back later leaves more forced Serene time than a save takes.
    owner
        .states
        .test_owner_time
        .store(1, std::sync::atomic::Ordering::Relaxed);
    deps.initialize(&owner).await;
    let options = h.root.chat_relay_connect_options().ok_or("relay options")?;
    let ring = RelayKeyRing::new(vec![RelayKey::new(1, 0, [37; 32])]).map_err(debug)?;
    let relay = Arc::new(ChatRelay::new(ring.clone(), id(42), options.clone()).map_err(debug)?);
    let clock = || {
        sqlx::query_scalar::<_, i64>(
            "SELECT floor(extract(epoch FROM clock_timestamp())*1000000)::bigint",
        )
    };
    relay.force_ready(u64::try_from(clock().fetch_one(&h.pool).await?)?);
    owner.states.chat.install_relay(relay);
    let world = || ChatIntent::Room {
        room: ChatRoom::World,
        text: "World message".to_owned(),
    };
    let open = (ChatIntent::OpenRoom(ChatRoom::World), ChatDisposition::Ok);
    let mut spam = vec![open.clone()];
    spam.extend((0..BUCKET_LINES).map(|_| (world(), ChatDisposition::Ok)));
    spam.push((world(), ChatDisposition::Muted));
    command(&owner, &mut admitted, &spam, false).await?;
    assert_eq!(
        owner.logout(admitted).await,
        LogoutReply::Result(LogoutResult::Accepted)
    );

    let successor = super::super::full_world_support::relogin(h).await?;
    assert_ne!(successor, admitted.game_session_id);
    let current = store.current_session(successor).await?;
    let actor = {
        let mut runtime = deps.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(successor).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, successor, current.current_character_lease())
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        actor
    };
    let mut fresh = AdmittedSession {
        game_session_id: successor,
        runtime_actor: Some(actor),
        item_fence: item_fence_of(current),
        controller: Some(ControllerBinding {
            transport: current.current_transport().ok_or("relog transport")?,
            account_id: id(40),
        }),
        continuity: SessionContinuity {
            selected_capabilities: admitted.continuity.selected_capabilities,
            ..SessionContinuity::FRESH
        },
        ..admitted
    };
    let restarted = deps.owner(h, &authority);
    restarted
        .states
        .test_owner_time
        .store(1, std::sync::atomic::Ordering::Relaxed);
    deps.initialize_player(&restarted, actor, successor).await;
    let relay = Arc::new(ChatRelay::new(ring, id(42), options).map_err(debug)?);
    relay.force_ready(u64::try_from(clock().fetch_one(&h.pool).await?)?);
    restarted.states.chat.install_relay(relay);
    command(
        &restarted,
        &mut fresh,
        &[open, (world(), ChatDisposition::Muted)],
        false,
    )
    .await?;
    // Advance the same owner clock beyond the first offence's five-second deadline.
    restarted
        .states
        .test_owner_time
        .store(5_000_001, std::sync::atomic::Ordering::Relaxed);
    command(
        &restarted,
        &mut fresh,
        &[(world(), ChatDisposition::Ok)],
        false,
    )
    .await?;
    eprintln!("WORLD_SPAM_MUTE_RELOG POSTGRES_CASE_COMPLETED");
    Ok(())
}
