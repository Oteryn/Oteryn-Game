//! Replay the actual node's USE frames and fresh admission through native play.
use super::*;
use crate::play::capture_test_support::{Error, frames, hex};
use oteryn_client_runtime::world_interaction::{Action, Target};
use oteryn_client_ui::world_interaction::menu::Menu;
use oteryn_session::test_support::wire::{self, MessageType, world_object};
use oteryn_session::{Admission, CharacterId, ItemHandle, Session, read_frame, write_frame};
use serde_json::Value;
use tokio::io::DuplexStream;

type Counts = [u64; 3];
type Peer = tokio::task::JoinHandle<Result<(), Error>>;

fn counts(panel: &PlayLink, refs: Counts) -> Counts {
    refs.map(|reference| {
        panel
            .inventory_panel()
            .rows()
            .iter()
            .filter(|item| u64::from(item.item_definition_ref.get()) == reference)
            .map(|item| u64::from(item.count.get()))
            .sum()
    })
}

fn handle(link: &PlayLink, reference: u64, quantity: u32) -> Result<ItemHandle, Error> {
    link.inventory_panel()
        .rows()
        .iter()
        .find(|item| {
            u64::from(item.item_definition_ref.get()) == reference && item.count.get() == quantity
        })
        .map(|item| item.handle)
        .ok_or_else(|| format!("missing inventory row {reference} x {quantity}").into())
}

async fn send(server: &mut DuplexStream, frames: &[Vec<u8>]) -> Result<(), Error> {
    for frame in frames {
        // Liveness is connection-local. Every state/result frame stays byte-identical.
        if wire::decode_wire_envelope(frame)?.message_type() != MessageType::LivenessProbe {
            write_frame(server, frame).await?;
        }
    }
    Ok(())
}

async fn exchange(
    server: &mut DuplexStream,
    accepted: &wire::ServerAcceptedFields,
    command_id: u64,
    step: &Value,
) -> Result<(), Error> {
    let request = read_frame(server).await?;
    let envelope = wire::decode_wire_envelope(&request)?;
    let command = envelope.client_command(accepted.connection_generation)?;
    assert_eq!(command.command_id, command_id);
    assert_eq!(command.command_type, world_object::COMMAND_TYPE_USE_INTENT);
    assert_eq!(command.payload, hex(&step["payload"])?);
    send(server, &frames(&step["frames"])?).await
}

async fn admit(
    initial: Vec<Vec<u8>>,
    character: CharacterId,
    stages: Vec<Value>,
) -> Result<(Session<DuplexStream>, Peer), Error> {
    let first = initial.first().ok_or("missing captured ServerAccepted")?;
    let accepted = wire::decode_server_accepted(wire::decode_wire_envelope(first)?.payload())?;
    let capabilities = accepted.selected_capabilities.clone();
    let schema_revision = accepted.schema_revision;
    let (client, mut server) = tokio::io::duplex(4 * 1024 * 1024);
    let peer = tokio::spawn(async move {
        let bootstrap = read_frame(&mut server).await?;
        let envelope = wire::decode_wire_envelope(&bootstrap)?;
        let bootstrap = envelope.client_bootstrap()?;
        assert_eq!(*bootstrap.character_id.as_bytes(), *character.as_bytes());
        send(&mut server, &initial).await?;
        for (offset, stage) in stages.iter().enumerate() {
            exchange(
                &mut server,
                &accepted,
                accepted.next_command_id + u64::try_from(offset)?,
                stage,
            )
            .await?;
        }
        // Keep the receive half open until the client has applied the last delta.
        let mut trailing = [0];
        assert_eq!(
            tokio::io::AsyncReadExt::read(&mut server, &mut trailing).await?,
            0
        );
        Ok(())
    });
    let session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision,
            character_id: character,
            admission_material: b"node-boot-q01-replay",
            client_build_id: "q01-native-item-use-replay",
            supported_capabilities: &capabilities,
            deadline: Duration::from_secs(5),
        },
    )
    .await?;
    Ok((session, peer))
}

async fn apply(
    session: &mut Session<DuplexStream>,
    view: &mut PlayView,
    link: &PlayLink,
    outbox: &Outbox,
    rx: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    step: &Value,
    refs: Counts,
) -> Result<(), Error> {
    let PlayCommand::WorldContext(command) = rx.try_recv()? else {
        return Err("native gesture did not enqueue WorldContext".into());
    };
    assert!(rx.try_recv().is_err());
    outbox.world_context_run(session, &command).await?;
    assert_eq!(
        link.world_context_feedback().as_deref(),
        step["feedback"].as_str()
    );
    let expected: Counts = serde_json::from_value(step["counts"].clone())?;
    outbox.push(session.take_events());
    view.tick(link)
        .map_err(|error| format!("Q01 native projection: {error:?}"))?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while counts(link, refs) != expected {
        outbox.push(
            session
                .wait_for_events(deadline.saturating_duration_since(tokio::time::Instant::now()))
                .await?,
        );
        view.tick(link)
            .map_err(|error| format!("Q01 native projection: {error:?}"))?;
    }
    Ok(())
}

