use oteryn_client::play::{PlayView, play_channel, run_session};
use oteryn_client_runtime::world_interaction::Action;
use oteryn_client_ui::inventory::movement::DragItem;
use oteryn_protocol_oteryn as wire;
use oteryn_renderer::TileCoord;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::{num::NonZeroU64, time::Duration};
use tokio::io::DuplexStream;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const CAPABILITIES: &[u32] = &[4, 6, 11, 15, 18, 31];
const DEADLINE: Duration = Duration::from_secs(5);

#[derive(Clone, Copy)]
enum ActionTrace {
    Use,
    Move,
}

#[test]
fn recorded_use_walk_keeps_native_control_pending_until_one_terminal_reply() -> TestResult {
    run_trace(ActionTrace::Use, USE_FRAMES)
}

#[test]
fn recorded_move_walk_clears_native_drag_on_terminal_refusal() -> TestResult {
    run_trace(ActionTrace::Move, MOVE_FRAMES)
}

fn run_trace(action: ActionTrace, trace: &'static str) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async { tokio::time::timeout(DEADLINE, replay(action, trace)).await? })
        })?
        .join()
        .map_err(|_| "M02 native replay panicked")?
}

fn identity(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

fn frames(trace: &str) -> TestResult<Vec<Vec<u8>>> {
    trace
        .lines()
        .filter(|line| !line.is_empty())
        .map(|line| {
            if !line.is_ascii() || !line.len().is_multiple_of(2) {
                return Err("malformed M02 trace".into());
            }
            (0..line.len())
                .step_by(2)
                .map(|offset| Ok(u8::from_str_radix(&line[offset..offset + 2], 16)?))
                .collect()
        })
        .collect()
}

async fn replay(action: ActionTrace, recorded: &str) -> TestResult {
    let frames = frames(recorded)?;
    let commit = frames
        .iter()
        .position(|frame| {
            wire::decode_wire_envelope(frame)
                .is_ok_and(|wire| wire.message_type() == wire::MessageType::SnapshotCommit)
        })
        .ok_or("recorded snapshot commit")?;
    let (snapshot, play) = frames.split_at(commit + 1);
    let (terminal, approach) = play.split_last().ok_or("recorded action frames")?;
    let mut steps = 0;
    for frame in approach {
        let envelope = wire::decode_wire_envelope(frame)?;
        assert_ne!(envelope.message_type(), wire::MessageType::CommandResult);
        if envelope.message_type() == wire::MessageType::StateDelta
            && wire::decode_state_delta(envelope.payload())?.domain_id == 1
        {
            steps += 1;
        }
    }
    assert_eq!(
        steps,
        match action {
            ActionTrace::Use => 2,
            ActionTrace::Move => 3,
        }
    );
    let terminal_envelope = wire::decode_wire_envelope(terminal)?;
    assert_eq!(
        terminal_envelope.message_type(),
        wire::MessageType::CommandResult
    );
    let terminal_reply = wire::decode_command_result(terminal_envelope.payload())?;
    assert_eq!(terminal_reply.command_id, 1);
    assert_eq!(terminal_reply.status, wire::CommandStatus::Accepted);

    let (client, mut peer) = tokio::io::duplex(1 << 20);
    let (session, joined) = tokio::join!(
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&identity(4))?,
                admission_material: b"m02-approach-replay",
                client_build_id: "m02-native-replay",
                supported_capabilities: CAPABILITIES,
                deadline: DEADLINE,
            }
        ),
        join_peer(&mut peer, snapshot),
    );
    joined?;
    let session = session?;
    let mut view = PlayView::from_join(session.join_snapshot())?;
    view.set_live_map(
        &session
            .world_map_snapshot()
            .ok_or("recorded map snapshot")?,
    )?;
    let (link, commands, outbox) = play_channel();
    let worker = tokio::spawn(run_session(session, commands, outbox));
    let door = TileCoord::new(1, 6);
    let kind = match action {
        ActionTrace::Use => {
            let menu = view
                .world_context(door, &link)
                .ok_or("recorded door context")?;
            assert!(view.world_context_choose(&link, &menu, Action::Use));
            // A second click may go out before the answer, so the door keeps its menu.
            assert_eq!(view.world_context(door, &link), Some(menu));
            wire::world_object::COMMAND_TYPE_USE_INTENT
        }
        ActionTrace::Move => {
            let handle = coin_handle(snapshot)?;
            assert!(link.item_drag_begin(DragItem {
                equipped: false,
                handle,
                count: 1
            }));
            link.item_drag_drop(Some(oteryn_session::ItemMoveDestination::Ground(
                oteryn_session::item_movement::WorldTilePosition {
                    x: 7,
                    y: 5,
                    floor: 7,
                },
            )));
            assert!(link.item_movement().pending);
            wire::item_view::COMMAND_TYPE_ITEM_MOVE_INTENT
        }
    };
    let command = read_frame(&mut peer).await?;
    let command = wire::decode_wire_envelope(&command)?.client_command(1)?;
    assert_eq!(command.command_id, terminal_reply.command_id);
    assert_eq!(command.command_type, kind);
    for frame in approach {
        write_frame(&mut peer, frame).await?;
    }
    tokio::task::yield_now().await;
    match action {
        ActionTrace::Use => {
            assert_eq!(
                link.world_context_feedback().as_deref(),
                Some("Waiting for server")
            );
            assert!(view.world_context(door, &link).is_some());
        }
        ActionTrace::Move => assert!(link.item_movement().pending),
    }
    write_frame(&mut peer, terminal).await?;
    match action {
        ActionTrace::Use => {
            while link.world_context_feedback().as_deref() == Some("Waiting for server") {
                tokio::task::yield_now().await;
            }
            assert_eq!(
                link.world_context_feedback().as_deref(),
                Some("Use: completed")
            );
            assert!(view.world_context(door, &link).is_some());
        }
        ActionTrace::Move => {
            while link.item_movement().pending {
                tokio::task::yield_now().await;
            }
            let movement = link.item_movement();
            assert_eq!(movement.feedback, Some("Too far away"));
            assert!(movement.dragged.is_none());
            assert!(movement.prompt.is_none());
        }
    }
    drop(peer);
    worker.await?;
    Ok(())
}

