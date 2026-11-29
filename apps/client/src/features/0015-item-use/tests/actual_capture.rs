//! Untouched real Source USE/barrier snapshots and independent cold wave/return epochs.
use super::*;
use crate::play::capture_test_support::{self as replay, Capture, Command, Epoch};
use oteryn_session::test_support::wire;

fn caps(value: &serde_json::Value) -> Result<Vec<u32>, ScopeError> {
    value["selected_capabilities"]
        .as_array()
        .ok_or("captured selected capabilities")?
        .iter()
        .map(|id| Ok(u32::try_from(id.as_u64().ok_or("captured capability")?)?))
        .collect()
}
fn view(epoch: &Epoch) -> Result<PlayView, ScopeError> {
    let mut view = PlayView::from_join(epoch.session.join_snapshot())?;
    view.set_live_map(
        &epoch
            .session
            .world_map_snapshot()
            .ok_or("actual server Map17")?,
    )?;
    Ok(view)
}
async fn enter(capture: &Capture) -> Result<(), ScopeError> {
    let metadata = capture.value["source_admission"].clone();
    let command = Command::read(&capture.value["entry_command"])?;
    let intent = wire::world_object::decode_use_intent_target(&caps(&metadata)?, &command.payload)
        .map_err(|error| format!("actual source USE payload: {error:?}"))?;
    let wire::world_object::UseTarget::Item(handle) = intent.target else {
        return Err("actual native core USE must use its displayed inventory handle".into());
    };
    let epoch = replay::epoch(
        metadata,
        capture.character,
        capture.frames("initial_frames")?,
        Some(command),
        capture.frames("entry_frames")?,
    )
    .await?;
    let mut view = view(&epoch)?;
    let (source, floor) = replay::position(&capture.value["source_position"])?;
    assert_eq!(view.own(), source);
    assert_eq!(view.floor, floor);
    let (link, commands, outbox) = play_channel();
    let Epoch {
        session,
        trigger,
        peer,
    } = epoch;
    let runner = tokio::spawn(run_session(session, commands, outbox));
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while !link
            .inventory_panel()
            .rows()
            .iter()
            .any(|row| row.handle == handle)
        {
            view.tick(&link)
                .map_err(|error| format!("actual source inventory: {error:?}"))?;
            tokio::task::yield_now().await;
        }
        Ok::<(), ScopeError>(())
    })
    .await
    .map_err(|_| "actual source inventory handle unavailable")??;
    assert!(link.inventory_select(handle));
    assert!(link.inventory_use_with());
    // Pinned Crystal source-room obelisk; exact placement/revision comes from captured Map17.
    assert!(view.use_with_click(TileCoord::new(32375, 31157), &link));
    view.in_flight = true;
    view.inputs
        .push_back(Input::Arrow(crate::input::StepDir::North));
    let (destination, floor) = replay::position(&capture.value["destination_position"])?;
    render_until(
        &mut view,
        &link,
        destination,
        tr!("Entered activity instance. Use the exit to return."),
    )
    .await?;
    assert_eq!(view.floor, floor);
    assert!(view.inputs.is_empty());
    assert!(!view.in_flight);
    assert!(link.inventory_panel().selected_item().is_none());
    assert!(view.scene().sprites().len() > 1);
    drop(link);
    runner.await?;
    trigger.send(()).await?;
    peer.await??;
    Ok(())
}
async fn wave(capture: &Capture, stage: &serde_json::Value) -> Result<(), ScopeError> {
    let raw = replay::frames(&stage["frames"])?;
    let (initial, updates) = replay::split_initial(&raw)?;
    let epoch = replay::epoch(
        stage["admission"].clone(),
        capture.character,
        initial,
        None,
        updates,
    )
    .await?;
    let mut view = view(&epoch)?;
    let (link, commands, outbox) = play_channel();
    let Epoch {
        session,
        trigger,
        peer,
    } = epoch;
    let runner = tokio::spawn(run_session(session, commands, outbox));
    // Any post-initial updates remain in this same captured cold epoch.
    trigger.send(()).await?;
    let wave = stage["wave"].as_u64().ok_or("actual wave number")?;
    let label = match wave {
        1 => "[ReducedHealth 1]",
        2 => "[ReducedHealth 5]",
        3 => "[ReducedHealth 15]",
        4 => "[ReducedHealth! 0]",
        _ => return Err("unexpected captured Soulpit wave".into()),
    };
    let (position, floor) = replay::position(&stage["position"])?;
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            view.tick(&link)
                .map_err(|error| format!("actual wave render: {error:?}"))?;
            let scene = view.scene();
            if view.own() == position
                && view.floor == floor
                && scene.native_name_fragment_rendered(label)
            {
                assert!(scene.sprites().len() > 1);
                break;
            }
            tokio::task::yield_now().await;
        }
        Ok::<(), ScopeError>(())
    })
    .await
    .map_err(|_| format!("actual wave{wave} native badge not rendered: {label}"))??;
    drop(link);
    runner.await?;
    trigger.send(()).await?;
    peer.await??;
    Ok(())
}
async fn returned(capture: &Capture) -> Result<(), ScopeError> {
    if capture.value["autonomous_return"] != true || !capture.value["return_command"].is_null() {
        return Err("completed Soulpit capture must retain its autonomous return".into());
    }
    let (initial, subsequent) = replay::split_initial(&capture.frames("return_frames")?)?;
    let epoch = replay::epoch(
        capture.value["before_return_admission"].clone(),
        capture.character,
        initial,
        None,
        subsequent,
    )
    .await?;
    let mut view = view(&epoch)?;
    let (link, commands, outbox) = play_channel();
    let Epoch {
        session,
        trigger,
        peer,
    } = epoch;
    let runner = tokio::spawn(run_session(session, commands, outbox));
    trigger.send(()).await?;
    let (destination, floor) = replay::position(&capture.value["return_position"])?;
    render_until(
        &mut view,
        &link,
        destination,
        tr!("Returned to the channel."),
    )
    .await?;
    assert_eq!(view.floor, floor);
    assert!(view.scene().sprites().len() > 1);
    drop(link);
    runner.await?;
    trigger.send(()).await?;
    peer.await??;
    Ok(())
}
#[test]
fn srx3_soulpit_actual_server_transcript_native_use_waves_icons_and_return()
-> Result<(), ScopeError> {
    let Some(capture) = Capture::load("SRX3_SOULPIT_CAPTURE_PATH")? else {
        return Ok(());
    };
    let started = std::time::Instant::now();
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
                enter(&capture).await?;
                let stages = capture.value["wave_stages"]
                    .as_array()
                    .ok_or("actual captured waves")?;
                assert_eq!(
                    stages.len(),
                    4,
                    "all donor Soulpit wave snapshots must be actual server data"
                );
                for stage in stages {
                    wave(&capture, stage).await?;
                }
                returned(&capture).await?;
                Ok::<(), ScopeError>(())
            })?
        })?
        .join()
        .map_err(|_| "actual Soulpit native replay thread panicked")??;
    eprintln!(
        "SRX3_SOULPIT ACTUAL_SERVER_NATIVE_PLAY_COMPLETED use,waves1-4,icons,autonomous_return duration={:?}",
        started.elapsed()
    );
    Ok(())
}