async fn replay_fishing(capture: Value) -> Result<(), Error> {
    let character = CharacterId::decode(&hex(&capture["character_id"])?)?;
    let fishing = capture["fishing"]
        .as_array()
        .ok_or("missing captured fishing commands")?;
    let (mut session, peer) =
        admit(frames(&capture["initial"])?, character, fishing.clone()).await?;
    let mut view = PlayView::from_join(session.join_snapshot())?;
    view.set_live_map(
        &session
            .world_map_snapshot()
            .ok_or("missing real water map")?,
    )?;
    let (link, mut commands, outbox) = play_channel();
    crate::play::session_initialize::initialize_admission(&session, &outbox)?;
    let fishing_refs: Counts = serde_json::from_value(capture["fishing_refs"].clone())?;
    let (water, floor) = crate::play::capture_test_support::position(&capture["water"])?;
    assert_eq!(view.floor, floor);
    let before = counts(&link, fishing_refs);
    assert_eq!(before[0..2], [1, 1]);
    let caught = [1, 0, before[2] + 1];
    let rod = handle(&link, fishing_refs[0], 1)?;
    let mut commits = 0;
    for step in fishing {
        assert!(link.inventory_select(rod));
        assert!(link.inventory_use_with());
        view.primary_click(water, &link)?;
        assert!(view.inputs.is_empty(), "the fishing click must not walk");
        apply(
            &mut session,
            &mut view,
            &link,
            &outbox,
            &mut commands,
            step,
            fishing_refs,
        )
        .await?;
        if step["feedback"] == "Use with: completed" {
            commits += 1;
            assert_eq!(counts(&link, fishing_refs), caught);
        }
    }
    assert_eq!(commits, 1);
    let last = fishing.last().ok_or("missing no-bait refusal")?;
    assert_eq!(last["feedback"], "Use with: nothing to use here");
    assert_eq!(counts(&link, fishing_refs), caught);

    let old_id = session.join_snapshot().game_session_id;
    drop(session);
    peer.await??;
    fresh_inventory(&capture, character, old_id, fishing_refs, caught).await
}

async fn replay_coins(capture: Value) -> Result<(), Error> {
    let character = CharacterId::decode(&hex(&capture["character_id"])?)?;
    let coin = &capture["coin"];
    let (mut session, peer) =
        admit(frames(&capture["initial"])?, character, vec![coin.clone()]).await?;
    let mut view = PlayView::from_join(session.join_snapshot())?.with_join_scene(&session)?;
    let (link, mut commands, outbox) = play_channel();
    crate::play::session_initialize::initialize_admission(&session, &outbox)?;
    let coin_refs: Counts = serde_json::from_value(capture["coin_refs"].clone())?;
    let coin_before: Counts = serde_json::from_value(capture["coin_before"].clone())?;
    assert_eq!(counts(&link, coin_refs), coin_before);
    let source = handle(&link, coin_refs[0], 100)?;
    assert!(link.inventory_select(source));
    assert!(link.inventory_use_with());
    let next = session.next_command_id();
    assert!(!link.inventory_use_with());
    assert!(link.use_with_armed());
    assert_eq!(
        link.world_context_feedback().as_deref(),
        Some("Use with: choose another target")
    );
    assert!(commands.try_recv().is_err());
    assert_eq!(session.next_command_id(), next);
    assert!(view.secondary_click_cancels_targeting(&link));

    assert_eq!(counts(&link, coin_refs), coin_before);

    assert_eq!(hex(&capture["receipt"]["transaction_id"])?.len(), 16);
    assert_eq!(
        capture["receipt"]["command_id"].as_u64(),
        Some(session.next_command_id())
    );
    let menu = Menu::new(Target::Item(source), true, false).with_targeting(true);
    assert!(view.world_context_choose(&link, &menu, Action::Use));
    apply(
        &mut session,
        &mut view,
        &link,
        &outbox,
        &mut commands,
        coin,
        coin_refs,
    )
    .await?;
    assert_eq!(coin["feedback"], "Use: completed");
    let coin_after = [
        coin_before[0]
            .checked_sub(100)
            .ok_or("missing source gold")?,
        coin_before[1] + 1,
        coin_before[2],
    ];
    assert_eq!(counts(&link, coin_refs), coin_after);
    assert!(
        link.inventory_panel()
            .rows()
            .iter()
            .all(|item| item.handle != source)
    );
    let old_id = session.join_snapshot().game_session_id;
    drop(session);
    peer.await??;
    fresh_inventory(&capture, character, old_id, coin_refs, coin_after).await
}

async fn fresh_inventory(
    capture: &Value,
    character: CharacterId,
    old_id: wire::GameSessionId,
    refs: Counts,
    expected: Counts,
) -> Result<(), Error> {
    let (fresh, peer) = admit(frames(&capture["fresh"])?, character, Vec::new()).await?;
    assert_ne!(fresh.join_snapshot().game_session_id, old_id);
    let (fresh_link, _, outbox) = play_channel();
    crate::play::session_initialize::initialize_admission(&fresh, &outbox)?;
    assert_eq!(counts(&fresh_link, refs), expected);
    drop(fresh);
    peer.await??;
    Ok(())
}

fn run_capture(
    name: &'static str,
    replay: impl AsyncFnOnce(Value) -> Result<(), Error> + Send + 'static,
) -> Result<(), Error> {
    let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return Ok(());
    };
    let path = std::path::Path::new(&root).join(name);
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let capture = std::fs::read(path)?;
            if capture.len() > 32 * 1024 * 1024 {
                return Err("Q01 capture exceeded its bound".into());
            }
            ClientRuntime::new()?.block_on(async {
                tokio::time::timeout(
                    Duration::from_secs(30),
                    replay(serde_json::from_slice(&capture)?),
                )
                .await?
            })?
        })?
        .join()
        .map_err(|_| "Q01 native replay thread panicked")??;
    eprintln!("Q01_NATIVE_CAPTURE_COMPLETED {name}");
    Ok(())
}

#[test]
fn q01_native_coin_conversion_replay() -> Result<(), Error> {
    run_capture("q01-coin-conversion.json", replay_coins)
}

#[test]
fn q01_native_fishing_replay() -> Result<(), Error> {
    run_capture("q01-fishing.json", replay_fishing)
}