async fn join_peer(peer: &mut DuplexStream, snapshot: &[Vec<u8>]) -> TestResult {
    read_frame(peer).await?;
    write_frame(
        peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&identity(1))?,
            world_id: wire::WorldId::decode(&identity(2))?,
            channel_id: wire::ChannelId::decode(&identity(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: CAPABILITIES,
        })?,
    )
    .await?;
    for frame in snapshot {
        write_frame(peer, frame).await?;
    }
    Ok(())
}

fn coin_handle(snapshot: &[Vec<u8>]) -> TestResult<NonZeroU64> {
    use wire::world_map::{MapOrigin, STATE_DOMAIN_WORLD_MAP_VIEW, decode_world_map_snapshot};
    for frame in snapshot {
        let envelope = wire::decode_wire_envelope(frame)?;
        if envelope.message_type() != wire::MessageType::SnapshotChunk {
            continue;
        }
        for domain in wire::decode_snapshot_chunk(envelope.payload())?.1 {
            if domain.domain_id != STATE_DOMAIN_WORLD_MAP_VIEW {
                continue;
            }
            let map =
                decode_world_map_snapshot(domain.payload).map_err(|error| format!("{error:?}"))?;
            for tile in map
                .tiles
                .iter()
                .filter(|tile| (tile.position.x, tile.position.y) == (1, 5))
            {
                if let Some(handle) = tile.items.iter().find_map(|item| match item.origin {
                    MapOrigin::Handle(handle) => Some(handle),
                    _ => None,
                }) {
                    return Ok(handle);
                }
            }
        }
    }
    Err("recorded source coin is absent".into())
}

