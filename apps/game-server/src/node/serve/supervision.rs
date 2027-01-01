use super::*;
use crate::map::boot::BundleCollisionIndexExt;

mod item_audit_cleanup;

pub(super) struct Serving<'a, 'f, 's> {
    pub(super) control: &'a UnixListener,
    /// Every Channel of this node. The first fences the World work that names a Channel.
    pub(super) channels: Vec<ServingChannel<'a, 'f, 's>>,
    pub(super) material: &'a Material,
    pub(super) journal: Option<journal_worker::PreparedJournal>,
    pub(super) worker_coins: Option<crate::native_admission_source::coins::CoinClient>,
    pub(super) shutdown: &'a CancellationToken,
    pub(super) reset_epoch: u64,
    pub(super) signalled: &'a CancellationToken,
}

/// What runs once for each Channel.
pub(super) struct ServingChannel<'a, 'f, 's> {
    pub(super) channel: ChannelId,
    pub(super) listener: &'a TcpListener,
    pub(super) listener_config: GameplayListenerConfig,
    pub(super) owners: GameplaySeamOwners<'a, 'f, 's>,
    pub(super) readiness: &'a BootReadiness<'a>,
    pub(super) reporter: Option<super::super::runtime_status::Reporter<SystemClock>>,
    pub(super) last_position_flush: &'a crate::gameplay_transport::LastPositionFlush,
    pub(super) generation: u64,
    pub(super) timed_npcs: bundle_npcs::TimedNpcSpawns,
    /// The room the qualification `spawn` command places creatures in.
    pub(super) spawn_room: &'a crate::content::QualifiedNativeEntryRoom,
}

/// Each supervised family is one future of this task. A spell lane permit forbids holder waits
/// for its owner, so the families take their own holder owners: otherwise a permit held by
/// gameplay startup would forbid the control socket's bootstrap retry from queueing, and that
/// retry would refuse in a loop that starves the permit's own pass for its whole window.
/// A family arrives boxed so the wrapper moves a pointer, not the loop future: by-value moves
/// widen this task's poll frame, and a player's command runs nested under it on the node stack.
fn holder_family<F: Future>(
    future: std::pin::Pin<Box<F>>,
) -> std::pin::Pin<Box<impl Future<Output = F::Output>>> {
    Box::pin(DurabilityRoot::with_holder_owner(future))
}

/// Scheduled passes yield to admissions and releases through the root's holder policy.
fn scheduled_holder_family<F: Future>(
    future: std::pin::Pin<Box<F>>,
) -> std::pin::Pin<Box<impl Future<Output = F::Output>>> {
    Box::pin(DurabilityRoot::with_background_holder(future))
}