#[path = "actual_capture_exit.rs"]
mod early_exit;

async fn replay_g36(capture: Capture) -> Result<(), ScopeError> {
    let raw = replay::hex(&capture.value["server_stream"])?;
    let mut stream = raw.as_slice();
    let accepted = oteryn_session::read_frame(&mut stream).await?;
    let envelope = wire::decode_wire_envelope(&accepted)?;
    let admission = wire::decode_server_accepted(envelope.payload())?;
    assert_eq!(
        admission.game_session_id.as_bytes().as_slice(),
        replay::hex(&capture.value["session_id"])?
    );
    assert_eq!(admission.next_command_id, 1);
    let mut frames = Vec::new();
    while !stream.is_empty() {
        frames.push(oteryn_session::read_frame(&mut stream).await?);
    }
    let (initial, subsequent) = replay::split_initial(&frames)?;
    let mut replies = 0;
    let mut barrier_started = false;
    for raw in &subsequent {
        let frame = wire::decode_wire_envelope(raw)?;
        if frame.message_type() == wire::MessageType::SnapshotBegin {
            barrier_started = true;
        }
        if frame.message_type() == wire::MessageType::CommandResult && !barrier_started {
            let reply = wire::decode_command_result(frame.payload())?;
            assert_eq!(reply.command_id, admission.next_command_id);
            assert_eq!(reply.status, oteryn_session::CommandStatus::Accepted);
            let disposition = wire::world_object::decode_use_result(reply.payload)
                .map_err(|error| format!("G36 captured reply: {error:?}"))?;
            assert_eq!(disposition, wire::world_object::UseDisposition::Committed);
            replies += 1;
        }
    }
    assert_eq!(replies, 1, "exactly one G36 USE result");
    let core_definition = capture.value["core_definition"]
        .as_u64()
        .ok_or("G36 missing Core definition")?;
    let raw_client = replay::hex(&capture.value["client_stream"])?;
    let mut client_stream = raw_client.as_slice();
    let mut command = None;
    let mut scope_ack = None;
    while !client_stream.is_empty() {
        let raw = oteryn_session::read_frame(&mut client_stream).await?;
        let frame = wire::decode_wire_envelope(&raw)?;
        if frame.message_type() != wire::MessageType::ClientCommand {
            assert_eq!(frame.message_type(), wire::MessageType::LivenessAck);
            continue;
        }
        if command.is_some() {
            let ack = frame.client_command(frame.connection_generation())?;
            let binding = wire::activity_scope::decode_activity_scope_ack(ack.payload)
                .map_err(|error| format!("G36 invalid scope ACK: {error:?}"))?;
            if ack.command_type != wire::activity_scope::COMMAND_TYPE_ACTIVITY_SCOPE_ACK
                || ack.command_id != 1
                || binding.session.as_slice()
                    != replay::hex(&capture.value["destination_session_id"])?
                || scope_ack.replace((binding, raw)).is_some()
            {
                return Err("G36 invalid or duplicate captured destination ACK".into());
            }
            continue;
        }
        let sent = frame.client_command(admission.connection_generation)?;
        assert_eq!(
            sent.command_type,
            wire::world_object::COMMAND_TYPE_USE_INTENT
        );
        assert_eq!(sent.command_id, admission.next_command_id);
        if let Some(binding) = frame.client_command_session_id()? {
            assert_eq!(binding, admission.game_session_id.as_bytes().as_slice());
        }
        command = Some(Command {
            kind: sent.command_type,
            payload: sent.payload.to_vec(),
        });
    }
    let command = command.ok_or("G36 transmitted USE frame missing")?;
    let intent = wire::world_object::decode_use_intent_target(
        &admission.selected_capabilities,
        &command.payload,
    )
    .map_err(|error| format!("G36 captured USE: {error:?}"))?;
    let wire::world_object::UseTarget::Item(handle) = intent.target else {
        return Err("G36 command did not use the issued Core handle".into());
    };
    let (ack_binding, ack_frame) = scope_ack.ok_or("G36 capture missing destination ACK")?;
    let epoch = replay::captured_epoch(
        capture.character,
        accepted,
        initial,
        command,
        subsequent,
        ack_frame,
    )
    .await?;
    let mut view = view(&epoch)?;
    assert_eq!(view.own(), TileCoord::new(32375, 31158));
    assert_eq!(view.floor, 8);
    let (link, commands, outbox) = play_channel();
    let Epoch {
        session,
        trigger,
        peer,
    } = epoch;
    let runner = tokio::spawn(run_session(session, commands, outbox));
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            view.tick(&link)
                .map_err(|error| format!("G36 native inventory: {error:?}"))?;
            let rows = link.inventory_panel().rows();
            let core = rows
                .iter()
                .filter(|row| u64::from(row.item_definition_ref.get()) == core_definition)
                .collect::<Vec<_>>();
            if !core.is_empty() {
                assert_eq!(core.len(), 1);
                assert_eq!(core[0].handle, handle);
                assert_eq!(core[0].count.get(), 1);
                assert_ne!(core[0].appearance_id, 0);
                return Ok::<(), ScopeError>(());
            }
            tokio::task::yield_now().await;
        }
    })
    .await??;
    assert!(link.inventory_select(handle));
    assert!(link.inventory_use_with());
    assert!(view.use_with_click(TileCoord::new(32375, 31157), &link));
    render_until(
        &mut view,
        &link,
        TileCoord::new(32373, 31151),
        tr!("Entered activity instance. Use the exit to return."),
    )
    .await?;
    assert_eq!(view.floor, 8);
    assert!(view.scene().sprites().len() > 1);
    assert!(
        link.inventory_panel()
            .rows()
            .iter()
            .all(|row| u64::from(row.item_definition_ref.get()) != core_definition)
    );
    assert!(link.inventory_panel().selected_item().is_none());
    {
        let mailbox = crate::play::mailbox::lock(&link.mailbox);
        let binding = mailbox
            .activity_scope
            .as_ref()
            .ok_or("G36 rendered scope missing")?;
        assert_eq!(binding.handoff, ack_binding.handoff);
        assert_eq!(
            binding.source_session,
            *admission.game_session_id.as_bytes()
        );
        assert_eq!(
            binding.session.as_slice(),
            replay::hex(&capture.value["destination_session_id"])?
        );
    }
    drop(link);
    runner.await?;
    trigger.send(()).await?;
    peer.await??;
    Ok(())
}

#[test]
#[ignore = "requires the live G36 node-boot capture"]
fn g36_client_replays_live_soulpit_entry() -> Result<(), ScopeError> {
    let capture = Capture::load_schema("NODE_BOOT_G36_CAPTURE", "OTERYN_G36_ENTRY/v1")?
        .ok_or("G36 live capture is mandatory")?;
    let run = std::env::var("NODE_BOOT_G36_RUN")?;
    assert!(!run.is_empty());
    assert_eq!(capture.value["run"], run);
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            oteryn_client_runtime::ClientRuntime::new()?.block_on(replay_g36(capture))?
        })?
        .join()
        .map_err(|_| "G36 native replay panicked")??;
    eprintln!("G36_NATIVE_REPLAY_COMPLETE");
    Ok(())
}