// Original frames from the dispatch PostgreSQL far USE case, through its first result.
const USE_FRAMES: &str = concat!(
    "080b100122070801100118910f\n",
    "080c100122960f08011a910f0a6808011001180222600a205122ebb79f7445cdfcf0abc3d43aa29bef08fbc00b454691",
    "6bd3a3938dcf32bf120608021006180e1a10343ade02835b9c631d3fffc2f3e125d6222208011210343ade02835b9c63",
    "1d3fffc2f3e125d61801220608021006180e280338640a0808091001180122000a08080b1001180122000a860e081110",
    "01180122fd0d0a4c0a205122ebb79f7445cdfcf0abc3d43aa29bef08fbc00b4546916bd3a3938dcf32bf122065145fe4",
    "7733e0437bc0c00ac274ddff6f090aee862e70f9954abbf35181235b220608021006180e120f0a02180e120610012000",
    "400120960112110a040802180e120610012000400120960112110a040804180e120610012000400120960112190a0408",
    "06180e1206100120004001120610012001400220960112110a040808180e120610012000400120960112110a04080a18",
    "0e120610012000400120960112110a04080c180e120610012000400120960112110a04080e180e120610012000400120",
    "960112110a040810180e120610012000400120960112190a040812180e12061001200040011206100120014002209601",
    "12110a040814180e120610012000400120960112110a041002180e120610012000400120960112130a0608021002180e",
    "120610012000400120960112130a0608041002180e1206100120004001209601121b0a0608061002180e120610012000",
    "4001120610012001400220960112130a0608081002180e120610012000400120960112130a06080a1002180e12061001",
    "20004001209601121f0a06080c1002180e1206100120004001120a08962d1001200138dd0c20960112130a06080e1002",
    "180e120610012000400120960112130a0608101002180e1206100120004001209601121b0a0608121002180e12061001",
    "20004001120610012001400220960112130a0608141002180e120610012000400120960112110a041004180e12061001",
    "2000400120960112130a0608021004180e120610012000400120960112130a0608041004180e12061001200040012096",
    "01121b0a0608061004180e1206100120004001120610012001400220960112130a0608081004180e1206100120004001",
    "20960112130a06080a1004180e120610012000400120960112130a06080c1004180e120610012000400120960112130a",
    "06080e1004180e120610012000400120960112130a0608101004180e1206100120004001209601121b0a060812100418",
    "0e1206100120004001120610012001400220960112130a0608141004180e120610012000400120960112110a04100618",
    "0e120610012000400120960112130a0608021006180e120610012000400120960112130a0608041006180e1206100120",
    "00400120960112130a0608061006180e120610012000400120960112130a0608081006180e1206100120004001209601",
    "12130a06080a1006180e120610012000400120960112130a06080c1006180e120610012000400120960112130a06080e",
    "1006180e120610012000400120960112130a0608101006180e1206100120004001209601121b0a0608121006180e1206",
    "100120004001120610012001400220960112130a0608141006180e120610012000400120960112110a041008180e1206",
    "10012000400120960112130a0608021008180e120610012000400120960112130a0608041008180e1206100120004001",
    "20960112130a0608061008180e120610012000400120960112130a0608081008180e120610012000400120960112130a",
    "06080a1008180e120610012000400120960112130a06080c1008180e120610012000400120960112130a06080e100818",
    "0e120610012000400120960112130a0608101008180e1206100120004001209601121b0a0608121008180e1206100120",
    "004001120610012001400220960112130a0608141008180e120610012000400120960112110a04100a180e1206100120",
    "00400120960112200a060802100a180e1206100120004001120b08f48a011001280138d71720960112130a060804100a",
    "180e120610012000400120960112130a060806100a180e120610012000400120960112130a060808100a180e12061001",
    "2000400120960112130a06080a100a180e120610012000400120960112130a06080c100a180e12061001200040012096",
    "0112200a06080e100a180e1206100120004001120b08f48a011001280238d71720960112130a060810100a180e120610",
    "0120004001209601121b0a060812100a180e1206100120004001120610012001400220960112130a060814100a180e12",
    "0610012000400120960112110a04100c180e1206100120004001209601121f0a060802100c180e120610012000400112",
    "0a08962d1001200138dd0c20960112130a060804100c180e120610012000400120960112130a060806100c180e120610",
    "012000400120960112130a060808100c180e120610012000400120960112130a06080a100c180e120610012000400120",
    "960112130a06080c100c180e120610012000400120960112130a06080e100c180e120610012000400120960112130a06",
    "0810100c180e1206100120004001209601121b0a060812100c180e120610012000400112061001200140022096011213",
    "0a060814100c180e12061001200040012096010a080817180122020801\n",
    "080d100122020801\n",
    "080910011801225808011001180220022a4e0a205122ebb79f7445cdfcf0abc3d43aa29bef08fbc00b4546916bd3a393",
    "8dcf32bf120608021008180e222208011210343ade02835b9c631d3fffc2f3e125d61801220608021008180e28033864\n",
    "080910011802225808111001180220012a4e0a4c0a205122ebb79f7445cdfcf0abc3d43aa29bef08fbc00b4546916bd3",
    "a3938dcf32bf122065145fe47733e0437bc0c00ac274ddff6f090aee862e70f9954abbf35181235b220608021008180e\n",
    "080910011803225808011002180320022a4e0a205122ebb79f7445cdfcf0abc3d43aa29bef08fbc00b4546916bd3a393",
    "8dcf32bf12060802100a180e222208011210343ade02835b9c631d3fffc2f3e125d6180122060802100a180e28033864\n",
    "080910011804225808111002180320012a4e0a4c0a205122ebb79f7445cdfcf0abc3d43aa29bef08fbc00b4546916bd3",
    "a3938dcf32bf122065145fe47733e0437bc0c00ac274ddff6f090aee862e70f9954abbf35181235b22060802100a180e\n",
    "0808100118052208080110012a020801\n",
);

