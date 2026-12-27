use super::channel_journal::RunEnd;
use super::*;
use crate::durability::DurabilityError;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::serving::QuiescedKillOwners;

fn log_owner_unavailable(owner: &str, scope: crate::foundation::RuntimeScopeRefV1) {
    let scope = world_respawns::log_scope(scope);
    operator_event(&format!(
        "event=gameplay_owner_unavailable owner={owner} scope={scope}"
    ));
}

/// A startup read that ended without an answer, and not because the answer is bad: a holder
/// refusal, or a pass that ran out of its own deadline or lost its connection while the node was
/// still busy starting. Such a read wrote nothing, so repeating it has no unknown commit.
fn startup_read_unanswered(error: &DurabilityError) -> bool {
    use crate::durability::SqlxFailureClass;
    checkout_outcome(error).is_some()
        || matches!(
            error,
            DurabilityError::RootPassDeadlineExceeded
                | DurabilityError::Database(
                    SqlxFailureClass::RetryableStatement | SqlxFailureClass::Transport
                )
        )
}

/// Retries only a read-only step that got no answer ([`startup_read_unanswered`]); every other
/// error stays fatal. Startup callers use the bound from `AdmissionRetryBudget::for_initial_read`.
pub(super) async fn read_startup_owner<T>(
    budget: &AdmissionRetryBudget<'_>,
    mut read: impl AsyncFnMut() -> Result<T, DurabilityError>,
) -> Result<T, DurabilityError> {
    loop {
        match read().await {
            Err(error)
                if startup_read_unanswered(&error)
                    && budget
                        .retries_unavailable(AdmissionRefusal::Unavailable)
                        .await => {}
            result => return result,
        }
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[test]
fn startup_owner_read_retries_busy_but_preserves_permanent_errors()
-> Result<(), Box<dyn std::error::Error>> {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()?
        .block_on(async {
            let budget = AdmissionRetryBudget::for_command_with_optional_root(None);
            let mut attempts = 0;
            let result = read_startup_owner(&budget, async || {
                attempts += 1;
                if attempts == 1 {
                    Err(DurabilityError::RootNotReady)
                } else {
                    Ok(false)
                }
            })
            .await;
            assert!(matches!(result, Ok(false)));
            assert_eq!(attempts, 2);

            let mut attempts = 0;
            let result = read_startup_owner(&budget, async || {
                attempts += 1;
                Err::<(), _>(DurabilityError::InvalidStoredState)
            })
            .await;
            assert!(matches!(result, Err(DurabilityError::InvalidStoredState)));
            assert_eq!(attempts, 1);
        });
    Ok(())
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[test]
fn startup_owner_read_repeats_a_read_that_ran_out_of_its_pass()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::durability::SqlxFailureClass;
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()?
        .block_on(async {
            for unanswered in [
                || DurabilityError::RootPassDeadlineExceeded,
                || DurabilityError::Database(SqlxFailureClass::RetryableStatement),
                || DurabilityError::Database(SqlxFailureClass::Transport),
            ] {
                let budget = AdmissionRetryBudget::for_command_with_optional_root(None);
                let mut attempts = 0;
                let result = read_startup_owner(&budget, async || {
                    attempts += 1;
                    if attempts == 1 {
                        Err(unanswered())
                    } else {
                        Ok(true)
                    }
                })
                .await;
                assert!(matches!(result, Ok(true)), "{:?}", unanswered());
                assert_eq!(attempts, 2);
            }
            // An answer that is bad, and a commit nobody knows the end of, are never repeated.
            for fatal in [
                || DurabilityError::CommitOutcomeUnknown,
                || DurabilityError::Database(SqlxFailureClass::Data),
                || DurabilityError::Unavailable,
            ] {
                let budget = AdmissionRetryBudget::for_command_with_optional_root(None);
                let mut attempts = 0;
                let result = read_startup_owner(&budget, async || {
                    attempts += 1;
                    Err::<(), _>(fatal())
                })
                .await;
                assert!(result.is_err());
                assert_eq!(attempts, 1, "{:?}", fatal());
            }
        });
    Ok(())
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[test]
fn startup_owner_read_returns_busy_when_budget_is_exhausted()
-> Result<(), Box<dyn std::error::Error>> {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()?
        .block_on(async {
            let budget = AdmissionRetryBudget::for_command_with_optional_root(None);
            let max_attempts = COMMAND_HOLDER_WINDOW
                .as_nanos()
                .div_ceil(RECONCILE_BACKOFF.as_nanos());
            let mut attempts = 0;
            let result = tokio::time::timeout(
                COMMAND_HOLDER_WINDOW,
                read_startup_owner(&budget, async || {
                    attempts += 1;
                    assert!(attempts <= max_attempts);
                    Err::<(), _>(DurabilityError::RootNotReady)
                }),
            )
            .await?;
            assert!(matches!(result, Err(DurabilityError::RootNotReady)));
            assert_eq!(attempts, max_attempts);
            Ok(())
        })
}

#[cfg(test)]
tokio::task_local! {
    /// Set once the shared login data exists; the first admission must never build it.
    pub(super) static SHARED_LOGIN_DATA_READY: std::sync::Arc<std::sync::atomic::AtomicBool>;
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Builds the process-wide content that every login reads: the catalogues behind the
    /// capability offer and the discovery roster of this map. They are built on first use,
    /// which was the first login of a node: the build blocks this task and its time came out
    /// of that login's join window.
    async fn prepare_shared_login_data(&self) {
        // Nothing is selected for an empty client set; only the offer itself is evaluated.
        let _ = connection::fresh_capability_selection(self, &[]).await;
        if let Some(map) = self.bundle_map() {
            let _ = cyclopedia::discovery_roster(map);
        }
        #[cfg(test)]
        let _ = SHARED_LOGIN_DATA_READY
            .try_with(|ready| ready.store(true, std::sync::atomic::Ordering::Release));
    }
}

/// Writes the effective limits of the Channel once at boot.
fn report_channel_limits(players: ChannelPlayerLimit, limits: ListenerLimits) {
    use oteryn_error_codes::{FieldValue, Level, Line};
    let count = |value: usize| FieldValue::U64(u64::try_from(value).unwrap_or(u64::MAX));
    let planning = monster_plan::planning_in_force();
    oteryn_error_codes::emit(
        "oteryn-game-server",
        &Line::new(Level::Info, "gameplay_transport", "channel_limits")
            .field("players", count(players.get()))
            .field("notice_recipients", count(players.get()))
            .field("retained_casts", count(players.get()))
            .field(
                "tracked_sessions",
                count(last_position::MAX_TRACKED_SESSIONS),
            )
            .field("entering_connections", count(limits.connections))
            .field(
                "open_connections",
                count(ListenerLimits::open_for(limits.connections)),
            )
            .field("handshake_units", count(limits.handshake_units))
            .field("monster_batch", count(planning.batch))
            .field("monster_tasks", count(planning.tasks)),
    );
}

/// The production gameplay seam: TCP + TLS 1.3 (ALPN `oteryn-game/1`),
/// bounded FND-02 framing and fresh admission through the composed owners,
/// served on `listener` until `shutdown`.
pub async fn serve_gameplay(
    listener: &TcpListener,
    config: GameplayListenerConfig,
    owners: GameplaySeamOwners<'_, '_, '_>,
    shutdown: &CancellationToken,
    drain: Option<&gameplay_drain::GameplayDrain>,
) -> Result<(), GameplayServeError> {
    let ordinary = gameplay_drain::GameplayDrain::default();
    if config.server_motd.len() > oteryn_protocol_oteryn::zones_nologout::MAX_SERVER_MOTD_BYTES {
        return Err(GameplayServeError::InvalidLimits);
    }
    let drain = drain.unwrap_or(&ordinary);
    let limits = ListenerLimits::new(
        config.max_connections,
        config.max_handshake_units,
        config.entry_deadline,
    )
    .and_then(|limits| limits.with_handshake_deadline(config.handshake_deadline))
    .ok_or(GameplayServeError::InvalidLimits)?;
    let players = match config.max_players {
        Some(players) => ChannelPlayerLimit::new(players)
            .filter(|limit| limit.fits_listener(config.max_connections))
            .ok_or(GameplayServeError::InvalidLimits)?,
        None => ChannelPlayerLimit::DEFAULT,
    };
    report_channel_limits(players, limits);
    let tls = tcp_tls::tls_config(config.certificates, config.private_key)
        .map_err(GameplayServeError::InvalidTls)?;
    let casts = std::sync::OnceLock::new();
    if let Some(config) = owners.cast {
        let service = oteryn_gameplay_social::cast::service::CastService::spawn(
            owners.root.clone(),
            owners.holder.clone(),
            config.node_capacity,
            config.access.clone(),
        )
        .map_err(|_| GameplayServeError::InvalidLimits)?;
        let _ = casts.set(cast::CastNode {
            service,
            access: config.access,
        });
    }
    // Keep the sealed independent activity maps alive for the complete gameplay
    // seam. They use the current native Item identities without changing Channel
    // geometry or obtaining an Instance allocation.
    let activity_source_rooms: Vec<_> = owners
        .active_generation
        .zip(owners.rooms.gate_native_combat_cast())
        .into_iter()
        .flat_map(|(active, room)| {
            use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
            PinnedActivitySourceRoom::ALL
                .into_iter()
                .filter_map(move |source| {
                    active
                        .qualify_activity_source_room(room, source)
                        .ok()
                        .and_then(|room| {
                            activity_runtime::source_bundle::qualify(
                                &room,
                                source,
                                active,
                                owners.world_id,
                                owners.channel_id,
                            )
                            .ok()
                        })
                        .map(|room| (source, room))
                })
        })
        .collect();
    let game_reconnect_key = game_reconnect_key::GameReconnectKey::from_env()
        .map_err(|_| GameplayServeError::InvalidReconnectSigningKey)?
        .map(std::sync::Arc::new);
    let scope = crate::foundation::RuntimeScopeRefV1::channel(owners.world_id, owners.channel_id);
    let platform_jail_enabled = read_startup_owner(
        &AdmissionRetryBudget::for_initial_read(owners.root),
        async || {
            owners
                .root
                .platform_jail_configured(owners.character, owners.world_id)
                .await
        },
    )
    .await
    .map_err(|_| {
        log_owner_unavailable("platform_jail_policy", scope);
        GameplayServeError::OwnerUnavailable
    })?;
    let authority = ComposedFreshAdmission {
        owners: AdmissionOwners {
            server_motd: &config.server_motd,
            reset_epoch: drain.epoch(),
            emit: owners.emit,
            root: owners.root,
            character: owners.character,
            holder: owners.holder,
            world_id: owners.world_id,
            channel_id: owners.channel_id,
            premium_only: owners.premium_only,
            required_capabilities: owners.required_capabilities,
            runtime: owners.runtime.into(),
            movement_cells: owners.movement_cells.into(),
            door: owners.door.into(),
            chest: owners.chest,
            spells: owners.spells,
            active_generation: owners.active_generation,
            premium_coordinator: owners.premium_coordinator,
            rooms: owners.rooms,
            achievements: owners.achievements,
            imported_charms: owners.imported_charms,
            proficiency_catalogue: weapon_proficiency::ProductionProficiencyCatalogue::embedded(),
            clock_origin: std::time::Instant::now(),
            revision_sequencer: owners.revision_sequencer,
            quest_catalogue: Some(std::sync::Arc::clone(owners.quest_catalogue)),
            quest_log_content: Some(owners.quest_log_content.clone()),
            // WHEEL-W1: the embedded Wheel ruleset; without it every Wheel load fails closed.
            wheel_ruleset: crate::wheel_gem_data::WheelGemData::embedded()
                .ok()
                .and_then(|data| data.wheel_ruleset().ok())
                .map(std::sync::Arc::new),
            // PREM-WIRE-1: one Premium fence. The refresher pulls into the consumer the spell casts
            // and every other Premium gate read; a node without the Premium reads keeps its own.
            premium: crate::premium::refresh::PremiumRefresher::new(
                owners
                    .premium_coordinator
                    .map_or_else(Default::default, |reads| reads.consumer()),
                owners.root.clone(),
                owners.premium_client,
            ),
            spell_lane: crate::durability::spell_owner_commit::SpellLane::new(
                owners.world_id,
                owners.channel_id,
            ),
            coins: owners
                .coins
                .map(|client| std::sync::Arc::new(tokio::sync::Mutex::new(client))),
            states: std::sync::Arc::new(channel_states::ChannelSessionStates {
                platform_enforcement_enabled: owners.platform_enforcement_enabled,
                platform_jail_enabled,
                // The node refuses an invalid value before it serves.
                premium_scroll_grants_enabled: crate::platform_streams::enabled(
                    crate::premium::scroll_grants::ENABLED_VAR,
                    std::env::var_os(crate::premium::scroll_grants::ENABLED_VAR),
                )
                .unwrap_or(false),
                // Like the revocation gate, an unreadable switch closes admission.
                ip_ban_enabled: crate::platform_streams::enabled(
                    crate::platform_streams::ip_ban::ENABLED_VAR,
                    std::env::var_os(crate::platform_streams::ip_ban::ENABLED_VAR),
                )
                .unwrap_or(true),
                security_revocation_stream_enabled: crate::platform_streams::enabled(
                    crate::platform_streams::SECURITY_REVOCATIONS_ENABLED_VAR,
                    std::env::var_os(crate::platform_streams::SECURITY_REVOCATIONS_ENABLED_VAR),
                )
                .unwrap_or(true),
                casts,
                bulletin_source: config.bulletin_source,
                game_reconnect_key,
                gameplay_idle_policy: owners.gameplay_idle_policy,
                server_messages: drain.messages().hub_for_players(players),
                spell_states: tokio::sync::Mutex::new(
                    actor_spell::ChannelSpellStates::for_players(players),
                ),
                ..Default::default()
            }),
        },
        analytics_spool: owners.analytics_spool,
        evidence: owners.evidence,
        #[cfg(test)]
        test_step_wait_receipts: None,
        activity_runtimes: Default::default(),
        store: owners
            .store
            .map(|client| std::sync::Arc::new(tokio::sync::Mutex::new(client))),
        store_purchases: owners.store_purchases,
    };
    #[cfg(feature = "qualification-clock")]
    if std::env::var_os("OTERYN_QUALIFICATION_CLOCK_FILE").is_some()
        && std::env::var_os("OTERYN_QUALIFICATION_ECHO_PORTAL").as_deref()
            == Some(std::ffi::OsStr::new("1"))
    {
        authority
            .states
            .attack
            .lock()
            .await
            .kills()
            .enable_qualification_echo_portal();
    }
    // Capture actual registered source execution time before startup awaits,
    // rather than anchoring a GlobalEvent to its first Think or a boss birth.
    let registered_global_us = authority.owner_now().get();
    authority
        .register_world_spite_global(registered_global_us)
        .await
        .map_err(|_| GameplayServeError::OwnerUnavailable)?;
    authority
        .states
        .boss_activity_handoff
        .install(std::sync::Arc::new(soulpit::SharedSoulpitOwner))
        .map_err(|_| GameplayServeError::OwnerUnavailable)?;
    authority
        .register_current_runtime()
        .await
        .map_err(|_| GameplayServeError::OwnerUnavailable)?;
    authority
        .open_list(owners.background_save)
        .await
        .ok_or(GameplayServeError::OwnerUnavailable)?;
    drain
        .saves()
        .opened(authority.states.journal.get().cloned());
    if let Some(map) = authority.bundle_map() {
        Box::pin(authority.restore_paid_quest_scene(map))
            .await
            .ok_or_else(|| {
                log_owner_unavailable("paid_quest_scene", scope);
                GameplayServeError::OwnerUnavailable
            })?;
    }
    for template in owners.activity_templates {
        authority
            .activity_runtimes
            .register_template(template)
            .map_err(|_| GameplayServeError::OwnerUnavailable)?;
    }
    if let Some(template) = owners.soulpit_template {
        authority
            .activity_runtimes
            .register_soulpit_template(template)
            .map_err(|_| GameplayServeError::OwnerUnavailable)?;
    }
    for (source, room) in &activity_source_rooms {
        authority
            .activity_runtimes
            .register_source_room(*source, room)
            .map_err(|_| GameplayServeError::OwnerUnavailable)?;
    }
    if let Some(book) = owners.npc_talk {
        authority.states.chat.install_npc_talk(book);
    }
    // CHAT-2B: the World chat relay, when its key file is configured.
    if let Some(relay) = chat_relay::configured(
        *owners.world_id.as_bytes(),
        (
            owners.root.chat_relay_connect_options(),
            owners.root.slot_member(),
        ),
        owners.chat_relay_keys_file,
    ) {
        authority
            .states
            .chat
            .install_relay(std::sync::Arc::new(relay));
    }
    // Check every initial boss clock before accepting connections; confirmed claims may wait for a free tile.
    let mut boss_timers = std::collections::BTreeMap::new();
    loop {
        if authority
            .boss_spawn_pass(&mut boss_timers)
            .await
            .map_err(|_| GameplayServeError::OwnerUnavailable)?
        {
            break;
        }
        if world_respawns::stopping_first(tokio::time::sleep(Duration::from_millis(25)), shutdown)
            .await
            .is_none()
        {
            return Ok(());
        }
    }
    // Recover retained boss awards before the listener and the other cadences
    // start competing for the durability holder.
    let _ = authority.reconcile_boss_achievement_queue().await;
    authority.prepare_shared_login_data().await;

    // Retry deferred boss awards and QUEST-STATE-0 §5.4 obligations even in an empty Channel.
    let owner_retries = async {
        loop {
            if first(
                tokio::time::sleep(QUEST_RETRY_CADENCE),
                shutdown.cancelled(),
            )
            .await
            .is_none()
            {
                std::future::pending::<()>().await;
            }
            let _ = authority
                .root
                .with_background_operation(authority.reconcile_boss_achievement_queue())
                .await;
            authority.refresh_due_quest_sessions().await;
        }
    };
    let serving = first(
        listener::serve_listener_with_drain(
            listener,
            &tls,
            limits,
            &authority,
            &SecureIdentifiers,
            &(),
            shutdown,
            Some(drain),
        ),
        DurabilityRoot::with_background_holder(owner_retries),
    );
    let mut serving = Box::pin(serving);
    let cycles_stop = CancellationToken::new();
    let mut cycles = Box::pin(DurabilityRoot::with_background_holder(
        authority.run_scope_owner_cycles(&cycles_stop),
    ));
    let mut activities = Box::pin(DurabilityRoot::with_background_holder(
        authority.run_activity_owner_cycles(&cycles_stop),
    ));
    // The list of the Channel is saved until nothing can be added to it any more. The owner ends
    // after its last save, so no COMMIT of it is ever left without an answer.
    let (list_stop, list_saved) = (CancellationToken::new(), CancellationToken::new());
    let mut saver = Box::pin(DurabilityRoot::with_holder_owner(
        authority.run_list_saver(&list_stop),
    ));
    let mut saver_done = false;
    // The settlements that a dead player's connection does not wait for. They end with the cycles.
    let mut deaths = Box::pin(authority.run_handed_deaths());
    let mut activities_done = false;
    let mut respawns = Box::pin(DurabilityRoot::with_background_holder(
        authority.run_world_respawns(shutdown),
    ));
    let mut respawns_done = false;
    // With it, the look at the World's online record; neither delays a player.
    let mut lost_items = Box::pin(DurabilityRoot::with_background_holder(async {
        tokio::join!(
            authority.run_lost_items(shutdown),
            authority.run_online_record(shutdown),
        )
    }));
    let mut owner_failed = false;
    let mut owner_watch = Box::pin(authority.run_owner_watch());
    let mut countdown = pin!(authority.run_server_save_countdown(shutdown));
    let mut countdown_done = false;
    let mut quiesce = pin!(async {
        drain.requested().await;
        authority.states.input_gate.quiesce().await;
    });
    let mut quiesced = false;
    // CHAR-POSITION-0 §3.2 (`CHARPOS0-RL-01`): the periodic last-position writes run on their own
    // deadlines, so no other cadence work delays them.
    let mut positions = Box::pin(DurabilityRoot::with_background_holder(
        authority.run_last_position_writes(shutdown),
    ));
    // CHAR-POSITION-0 §3.2: the shutdown write is polled with the seam and never holds its end.
    let mut flush = pin!(async {
        match owners.last_position_flush {
            Some(flush) => {
                authority
                    .flush_at_stop(flush, &list_stop, &list_saved)
                    .await;
            }
            None => std::future::pending().await,
        }
    });
    // A stop without the node's flush settles the debts too, once nobody hits any more.
    let mut debts = Box::pin(async {
        authority.states.input_gate.quiesce().await;
        authority.settle_debts_at_stop().await;
    });
    let mut debts_done = false;
    // CHAT-2B: the relay listener; it parks once shutdown is requested.
    let mut relay = pin!(async {
        match authority.states.chat.relay() {
            Some(relay) => relay.run(&authority.states.chat, shutdown).await,
            None => std::future::pending().await,
        }
    });
    let mut party_icon_listener = Box::pin(async {
        if let Some(options) = authority.root.chat_relay_connect_options() {
            authority
                .states
                .party_icon_updates
                .listen(*owners.world_id.as_bytes(), options)
                .await;
        }
        std::future::pending::<()>().await;
    });
    let mut serving_done = false;
    let mut cycles_done = false;
    let mut flush_done = false;
    poll_fn(|context| {
        if !respawns_done && let Poll::Ready((owner, exit)) = respawns.as_mut().poll(context) {
            respawns_done = true;
            if exit != crate::monster_owner_cycle::respawn_job::RespawnExit::Shutdown {
                log_owner_unavailable(
                    owner,
                    crate::foundation::RuntimeScopeRefV1::channel(
                        authority.world_id,
                        authority.channel_id,
                    ),
                );
                owner_failed = true;
                return Poll::Ready(());
            }
        }
        // Ends only when another owner holds this scope: the Channel stops at once.
        if owner_watch.as_mut().poll(context).is_ready() {
            log_owner_unavailable("channel_owner_replaced", scope);
            owner_failed = true;
            return Poll::Ready(());
        }
        if !countdown_done && countdown.as_mut().poll(context).is_ready() {
            countdown_done = true;
        }
        if !saver_done && let Poll::Ready(end) = saver.as_mut().poll(context) {
            saver_done = true;
            match end {
                RunEnd::Off | RunEnd::Saved => list_saved.cancel(),
                // What is not saved is lost now, or belongs to another owner. Nothing more may be
                // answered from memory.
                RunEnd::Unsaved(_) | RunEnd::LostRight => {
                    log_owner_unavailable("channel_list", scope);
                    owner_failed = true;
                    return Poll::Ready(());
                }
            }
        }
        if !quiesced && quiesce.as_mut().poll(context).is_ready() {
            quiesced = true;
        }
        if shutdown.is_cancelled() {
            cycles_stop.cancel();
        }
        if !flush_done && flush.as_mut().poll(context).is_ready() {
            flush_done = true;
        }
        // Never ends on its own; it parks once shutdown is requested.
        let _ = positions.as_mut().poll(context);
        // Never ends: it parks once shutdown is requested.
        let _ = relay.as_mut().poll(context);
        let _ = party_icon_listener.as_mut().poll(context);
        if !serving_done && serving.as_mut().poll(context).is_ready() {
            serving_done = true;
            cycles_stop.cancel();
        }
        if !cycles_done && cycles.as_mut().poll(context).is_ready() {
            cycles_done = true;
        }
        // Neither ends.
        let _ = deaths.as_mut().poll(context);
        let _ = lost_items.as_mut().poll(context);
        if !activities_done && activities.as_mut().poll(context).is_ready() {
            activities_done = true;
        }
        if serving_done && cycles_done && activities_done {
            // A debt may still go into the list, so the list ends after the last one.
            if !debts_done && debts.as_mut().poll(context).is_ready() {
                debts_done = true;
            }
            if debts_done {
                // Nothing adds to the list any more.
                list_stop.cancel();
                if saver_done {
                    return Poll::Ready(());
                }
            }
        }
        Poll::Pending
    })
    .await;
    // The listener does not finish until all connections and control-loss
    // lifecycles finish. Both source/activity producer job groups also joined
    // above. Drop the remaining boxed respawn/raid/Soulpit future so none of
    // its local child owners can be polled while the terminal SQL awaits.
    drop(respawns);
    drop(deaths);
    drop(debts);
    drop(lost_items);
    if !saver_done {
        // Another part of the owner failed. What the players were shown is saved all the same, if
        // this owner still has the right to it. Nobody may hold a lock or a lane meanwhile.
        drop(serving);
        drop(cycles);
        drop(activities);
        drop(positions);
        list_stop.cancel();
        if tokio::time::timeout(LIST_SAVED_AT_STOP + Duration::from_secs(1), saver)
            .await
            .is_err()
        {
            operator_event("event=channel_save_incomplete unsaved=unknown");
        }
    }
    if !owner_failed && serving_done && cycles_done && activities_done {
        authority.states.input_gate.quiesce().await;
        let quiesced = QuiescedKillOwners(());
        authority.finish_daily_kill_statistics(&quiesced).await;
        // Activity views share this same closed input gate. Their autonomous
        // jobs have joined too; include each still-registered Instance queue.
        if let Ok(owners) = authority.activity_runtimes.activity_owners() {
            for owner in owners {
                authority
                    .runtime_view(&owner)
                    .finish_daily_kill_statistics(&quiesced)
                    .await;
            }
        }
    }
    if let Some(node) = authority.states.casts.get() {
        let _ = node
            .service
            .apply(oteryn_gameplay_social::cast::service::Operation::Shutdown)
            .await;
    }
    if owner_failed {
        Err(GameplayServeError::OwnerUnavailable)
    } else {
        Ok(())
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "serving/kill_statistics_shutdown_tests.rs"]
mod kill_statistics_shutdown_tests;
