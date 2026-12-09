use oteryn_client::play::{MinimapNavigation, PlayView, Pushed};
use oteryn_protocol_oteryn as wire;
use oteryn_renderer::world::{BLACK_CELL, TARGET_CELL};
use oteryn_session::{Admission, Recovery, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;
use wire::target_move::{
    COMMAND_TYPE_TARGET_MOVE_INTENT, TargetMoveIntent, decode_target_move_intent,
};
use wire::world_spatial::ActorPosition;

type Error = Box<dyn std::error::Error + Send + Sync>;

const CAPS: &[u32] = &[4, 6, 11, 13, 15, 18, 31, 64, 605];
const SPAWN: ActorPosition = ActorPosition {
    x: 1,
    y: 1,
    floor: 7,
};
const DESTINATION: ActorPosition = ActorPosition { y: 5, ..SPAWN };
const COMMITTED_STEP: ActorPosition = ActorPosition { y: 2, ..SPAWN };
const DEADLINE: Duration = Duration::from_secs(5);

#[test]
fn recorded_minimap_walk_and_resume_keep_fog_floor_and_marker_coherent() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(replay())
        })?
        .join()
        .unwrap_or_else(|failure| std::panic::resume_unwind(failure))
}

async fn replay() -> Result<(), Error> {
    let (client, mut peer) = tokio::io::duplex(64 << 10);
    let send_join = async {
        let request = read_frame(&mut peer).await?;
        assert_eq!(
            wire::decode_wire_envelope(&request)?.message_type(),
            wire::MessageType::ClientBootstrap
        );
        write_frame(
            &mut peer,
            &wire::encode_server_accepted(&wire::ServerAcceptedValue {
                game_session_id: wire::GameSessionId::decode(&fixture_id(50))?,
                world_id: wire::WorldId::decode(&fixture_id(42))?,
                channel_id: wire::ChannelId::decode(&fixture_id(43))?,
                connection_generation: 1,
                current_server_sequence: 0,
                next_command_id: 1,
                schema_revision: 1,
                selected_capabilities: CAPS,
            })?,
        )
        .await?;
        write_recording(&mut peer, JOIN).await
    };
    let (served, session) = tokio::join!(
        send_join,
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&fixture_id(41))?,
                admission_material: b"minimap-wire-recording",
                client_build_id: "f-uiminimap-wire-replay",
                supported_capabilities: CAPS,
                deadline: DEADLINE,
            }
        )
    );
    served?;
    let mut session = session?;
    assert_eq!(session.world_spatial().actor_position, SPAWN);
    let map = session
        .world_map_snapshot()
        .ok_or("recording must contain the live map")?;
    assert_eq!(map.header.origin, SPAWN);
    let mut view = PlayView::from_join(session.join_snapshot())?;
    view.set_live_map(&map)?;
    assert_floor_and_fog(&view, true)?;

    let peer_walk = async {
        let frame = tokio::time::timeout(DEADLINE, read_frame(&mut peer)).await??;
        let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(command.command_type, COMMAND_TYPE_TARGET_MOVE_INTENT);
        assert_eq!(
            decode_target_move_intent(command.payload).map_err(|error| format!("{error:?}"))?,
            TargetMoveIntent::Walk(DESTINATION),
        );
        write_recording(&mut peer, WALK).await
    };
    let (served, reply) = tokio::join!(peer_walk, session.target_walk(DESTINATION));
    served?;
    let reply = reply?;
    assert_eq!(
        (reply.status, reply.payload.as_slice()),
        (wire::CommandStatus::Accepted, &[8, 1][..])
    );
    assert_eq!(session.world_spatial().actor_position, SPAWN);
    // Apply the recorded authoritative spatial step. The disconnect took
    // place before the map delta for that step was read by the first client.
    tokio::time::timeout(DEADLINE, async {
        while session.world_spatial().actor_position == SPAWN {
            session.service_liveness(Duration::from_millis(10)).await?;
        }
        Ok::<_, oteryn_session::SessionError>(())
    })
    .await??;
    assert_eq!(session.world_spatial().actor_position, COMMITTED_STEP);
    assert_eq!(
        session
            .world_map_snapshot()
            .ok_or("predecessor map")?
            .header
            .origin,
        SPAWN
    );
    view.apply_pushed(&Pushed {
        own: Some(COMMITTED_STEP),
        ..Pushed::default()
    })?;
    assert_eq!(view.minimap_camera(), (1, 2, 7, 1, true));

    let recovered = session.disconnect();
    drop(peer);
    let resumed = replay_resume(recovered).await?;
    assert_eq!(resumed.world_spatial().actor_position, COMMITTED_STEP);
    let map = resumed.world_map_snapshot().ok_or("resumed live map")?;
    assert_eq!(map.header.origin, COMMITTED_STEP);
    view.apply_pushed(&Pushed {
        motion_reset: true,
        map: Some(Box::new(map)),
        own: Some(resumed.world_spatial().actor_position),
        ..Pushed::default()
    })?;
    assert_eq!(view.minimap_camera(), (1, 2, 7, 1, true));
    assert_floor_and_fog(&view, true)?;
    view.navigate_minimap(MinimapNavigation::FloorUp)?;
    assert_eq!(view.minimap_camera(), (1, 2, 6, 1, false));
    assert_floor_and_fog(&view, false)?;
    view.navigate_minimap(MinimapNavigation::Centre)?;
    assert_eq!(view.minimap_camera(), (1, 2, 7, 1, true));
    assert_floor_and_fog(&view, true)?;
    Ok(())
}