pub(super) async fn supervise(serving: Serving<'_, '_, '_>) -> Result<(), BootError> {
    let Serving {
        control,
        channels,
        material,
        journal,
        worker_coins,
        shutdown,
        reset_epoch,
        signalled,
    } = serving;
    use super::super::admin_socket;
    let config = &material.config;
    let loops_stop = CancellationToken::new();
    let reset_watch = world_reset::ResetWatch::default();
    let drains: Vec<_> = channels
        .iter()
        .map(|_| {
            crate::gameplay_transport::gameplay_drain::GameplayDrain::at_reset_epoch(reset_epoch)
        })
        .collect();
    let first = channels.first().ok_or(BootError::Serve)?;
    let root = first.owners.root;
    let authority = first.owners.character;
    let proof = first.owners.holder;
    let evidence = first.owners.evidence;
    let achievements = first.owners.achievements;
    let native = first
        .owners
        .active_generation
        .and_then(|active| active.native_gameplay());
    let premium = first.owners.premium_coordinator;
    let npc_talk = first.owners.npc_talk.clone();
    let first_channel = first.channel;
    let first_generation = first.generation;
    let spawn_owners = super::qualification_fixture::SpawnOwners {
        runtime: first.owners.runtime,
        room: first.spawn_room,
    };
    // What the players owe is settled first, then the list of the Channel is saved, then come the
    // last positions. Each has its own time.
    let settle_budget = LAST_POSITION_FLUSH_BUDGET + crate::gameplay_transport::DEBTS_AT_STOP;
    let flush_budget = if first.owners.background_save {
        settle_budget + crate::gameplay_transport::LIST_SAVED_AT_STOP
    } else {
        settle_budget
    };
    // Box each long-lived family before the supervisor retains it. Inline loop
    // futures also inflate the enclosing boot/run construction and poll frames,
    // leaving too little of the node stack for a player's first command.
    let mut gameplay = Vec::with_capacity(channels.len());
    let mut raids = Vec::with_capacity(channels.len());
    let mut spawns = Vec::with_capacity(channels.len());
    let mut timed_npcs = Vec::with_capacity(channels.len());
    let mut lights = Vec::with_capacity(channels.len());
    let mut closures = Vec::with_capacity(channels.len());
    let mut admin_channels = Vec::with_capacity(channels.len());
    let mut readiness = Vec::with_capacity(channels.len());
    let mut reporters = Vec::with_capacity(channels.len());
    let mut flushes = Vec::with_capacity(channels.len());
    for (channel, drain) in channels.into_iter().zip(&drains) {
        let owners = channel.owners;
        let runtime = owners.runtime;
        let movement_cells = owners.movement_cells;
        let (active_layers_epoch, active_layers) =
            super::super::raid_scheduler::world_change_layers(movement_cells);
        let map = match movement_cells.index() {
            crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) => {
                Some(index.map())
            }
            _ => None,
        };
        let raid = super::super::raid_scheduler::RaidScheduler {
            root,
            character: authority,
            node: proof,
            runtime,
            npc_talk: npc_talk.as_deref(),
            map,
            movement_cells,
            world: material.world,
            channel: channel.channel,
            generation: channel.generation,
            reset_epoch,
            active_layers_epoch,
            active_layers,
            bundle_digest: config
                .world_bundle
                .as_ref()
                .and_then(|bundle| bundle.digest_bytes()),
        };
        let outfit_correction = config
            .admin
            .as_ref()
            .filter(|admin| admin.outfit_correction_enabled)
            .and_then(|_| {
                super::super::admin_outfit_correction::OutfitCorrectionExecutor::from_channel_owners(
                    &owners,
                )
            });
        let admin_raid = admin_socket::raid::Context::from_config(&raid, config.admin.as_ref())
            .map_err(|_| BootError::ContentActivation("admin_raid_allowlist"))?;
        let admin_spawn = admin_socket::spawn::Context::from_config(&raid, config.admin.as_ref());
        let admin_messages =
            admin_socket::messages::Context::from_config(&raid, config.admin.as_ref(), drain);
        let rescue_map = {
            let locked = runtime.lock().await;
            let pin = locked.content_pin();
            admin_socket::RescuePlacementMap {
                world: material.world,
                channel: channel.channel,
                registration: proof.fact(),
                generation: channel.generation,
                cells: movement_cells,
                activation_sequence: pin.activation_sequence(),
                frame_digest: pin.frame_binding_digest(),
                client_digest: pin.client_artifact_digest(),
                map_digest: locked.map_revision_digest(),
                reset_epoch,
            }
        };
        let value_changes = config
            .admin
            .as_ref()
            .and_then(|admin| admin.value_changes.as_ref())
            .and_then(|policy| {
                admin_socket::adm_g10::Owner::capture(root, authority, native, policy)
            });
        admin_channels.push(admin_socket::channels::ChannelAdmin {
            scope: admin_socket::staff_rename::StaffRenameRoute::new(
                root,
                authority,
                proof,
                material.world,
                channel.channel,
                channel.generation,
            )
            .into_scope(
                value_changes,
                admin_raid,
                admin_spawn,
                admin_messages,
                drains.iter().map(|drain| drain.saves().clone()).collect(),
            ),
            rescue_map,
            outfit_correction,
        });
        gameplay.push(holder_family(Box::pin(world_reset::serve_watching_reset(
            channel.listener,
            channel.listener_config,
            owners,
            shutdown,
            &reset_watch,
            drain,
        ))));
        raids.push(Box::pin(super::super::raid_scheduler::run(
            raid,
            config.admin.as_ref(),
            drain.messages(),
            &loops_stop,
            drains.len() > 1,
        )));
        spawns.push(holder_family(Box::pin(admin_socket::spawn::run(
            admin_spawn,
            &loops_stop,
        ))));
        timed_npcs.push(Box::pin(timed_npc_loop(
            runtime,
            channel.timed_npcs,
            map.map(|map| &map.facts),
            &loops_stop,
            crate::world_clock::now_utc_ms,
            async |contact_events| {
                // Crystal a_piece_of_cake_config.lua:456-483 uses a committed next-save
                // flag for Brutus. Read errors keep the last known presence.
                let brutus = root.cake_brutus_present(material.world).await;
                let contacts = bundle_npcs::TimedNpcSpawns::read_event_contacts(
                    root,
                    material.world,
                    contact_events,
                )
                .await;
                (brutus, contacts)
            },
        )));
        lights.push(Box::pin(light_period_loop(runtime, map, &loops_stop)));
        closures.push(Box::pin(account_closure_offline_loop(
            root,
            authority,
            proof,
            runtime,
            (material.world, channel.channel),
            &loops_stop,
        )));
        readiness.push(channel.readiness);
        reporters.push(channel.reporter);
        flushes.push(channel.last_position_flush);
    }
    admin_socket::messages::join(&mut admin_channels);
    let mut gameplay = channel_set::GameplayLoops::new(gameplay);
    let mut control_task = holder_family(Box::pin(control_loop(
        control,
        root,
        authority,
        proof,
        evidence,
        &material.intents,
        config,
        native,
        Some(spawn_owners),
        premium,
        shutdown,
    )));
    let mut admin = holder_family(Box::pin(admin_socket::serve(
        config.admin.as_ref(),
        root,
        admin_channels,
        &loops_stop,
    )));
    let mut expiry = holder_family(Box::pin(both(
        both(
            audit_expiry_loop(root, authority, &loops_stop),
            both(
                online_statistics_retention_loop(root, authority, &loops_stop),
                scheduled_holder_family(Box::pin(item_audit_cleanup::run(
                    config.database.item_audit_cleanup,
                    root,
                    authority,
                    &loops_stop,
                ))),
            ),
        ),
        both(
            both(
                coin_worker::run(
                    root,
                    authority,
                    proof,
                    material.world,
                    worker_coins,
                    &loops_stop,
                ),
                scheduled_holder_family(Box::pin(journal_worker::run(
                    root,
                    authority,
                    journal,
                    &loops_stop,
                ))),
            ),
            both(
                channel_set::every(spawns),
                holder_family(Box::pin(super::super::maintenance_stages::run(
                    config
                        .admin
                        .as_ref()
                        .is_some_and(|admin| admin.maintenance_stages_enabled),
                    root,
                    proof,
                    material.world,
                    &loops_stop,
                ))),
            ),
        ),
    )));
    // Never gates serving; its end is not a shutdown reason. The public
    // projections run beside it, disabled unless configured and enabled.
    let collector = audit_collector::Collector {
        root,
        authority,
        proof,
        config: &config.audit_collector,
        t94_key_id: material
            .world_event_outcomes
            .lock()
            .ok()
            .and_then(|value| value.as_ref().and_then(|value| value.audit_key_id.clone())),
    };
    let guild_premium = super::super::guild_jobs::GuildPremiumJob {
        gate: production_premium_reads(root, config.premium_activation.as_ref()),
        client: crate::premium::client::PremiumClientConfig::from_env()
            .and_then(|config| {
                config
                    .map(|config| crate::premium::client::PremiumSnapshotClient::new(&config))
                    .transpose()
            })
            .ok()
            .flatten(),
    };
    let mut projection = holder_family(Box::pin(both(
        both(
            both(
                both(
                    highscores_loop(root, material.world, achievements, &loops_stop),
                    both(
                        both(
                            both(
                                scheduled_holder_family(Box::pin(
                                    super::super::guild_scheduler::run(
                                        root,
                                        authority,
                                        proof,
                                        material.world,
                                        &loops_stop,
                                    ),
                                )),
                                scheduled_holder_family(Box::pin(
                                    super::super::guild_scheduler::run_premium(
                                        root,
                                        authority,
                                        proof,
                                        material.world,
                                        &guild_premium,
                                        &loops_stop,
                                    ),
                                )),
                            ),
                            scheduled_holder_family(Box::pin(
                                super::super::house_rent_scheduler::run(
                                    root,
                                    authority,
                                    proof,
                                    RuntimeScopeRefV1::channel(material.world, first_channel),
                                    first_generation,
                                    &loops_stop,
                                ),
                            )),
                        ),
                        super::super::market_scheduler::run(
                            root,
                            authority,
                            proof,
                            material.world,
                            &loops_stop,
                        ),
                    ),
                ),
                channel_set::every(raids),
            ),
            account_characters_loop(
                root,
                authority,
                material
                    .account_characters
                    .lock()
                    .ok()
                    .and_then(|mut projection| projection.take()),
                &loops_stop,
            ),
        ),
        both(
            both(
                collector.run(&loops_stop),
                t94::run(
                    root,
                    authority,
                    material
                        .world_event_outcomes
                        .lock()
                        .ok()
                        .and_then(|mut value| value.take()),
                    material.world,
                    &loops_stop,
                ),
            ),
            public_projections_loop(
                root,
                authority,
                material
                    .public_projections
                    .lock()
                    .ok()
                    .and_then(|mut public| public.take()),
                &loops_stop,
            ),
        ),
    )));
    let mut projection_done = false;
    // Never gates serving either; disabled unless configured.
    let mut commands = holder_family(Box::pin(both(
        character_commands_loop(
            root,
            authority,
            proof,
            evidence,
            material
                .character_commands
                .lock()
                .ok()
                .and_then(|mut commands| commands.take()),
            &loops_stop,
        ),
        both(
            bazaar_loop(
                root,
                authority,
                proof,
                evidence,
                material
                    .bazaar
                    .lock()
                    .ok()
                    .and_then(|mut bazaar| bazaar.take()),
                &loops_stop,
            ),
            both(
                channel_set::every(timed_npcs),
                both(channel_set::every(lights), channel_set::every(closures)),
            ),
        ),
    )));
    let mut commands_done = false;
    let mut signal = pin!(signalled.cancelled());
    let mut serve_error = None;
    let mut admin_done = false;
    // A loop that ended is never polled again.
    let (mut control_done, mut expiry_done) = (false, false);
    let reason = poll_fn(|context| {
        if signal.as_mut().poll(context).is_ready() {
            return Poll::Ready("signal");
        }
        // One Channel that ends takes the node down. Under a World reset the others end their own
        // drain first.
        if gameplay.drive(context, &mut serve_error)
            && (gameplay.all_ended() || !reset_watch.requested())
        {
            return Poll::Ready("gameplay loop ended");
        }
        if !admin_done && let Poll::Ready(result) = admin.as_mut().poll(context) {
            admin_done = true;
            if let Err(error) = result {
                event(&format!(
                    "event=channel_runtime state=admin_socket_disabled reason={:?}",
                    error.kind()
                ));
            }
        }
        if control_task.as_mut().poll(context).is_ready() {
            control_done = true;
            return Poll::Ready("control loop ended");
        }
        if expiry.as_mut().poll(context).is_ready() {
            expiry_done = true;
            return Poll::Ready("audit expiry loop ended");
        }
        if !projection_done && projection.as_mut().poll(context).is_ready() {
            projection_done = true;
        }
        if !commands_done && commands.as_mut().poll(context).is_ready() {
            commands_done = true;
        }
        Poll::Pending
    })
    .await;
    // Drop an unfinished admin transaction before flush or withdrawal needs its holder.
    drop(admin);
    event(&format!("event=shutdown reason=\"{reason}\""));
    for reporter in reporters.iter().flatten() {
        reporter.stop_heartbeats();
    }
    // D3 step 10: withdraw readiness first, within the shutdown budget. The
    // loops keep being driven meanwhile, so work already inside a durability
    // pass finishes and releases the holder the withdrawal needs.
    let budget = tokio::time::Instant::now() + SHUTDOWN_BUDGET;
    // CHAR-POSITION-0 §3.2: the tracked last positions are written while the sessions are still
    // fenced in, so before the withdrawal, within its own share of the budget.
    // Every Channel writes at the same time, so they share this one share.
    if !gameplay.all_ended() {
        let mut flushing = Vec::with_capacity(flushes.len());
        for (channel, flush) in flushes.iter().enumerate() {
            if !gameplay.ended(channel) {
                flush.request();
            }
            flushing.push(Box::pin(flush.done()));
        }
        let mut flushed = vec![false; flushing.len()];
        let mut deadline = pin!(tokio::time::sleep(flush_budget));
        poll_fn(|context| {
            for (flushed, flush) in flushed.iter_mut().zip(&mut flushing) {
                *flushed = *flushed || flush.as_mut().poll(context).is_ready();
            }
            if gameplay.flushed(&flushed) || deadline.as_mut().poll(context).is_ready() {
                return Poll::Ready(());
            }
            gameplay.drive(context, &mut serve_error);
            if gameplay.flushed(&flushed) {
                return Poll::Ready(());
            }
            if !control_done && control_task.as_mut().poll(context).is_ready() {
                control_done = true;
            }
            if !expiry_done && expiry.as_mut().poll(context).is_ready() {
                expiry_done = true;
            }
            if !projection_done && projection.as_mut().poll(context).is_ready() {
                projection_done = true;
            }
            if !commands_done && commands.as_mut().poll(context).is_ready() {
                commands_done = true;
            }
            Poll::Pending
        })
        .await;
    }
    // A long save of the list leaves the withdrawal what it always had at least.
    let budget = budget.max(
        tokio::time::Instant::now() + SHUTDOWN_BUDGET.saturating_sub(LAST_POSITION_FLUSH_BUDGET),
    );
    let mut withdrawal = pin!(channel_set::withdraw(readiness.iter().copied(), budget));
    let withdrawn = poll_fn(|context| {
        if let Poll::Ready(result) = withdrawal.as_mut().poll(context) {
            return Poll::Ready(result);
        }
        gameplay.drive(context, &mut serve_error);
        if !control_done && control_task.as_mut().poll(context).is_ready() {
            control_done = true;
        }
        if !expiry_done && expiry.as_mut().poll(context).is_ready() {
            expiry_done = true;
        }
        if !projection_done && projection.as_mut().poll(context).is_ready() {
            projection_done = true;
        }
        if !commands_done && commands.as_mut().poll(context).is_ready() {
            commands_done = true;
        }
        Poll::Pending
    })
    .await;
    for ((withdrawn, activity_withdrawn), reporter) in withdrawn.into_iter().zip(&reporters) {
        if let Some(reporter) = reporter {
            reporter.withdrawn(withdrawn.as_ref().ok());
        }
        if let Err(error) = withdrawn {
            event(&format!(
                "event=readiness ready=false result=failed reason=\"{error}\""
            ));
        }
        if let Err(error) = activity_withdrawn {
            event(&format!(
                "event=readiness ready=false result=failed scope=activity reason=\"{error}\""
            ));
        }
    }
    shutdown.cancel();
    loops_stop.cancel();
    // In-flight admissions and an in-flight bootstrap are never cancelled
    // midway: each runs to its own outcome under the bounds of its durability
    // passes and Platform exchanges. The supervisor's stop timeout is the
    // outer bound; a kill after it is recovered like any crash.
    gameplay.finish().await;
    if !control_done {
        control_task.as_mut().await;
    }
    if !expiry_done {
        expiry.as_mut().await;
    }
    if !projection_done {
        projection.as_mut().await;
    }
    if !commands_done {
        commands.as_mut().await;
    }
    for reporter in reporters.into_iter().flatten() {
        reporter
            .finish(budget.saturating_duration_since(tokio::time::Instant::now()))
            .await;
    }
    let _ = std::fs::remove_file(&config.control.socket_path);
    event("event=shutdown state=complete");
    world_reset::classify_exit(&reset_watch, serve_error)
}

