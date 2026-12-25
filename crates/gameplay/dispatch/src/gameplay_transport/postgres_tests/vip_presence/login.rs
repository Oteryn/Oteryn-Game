use super::super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::*;
use crate::foundation::{AuthenticatedTransportRefV1, CharacterId, GameSessionId};
use crate::gameplay_transport::connection::{
    ControlLossResult, FreshAdmissionAttempt, ResumeAttempt,
};

#[test]
fn vip_login_after_logout_announces_online() -> TestResult {
    login_after_logout(false)
}

#[test]
fn vip_presence_unconfirmed_resolves_to_online_announce() -> TestResult {
    login_after_logout(true)
}

fn login_after_logout(unconfirm: bool) -> TestResult {
    super::super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "vip_login", true, false).await?;
        let result = exercise(&h, unconfirm).await;
        h.cleanup().await?;
        result
    })
}

async fn exercise(h: &Harness, unconfirm: bool) -> TestResult {
    reset();
    let source = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let target_deps = Dependencies::new()?;
    let mut target = target_deps.owner(h, &authority);
    target.evidence = &source.evidence;
    target_deps.initialize(&target).await;
    target
        .runtime
        .lock()
        .await
        .initialize_first_entry_position(target_deps.actor)
        .map_err(debug)?;
    target_deps.bind_current_lease(&target).await?;
    super::super::track(&target, &target_deps)?;

    let (node, watcher_deps) = world::admit_second_node(h).await?;
    let mut watcher = watcher_deps.owner(h, &authority);
    watcher.holder = &node;
    watcher_deps.initialize(&watcher).await;
    let admitted = select(watcher_deps.admitted)?;
    let account = id(world::RECIPIENT_ACCOUNT);
    let world = id(42);
    let observing = id(world::RECIPIENT);
    let watched = id(41);
    sqlx::query("INSERT INTO game_vip_lists(account_id,world_id,next_entry_no) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,2)")
        .bind(account.as_slice()).bind(world.as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_vip_entries(account_id,world_id,character_id,entry_no,notify) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,true)")
        .bind(account.as_slice()).bind(world.as_slice()).bind(watched.as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_vip_consents(account_id,world_id,inviter_character_id,character_id,consent,invite_expires_at) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,2,clock_timestamp())")
        .bind(account.as_slice()).bind(world.as_slice()).bind(observing.as_slice()).bind(watched.as_slice()).execute(&h.pool).await?;

    let ring = RelayKeyRing::new(vec![RelayKey::new(1, 0, [38; 32])]).map_err(debug)?;
    let options = h.root.chat_relay_connect_options().ok_or("relay options")?;
    let relay = Arc::new(ChatRelay::new(ring, world, options).map_err(debug)?);
    target.states.chat.install_relay(relay.clone());
    watcher.states.chat.install_relay(relay.clone());
    let stop = CancellationToken::new();
    let mut listener = std::pin::pin!(relay.run(&watcher.states.chat, &stop));
    tokio::time::timeout(
        Duration::from_micros(
            2 * (crate::chat::relay::FRESHNESS_MICROS + crate::chat::relay::RELAY_LEASE_MICROS),
        ) + Duration::from_secs(10),
        drive(&mut listener, async {
            while !relay.is_ready() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }),
    )
    .await
    .map_err(|_| "VIP relay did not become ready")?;
    assert!(
        !tokio::time::timeout(
            Duration::from_secs(4),
            observe(&watcher, admitted, Status::Online)
        )
        .await
        .map_err(|_| "initial Online snapshot missing")??
        .entries[0]
            .announce
    );

    assert_eq!(
        target.logout(target_deps.admitted).await,
        LogoutReply::Result(LogoutResult::Accepted)
    );
    if unconfirm {
        // The logout hint arrives while the durability holder is busy. The
        // watcher must demote its prior Online without learning Offline.
        let held = h.root.issue_ready_semantic_pass().await.map_err(debug)?;
        let failed = tokio::time::timeout(
            Duration::from_secs(3),
            drive(
                &mut listener,
                observe(&watcher, admitted, Status::Unconfirmed),
            ),
        )
        .await
        .map_err(|_| "holder contention did not unconfirm presence")??;
        assert!(!failed.entries[0].announce);
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
    } else {
        let offline = tokio::time::timeout(
            Duration::from_secs(3),
            drive(&mut listener, observe(&watcher, admitted, Status::Offline)),
        )
        .await
        .map_err(|_| "terminal logout Offline update missing")??;
        assert!(offline.entries[0].announce);
    }

    let token = RecoverySource::fresh_token(92)?;
    let fresh = Box::pin(target.admit(FreshAdmissionAttempt {
        character_id: CharacterId::decode(&watched).map_err(debug)?,
        admission_material: token.as_bytes(),
        game_session_id: GameSessionId::decode(&id(92)).map_err(debug)?,
        transport: AuthenticatedTransportRefV1::decode(&[92; 16]).map_err(debug)?,
        supported_capabilities: &[],
    }))
    .await
    .map_err(debug)?;

    if unconfirm {
        // Fail the first read triggered by the real login hint as well.
        let held = h.root.issue_ready_semantic_pass().await.map_err(debug)?;
        let failed = tokio::time::timeout(
            Duration::from_secs(3),
            drive(
                &mut listener,
                observe(&watcher, admitted, Status::Unconfirmed),
            ),
        )
        .await
        .map_err(|_| "holder contention did not unconfirm presence")??;
        assert!(!failed.entries[0].announce);
        eprintln!("VIP_LOGIN observed Unconfirmed while processing a fresh login");
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
    } else {
        // The watcher can reconcile the committed row before its listener delivers the hint.
        watcher.states.chat.vip.invalidate();
        let early = tokio::time::timeout(
            Duration::from_secs(4),
            observe(&watcher, admitted, Status::Online),
        )
        .await??;
        assert!(!early.entries[0].announce);
    }
    tokio::time::timeout(
        Duration::from_secs(4),
        drive(&mut listener, async {
            loop {
                let online = observe(&watcher, admitted, Status::Online).await?;
                eprintln!("VIP_LOGIN unconfirmed={unconfirm} {:?}", online.entries[0]);
                if online.entries[0].announce {
                    return Ok::<(), Box<dyn std::error::Error>>(());
                }
            }
        }),
    )
    .await
    .map_err(|_| "fresh admission never announced Online")??;

    assert_eq!(
        target.lose_control(fresh, Duration::ZERO, None).await,
        ControlLossResult::Recorded
    );
    let token = RecoverySource::token(93)?;
    let resumed = Box::pin(target.resume(ResumeAttempt {
        game_session_id: fresh.game_session_id,
        recovery_material: token.as_bytes(),
        transport: AuthenticatedTransportRefV1::decode(&[93; 16]).map_err(debug)?,
        last_applied_server_sequence: 0,
        supported_capabilities: &[],
    }))
    .await
    .map_err(debug)?;
    assert_eq!(resumed.game_session_id, fresh.game_session_id);
    watcher.states.chat.vip.invalidate();
    let current = tokio::time::timeout(
        Duration::from_secs(3),
        drive(&mut listener, observe(&watcher, admitted, Status::Online)),
    )
    .await??;
    assert!(!current.entries[0].announce);
    Ok(())
}