async fn replay_resume(
    recovered: oteryn_session::RecoveryState,
) -> Result<Session<DuplexStream>, Error> {
    let (client, mut peer) = tokio::io::duplex(64 << 10);
    let send_resume = async {
        let request = read_frame(&mut peer).await?;
        assert_eq!(
            wire::decode_wire_envelope(&request)?.message_type(),
            wire::MessageType::ClientResume
        );
        let begin = decode_recorded_frame(RESUME[0])?;
        let envelope = wire::decode_wire_envelope(&begin)?;
        let snapshot = wire::decode_snapshot_begin(envelope.payload())?;
        write_frame(
            &mut peer,
            &wire::encode_server_resume_accepted(&wire::ServerResumeAcceptedValue {
                game_session_id: wire::GameSessionId::decode(&fixture_id(50))?,
                connection_generation: 2,
                current_server_sequence: snapshot.target_server_sequence,
                next_command_id: 2,
                schema_revision: 1,
                selected_capabilities: CAPS,
            })?,
        )
        .await?;
        write_recording(&mut peer, RESUME).await
    };
    let (served, session) = tokio::join!(
        send_resume,
        Session::resume(
            client,
            recovered,
            Recovery {
                reconnect_material: b"minimap-wire-resume",
                schema_revision: 1,
                client_build_id: "f-uiminimap-wire-replay",
                deadline: DEADLINE,
                appearance_items: None,
            }
        )
    );
    served?;
    Ok(session?)
}

fn assert_floor_and_fog(view: &PlayView, player_visible: bool) -> Result<(), Error> {
    let scene = view.scene();
    let fog = scene.atlas().uv_rect(BLACK_CELL)?;
    let marker = scene.atlas().uv_rect(TARGET_CELL)?;
    let quads = scene.sprites().instances();
    assert_eq!(
        quads
            .iter()
            .filter(|quad| quad.position == [60., 80.] && quad.size == [4.; 2])
            .map(|quad| quad.uv)
            .collect::<Vec<_>>(),
        [fog],
    );
    assert_eq!(
        quads
            .iter()
            .filter(|quad| quad.position == [56., 44.]
                && quad.size == [12.; 2]
                && quad.uv == marker)
            .count(),
        usize::from(player_visible),
    );
    Ok(())
}

async fn write_recording(peer: &mut DuplexStream, frames: &[&str]) -> Result<(), Error> {
    for frame in frames {
        write_frame(peer, &decode_recorded_frame(frame)?).await?;
    }
    Ok(())
}

fn decode_recorded_frame(frame: &str) -> Result<Vec<u8>, Error> {
    let (pairs, remainder) = frame.as_bytes().as_chunks::<2>();
    assert!(remainder.is_empty(), "capture contains a partial byte");
    pairs
        .iter()
        .map(|pair| Ok(u8::from_str_radix(std::str::from_utf8(pair)?, 16)?))
        .collect()
}

fn fixture_id(seed: u8) -> [u8; 16] {
    [
        seed, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, seed,
    ]
}