async fn light_period_loop(
    runtime: &Mutex<ChannelRuntimeV1>,
    map: Option<&crate::map::boot::BundleMap>,
    stop: &CancellationToken,
) {
    let Some(map) = map else {
        return;
    };
    let clock = crate::world_clock::WorldClockSource::new(
        crate::world_clock::DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS,
    );
    let mut tick =
        tokio::time::interval(Duration::from_millis(crate::world_clock::TIBIAN_MINUTE_MS));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            biased;
            () = stop.cancelled() => return,
            _ = tick.tick() => {}
        }
        let runtime = runtime.lock().await;
        if runtime.owner_fence().is_err() {
            return;
        }
        if let Some(now) = crate::world_clock::now_utc_ms()
            && let Err(error) = clock.project_light_period(map.overlay.base(), &map.facts, now)
        {
            event(&format!(
                "event=light_period_projection state=retry reason={error}"
            ));
        }
    }
}

pub(super) async fn timed_npc_loop(
    runtime: &Mutex<ChannelRuntimeV1>,
    mut timed_npcs: bundle_npcs::TimedNpcSpawns,
    effects: Option<&crate::map::facts::BundleFacts>,
    stop: &CancellationToken,
    now_utc_ms: impl Fn() -> Option<u64>,
    refresh_presence: impl AsyncFn(
        std::collections::BTreeSet<&'static str>,
    ) -> (
        Result<bool, DurabilityError>,
        Result<bundle_npcs::EventContactPresence, DurabilityError>,
    ),
) {
    if timed_npcs.is_empty() {
        return;
    }
    let mut tick =
        tokio::time::interval(Duration::from_millis(crate::world_clock::TIBIAN_MINUTE_MS));
    let mut arrival = None;
    let mut refresh = pin!(None);
    loop {
        let arrival_tick = async {
            match arrival {
                Some(deadline) => tokio::time::sleep_until(deadline).await,
                None => std::future::pending().await,
            }
        };
        let refresh_done = async {
            match refresh.as_mut().as_pin_mut() {
                Some(read) => read.await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            biased;
            () = stop.cancelled() => {
                // Let the in-flight durability read release its holder before shutdown.
                if let Some(read) = refresh.as_mut().as_pin_mut() {
                    let _ = read.await;
                }
                return;
            }
            () = arrival_tick => {}
            (brutus, contacts) = refresh_done => {
                refresh.set(None);
                match brutus {
                    Ok(present) => timed_npcs.set_brutus_present(present),
                    Err(_) => event("event=cake_brutus_projection state=retry"),
                }
                match contacts {
                    Ok(active) => timed_npcs.set_event_contacts_active(&active),
                    Err(_) => event("event=npc_event_presence state=retry"),
                }
            }
            _ = tick.tick() => {
                // Reconcile on every tick, with at most one presence read in flight.
                if refresh.is_none() {
                    refresh.set(Some(refresh_presence(timed_npcs.event_contact_events())));
                }
            }
        }
        let mut runtime = runtime.lock().await;
        let Some(now) = now_utc_ms() else {
            arrival = None;
            continue;
        };
        if let Some(Err(error)) = timed_npcs.tick_with_effects(&mut runtime, now, effects) {
            event(&format!(
                "event=timed_npc_tick state=retry reason={error:?}"
            ));
        }
        arrival = timed_npcs
            .pending_arrival(now)
            .map(|deadline| tokio::time::Instant::now() + Duration::from_millis(deadline - now));
    }
}

#[path = "coin_worker.rs"]
mod coin_worker;

#[cfg(test)]
mod tests {
    use super::{Serving, supervise};

    #[test]
    fn supervisor_does_not_embed_long_lived_loop_futures() {
        // Boot and run retain this future in their own state. Inspect its real
        // layout without constructing it on the test stack or starting any loop.
        // This bound supplements the running-node qualification, which exercises
        // the nested poll stack and actual first-control commands.
        fn future_size<F: std::future::Future>(
            _: impl FnOnce(Serving<'static, 'static, 'static>) -> F,
        ) -> usize {
            std::mem::size_of::<F>()
        }

        let bytes = future_size(supervise);
        assert!(
            bytes <= 1024 * 1024,
            "supervisor future retained {bytes} bytes of inline state"
        );
    }

    #[test]
    fn scheduled_world_pass_cannot_take_a_foreground_holder_ticket()
    -> Result<(), Box<dyn std::error::Error>> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(async {
            let root =
                super::DurabilityRoot::connect_test_runtime("postgres://node@127.0.0.1:1/game")?;
            let ticket =
                super::scheduled_holder_family(Box::pin(async { root.holder_waiter() })).await;
            assert!(
                ticket.is_none(),
                "a scheduled world pass took a foreground ticket"
            );
            Ok(())
        })
    }

    /// Staging node boot (PvP bootstrap): a spell lane permit held by gameplay startup must not
    /// forbid holder waits for the control socket family polled in the same task.
    #[test]
    fn sibling_families_keep_their_own_holder_wait() -> Result<(), Box<dyn std::error::Error>> {
        use crate::durability::{DurabilityRoot, spell_owner_commit::SpellLane};
        use crate::foundation::{ChannelId, WorldId};
        use std::future::{Future, poll_fn};
        use std::task::Poll;

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(async {
            let _root = DurabilityRoot::connect_test_runtime("postgres://node@127.0.0.1:1/game")?;
            let identity = |seed| {
                [
                    seed, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, seed,
                ]
            };
            let lane = SpellLane::new(
                WorldId::decode(&identity(1)).map_err(|error| format!("{error:?}"))?,
                ChannelId::decode(&identity(2)).map_err(|error| format!("{error:?}"))?,
            );
            let (held_tx, held_rx) = tokio::sync::oneshot::channel::<()>();
            let (release_tx, release_rx) = tokio::sync::oneshot::channel::<()>();
            let mut gameplay = super::holder_family(Box::pin(async {
                let permit = lane.try_acquire_unparked().ok_or("test lane is not idle")?;
                if !crate::durability::holder_wait_forbidden() {
                    return Err("a permit holder may wait for the holder");
                }
                let _ = held_tx.send(());
                let _ = release_rx.await;
                drop(permit);
                Ok(())
            }));
            let mut control = super::holder_family(Box::pin(async {
                held_rx.await.map_err(|_| "permit never held")?;
                let forbidden = crate::durability::holder_wait_forbidden();
                let _ = release_tx.send(());
                if forbidden {
                    return Err("the sibling family inherited the permit's holder wait ban");
                }
                Ok(())
            }));
            let (mut gameplay_result, mut control_result) = (None, None);
            poll_fn(|context| {
                if gameplay_result.is_none()
                    && let Poll::Ready(result) = gameplay.as_mut().poll(context)
                {
                    gameplay_result = Some(result);
                }
                if control_result.is_none()
                    && let Poll::Ready(result) = control.as_mut().poll(context)
                {
                    control_result = Some(result);
                }
                if gameplay_result.is_some() && control_result.is_some() {
                    Poll::Ready(())
                } else {
                    Poll::Pending
                }
            })
            .await;
            control_result.ok_or("control family did not finish")??;
            gameplay_result.ok_or("gameplay family did not finish")??;
            Ok(())
        })
    }
}