// Original frames from the dispatch PostgreSQL far MOVE case, through its first result.
const MOVE_FRAMES: &str = concat!(
    "080b1001220708011001189b0f\n",
    "080c100122a00f08011a9b0f0a6808011001180222600a205122ebb79f7445cdfcf0abc3d43aa29bef08fbc00b454691",
    "6bd3a3938dcf32bf120608021002180e1a10343ade02835b9c631d3fffc2f3e125d6222208011210343ade02835b9c63",
    "1d3fffc2f3e125d61801220608021002180e280338640a12080910011801220a0a08080110ef800118010a08080b1001",
    "180122000a860e08111001180122fd0d0a4c0a205122ebb79f7445cdfcf0abc3d43aa29bef08fbc00b4546916bd3a393",
    "8dcf32bf122065145fe47733e0437bc0c00ac274ddff6f090aee862e70f9954abbf35181235b220608021002180e120f",
    "0a02180e120610012000400120960112110a040802180e120610012000400120960112110a040804180e120610012000",
    "400120960112190a040806180e1206100120004001120610012001400220960112110a040808180e1206100120004001",
    "20960112110a04080a180e120610012000400120960112110a04080c180e120610012000400120960112110a04080e18",
    "0e120610012000400120960112110a040810180e120610012000400120960112190a040812180e120610012000400112",
    "0610012001400220960112110a040814180e120610012000400120960112110a041002180e1206100120004001209601",
    "12130a0608021002180e120610012000400120960112130a0608041002180e1206100120004001209601121b0a060806",
    "1002180e1206100120004001120610012001400220960112130a0608081002180e120610012000400120960112130a06",
    "080a1002180e1206100120004001209601121f0a06080c1002180e1206100120004001120a08962d1001200138dd0c20",
    "960112130a06080e1002180e120610012000400120960112130a0608101002180e1206100120004001209601121b0a06",
    "08121002180e1206100120004001120610012001400220960112130a0608141002180e12061001200040012096011211",
    "0a041004180e120610012000400120960112130a0608021004180e120610012000400120960112130a0608041004180e",
    "1206100120004001209601121b0a0608061004180e1206100120004001120610012001400220960112130a0608081004",
    "180e120610012000400120960112130a06080a1004180e120610012000400120960112130a06080c1004180e12061001",
    "2000400120960112130a06080e1004180e120610012000400120960112130a0608101004180e12061001200040012096",
    "01121b0a0608121004180e1206100120004001120610012001400220960112130a0608141004180e1206100120004001",
    "20960112110a041006180e120610012000400120960112130a0608021006180e120610012000400120960112130a0608",
    "041006180e120610012000400120960112130a0608061006180e120610012000400120960112130a0608081006180e12",
    "0610012000400120960112130a06080a1006180e120610012000400120960112130a06080c1006180e12061001200040",
    "0120960112130a06080e1006180e120610012000400120960112130a0608101006180e1206100120004001209601121b",
    "0a0608121006180e1206100120004001120610012001400220960112130a0608141006180e1206100120004001209601",
    "12110a041008180e120610012000400120960112130a0608021008180e120610012000400120960112130a0608041008",
    "180e120610012000400120960112130a0608061008180e120610012000400120960112130a0608081008180e12061001",
    "2000400120960112130a06080a1008180e120610012000400120960112130a06080c1008180e12061001200040012096",
    "0112130a06080e1008180e120610012000400120960112130a0608101008180e1206100120004001209601121b0a0608",
    "121008180e1206100120004001120610012001400220960112130a0608141008180e120610012000400120960112110a",
    "04100a180e120610012000400120960112200a060802100a180e1206100120004001120b08f48a011001280238d71720",
    "960112130a060804100a180e120610012000400120960112130a060806100a180e120610012000400120960112130a06",
    "0808100a180e120610012000400120960112130a06080a100a180e120610012000400120960112130a06080c100a180e",
    "120610012000400120960112200a06080e100a180e1206100120004001120b08f48a011001280338d71720960112130a",
    "060810100a180e1206100120004001209601121b0a060812100a180e1206100120004001120610012001400220960112",
    "130a060814100a180e120610012000400120960112110a04100c180e1206100120004001209601121f0a060802100c18",
    "0e1206100120004001120a08962d1001200138dd0c20960112130a060804100c180e120610012000400120960112130a",
    "060806100c180e120610012000400120960112130a060808100c180e120610012000400120960112130a06080a100c18",
    "0e120610012000400120960112130a06080c100c180e120610012000400120960112130a06080e100c180e1206100120",
    "00400120960112130a060810100c180e1206100120004001209601121b0a060812100c180e1206100120004001120610",
    "012001400220960112130a060814100c180e12061001200040012096010a080817180122020801\n",
    "080d100122020801\n",
    "080910011801225808011001180220022a4e0a205122ebb79f7445cdfcf0abc3d43aa29bef08fbc00b4546916bd3a393",
    "8dcf32bf120608021004180e222208011210343ade02835b9c631d3fffc2f3e125d61801220608021004180e28033864\n",
    "080910011802225808111001180220012a4e0a4c0a205122ebb79f7445cdfcf0abc3d43aa29bef08fbc00b4546916bd3",
    "a3938dcf32bf122065145fe47733e0437bc0c00ac274ddff6f090aee862e70f9954abbf35181235b220608021004180e\n",
    "080910011803225808011002180320022a4e0a205122ebb79f7445cdfcf0abc3d43aa29bef08fbc00b4546916bd3a393",
    "8dcf32bf120608021006180e222208011210343ade02835b9c631d3fffc2f3e125d61801220608021006180e28033864\n",
    "080910011804225808111002180320012a4e0a4c0a205122ebb79f7445cdfcf0abc3d43aa29bef08fbc00b4546916bd3",
    "a3938dcf32bf122065145fe47733e0437bc0c00ac274ddff6f090aee862e70f9954abbf35181235b220608021006180e\n",
    "080910011805225808011003180420022a4e0a205122ebb79f7445cdfcf0abc3d43aa29bef08fbc00b4546916bd3a393",
    "8dcf32bf120608021008180e222208011210343ade02835b9c631d3fffc2f3e125d61801220608021008180e28033864\n",
    "080910011806225808111003180420012a4e0a4c0a205122ebb79f7445cdfcf0abc3d43aa29bef08fbc00b4546916bd3",
    "a3938dcf32bf122065145fe47733e0437bc0c00ac274ddff6f090aee862e70f9954abbf35181235b220608021008180e\n",
    "0808100118072208080110012a020803\n",
);