// Server envelope bytes from f_uiminimap_resume_recovers_committed_position_and_refuses_the_old_generation
// against PostgreSQL. The fixture supplies synthetic transport admission material and writes
// the frame length prefixes with the production Session transport.
const JOIN: &[&str] = &[
    "080b100122070801100118ab0f",
    concat!(
        "080c100122b00f08011aab0f0a6808011001180222600a205122ebb79f7445cdfcf0abc3d43aa29bef08fbc00b454691",
        "6bd3a3938dcf32bf120608021002180e1a10343ade02835b9c631d3fffc2f3e125d6222208011210343ade02835b9c63",
        "1d3fffc2f3e125d61801220608021002180e280338640a18080310011801221008b90110b901185a205a286430033801",
        "0a0808091001180122000a08080b1001180122000a860e08111001180122fd0d0a4c0a205122ebb79f7445cdfcf0abc3",
        "d43aa29bef08fbc00b4546916bd3a3938dcf32bf122065145fe47733e0437bc0c00ac274ddff6f090aee862e70f9954a",
        "bbf35181235b220608021002180e120f0a02180e120610012000400120960112110a040802180e120610012000400120",
        "960112110a040804180e120610012000400120960112190a040806180e12061001200040011206100120014002209601",
        "12110a040808180e120610012000400120960112110a04080a180e120610012000400120960112110a04080c180e1206",
        "10012000400120960112110a04080e180e120610012000400120960112110a040810180e120610012000400120960112",
        "190a040812180e1206100120004001120610012001400220960112110a040814180e120610012000400120960112110a",
        "041002180e120610012000400120960112130a0608021002180e120610012000400120960112130a0608041002180e12",
        "06100120004001209601121b0a0608061002180e1206100120004001120610012001400220960112130a060808100218",
        "0e120610012000400120960112130a06080a1002180e1206100120004001209601121f0a06080c1002180e1206100120",
        "004001120a08962d1001200138dd0c20960112130a06080e1002180e120610012000400120960112130a060810100218",
        "0e1206100120004001209601121b0a0608121002180e1206100120004001120610012001400220960112130a06081410",
        "02180e120610012000400120960112110a041004180e120610012000400120960112130a0608021004180e1206100120",
        "00400120960112130a0608041004180e1206100120004001209601121b0a0608061004180e1206100120004001120610",
        "012001400220960112130a0608081004180e120610012000400120960112130a06080a1004180e120610012000400120",
        "960112130a06080c1004180e120610012000400120960112130a06080e1004180e120610012000400120960112130a06",
        "08101004180e1206100120004001209601121b0a0608121004180e120610012000400112061001200140022096011213",
        "0a0608141004180e120610012000400120960112110a041006180e120610012000400120960112130a0608021006180e",
        "120610012000400120960112130a0608041006180e120610012000400120960112130a0608061006180e120610012000",
        "400120960112130a0608081006180e120610012000400120960112130a06080a1006180e120610012000400120960112",
        "130a06080c1006180e120610012000400120960112130a06080e1006180e120610012000400120960112130a06081010",
        "06180e1206100120004001209601121b0a0608121006180e1206100120004001120610012001400220960112130a0608",
        "141006180e120610012000400120960112110a041008180e120610012000400120960112130a0608021008180e120610",
        "012000400120960112130a0608041008180e120610012000400120960112130a0608061008180e120610012000400120",
        "960112130a0608081008180e120610012000400120960112130a06080a1008180e120610012000400120960112130a06",
        "080c1008180e120610012000400120960112130a06080e1008180e120610012000400120960112130a0608101008180e",
        "1206100120004001209601121b0a0608121008180e1206100120004001120610012001400220960112130a0608141008",
        "180e120610012000400120960112110a04100a180e120610012000400120960112200a060802100a180e120610012000",
        "4001120b08f48a011001280138d71720960112130a060804100a180e120610012000400120960112130a060806100a18",
        "0e120610012000400120960112130a060808100a180e120610012000400120960112130a06080a100a180e1206100120",
        "00400120960112130a06080c100a180e120610012000400120960112200a06080e100a180e1206100120004001120b08",
        "f48a011001280238d71720960112130a060810100a180e1206100120004001209601121b0a060812100a180e12061001",
        "20004001120610012001400220960112130a060814100a180e120610012000400120960112110a04100c180e12061001",
        "20004001209601121f0a060802100c180e1206100120004001120a08962d1001200138dd0c20960112130a060804100c",
        "180e120610012000400120960112130a060806100c180e120610012000400120960112130a060808100c180e12061001",
        "2000400120960112130a06080a100c180e120610012000400120960112130a06080c100c180e12061001200040012096",
        "0112130a06080e100c180e120610012000400120960112130a060810100c180e1206100120004001209601121b0a0608",
        "12100c180e1206100120004001120610012001400220960112130a060814100c180e12061001200040012096010a0808",
        "17180122020801",
    ),
    "080d100122020801",
];
const WALK: &[&str] = &[
    "0808100118012208080110012a020801",
    concat!(
        "080910011802225808011001180220022a4e0a205122ebb79f7445cdfcf0abc3d43aa29bef08fbc00b4546916bd3a393",
        "8dcf32bf120608021004180e222208011210343ade02835b9c631d3fffc2f3e125d61801220608021004180e28033864",
    ),
];
const RESUME: &[&str] = &[
    "080b100222090801100118ab0f2003",
    concat!(
        "080c100222b00f08011aab0f0a6808011002180222600a205122ebb79f7445cdfcf0abc3d43aa29bef08fbc00b454691",
        "6bd3a3938dcf32bf120608021004180e1a10343ade02835b9c631d3fffc2f3e125d6222208011210343ade02835b9c63",
        "1d3fffc2f3e125d61801220608021004180e280338640a18080310011801221008b90110b901185a205a286430033801",
        "0a0808091002180122000a08080b1002180122000a860e08111003180122fd0d0a4c0a205122ebb79f7445cdfcf0abc3",
        "d43aa29bef08fbc00b4546916bd3a3938dcf32bf122065145fe47733e0437bc0c00ac274ddff6f090aee862e70f9954a",
        "bbf35181235b220608021004180e120f0a02180e120610012000400120960112110a040802180e120610012000400120",
        "960112110a040804180e120610012000400120960112190a040806180e12061001200040011206100120014002209601",
        "12110a040808180e120610012000400120960112110a04080a180e120610012000400120960112110a04080c180e1206",
        "10012000400120960112110a04080e180e120610012000400120960112110a040810180e120610012000400120960112",
        "190a040812180e1206100120004001120610012001400220960112110a040814180e120610012000400120960112110a",
        "041002180e120610012000400120960112130a0608021002180e120610012000400120960112130a0608041002180e12",
        "06100120004001209601121b0a0608061002180e1206100120004001120610012001400220960112130a060808100218",
        "0e120610012000400120960112130a06080a1002180e1206100120004001209601121f0a06080c1002180e1206100120",
        "004001120a08962d1001200138dd0c20960112130a06080e1002180e120610012000400120960112130a060810100218",
        "0e1206100120004001209601121b0a0608121002180e1206100120004001120610012001400220960112130a06081410",
        "02180e120610012000400120960112110a041004180e120610012000400120960112130a0608021004180e1206100120",
        "00400120960112130a0608041004180e1206100120004001209601121b0a0608061004180e1206100120004001120610",
        "012001400220960112130a0608081004180e120610012000400120960112130a06080a1004180e120610012000400120",
        "960112130a06080c1004180e120610012000400120960112130a06080e1004180e120610012000400120960112130a06",
        "08101004180e1206100120004001209601121b0a0608121004180e120610012000400112061001200140022096011213",
        "0a0608141004180e120610012000400120960112110a041006180e120610012000400120960112130a0608021006180e",
        "120610012000400120960112130a0608041006180e120610012000400120960112130a0608061006180e120610012000",
        "400120960112130a0608081006180e120610012000400120960112130a06080a1006180e120610012000400120960112",
        "130a06080c1006180e120610012000400120960112130a06080e1006180e120610012000400120960112130a06081010",
        "06180e1206100120004001209601121b0a0608121006180e1206100120004001120610012001400220960112130a0608",
        "141006180e120610012000400120960112110a041008180e120610012000400120960112130a0608021008180e120610",
        "012000400120960112130a0608041008180e120610012000400120960112130a0608061008180e120610012000400120",
        "960112130a0608081008180e120610012000400120960112130a06080a1008180e120610012000400120960112130a06",
        "080c1008180e120610012000400120960112130a06080e1008180e120610012000400120960112130a0608101008180e",
        "1206100120004001209601121b0a0608121008180e1206100120004001120610012001400220960112130a0608141008",
        "180e120610012000400120960112110a04100a180e120610012000400120960112200a060802100a180e120610012000",
        "4001120b08f48a011001280338d71720960112130a060804100a180e120610012000400120960112130a060806100a18",
        "0e120610012000400120960112130a060808100a180e120610012000400120960112130a06080a100a180e1206100120",
        "00400120960112130a06080c100a180e120610012000400120960112200a06080e100a180e1206100120004001120b08",
        "f48a011001280438d71720960112130a060810100a180e1206100120004001209601121b0a060812100a180e12061001",
        "20004001120610012001400220960112130a060814100a180e120610012000400120960112110a04100c180e12061001",
        "20004001209601121f0a060802100c180e1206100120004001120a08962d1001200138dd0c20960112130a060804100c",
        "180e120610012000400120960112130a060806100c180e120610012000400120960112130a060808100c180e12061001",
        "2000400120960112130a06080a100c180e120610012000400120960112130a06080c100c180e12061001200040012096",
        "0112130a06080e100c180e120610012000400120960112130a060810100c180e1206100120004001209601121b0a0608",
        "12100c180e1206100120004001120610012001400220960112130a060814100c180e12061001200040012096010a0808",
        "17180122020801",
    ),
    "080d100222020801",
];
