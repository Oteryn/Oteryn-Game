//! World login and in-game daily boost frames on either side of server save.
use oteryn_client::play::{PlayLink, play_channel, run_session};
#[macro_use]
extern crate oteryn_client_ui;

use oteryn_client_ui::daily_boost::Intent;
use oteryn_platform_client::native_login::GameEndpoint;
use oteryn_session::{Admission, CharacterId, Session, read_frame, write_frame};
use rustls::pki_types::PrivatePkcs8KeyDer;
use std::{sync::Arc, time::Duration};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

#[path = "../../../crates/client-play/src/native_entry/world_info.rs"]
mod world_info;

type Error = Box<dyn std::error::Error + Send + Sync>;
const DEADLINE: Duration = Duration::from_secs(5);
const WORLD: &str = "01934f10-7c00-7002-805b-3b1122334402";
const WORLD_BYTES: [u8; 16] = [
    1, 147, 79, 16, 124, 0, 112, 2, 128, 91, 59, 17, 34, 51, 68, 2,
];
const LOGIN_REQUEST: &[u8] = &[
    8, 7, 34, 23, 8, 1, 16, 182, 49, 34, 16, 1, 147, 79, 16, 124, 0, 112, 2, 128, 91, 59, 17, 34,
    51, 68, 2,
];

struct Recording {
    epoch: u64,
    creature: &'static str,
    boss: &'static str,
    notice: &'static str,
    // Ends with field 16, the GameSession id from the recorded ServerAccepted field 1.
    query: &'static [u8],
    result: &'static [u8],
    login_header: &'static [u8],
    login_json: &'static [u8],
}

const RECORDINGS: [Recording; 2] = [
    Recording {
        epoch: 42,
        creature: "rat",
        boss: "ferumbras",
        notice: "Players online: 1 · Boosted creature: Rat · Boosted boss: Ferumbras",
        query: &[8, 7, 16, 1, 34, 26, 8, 7, 16, 177, 1, 34, 0, 130, 1, 16, 1, 147, 79, 16, 124, 0, 112, 1, 128, 91, 59, 17, 34, 51, 68, 1],
        result: &[8, 8, 16, 1, 24, 41, 34, 28, 8, 7, 16, 1, 42, 22, 0, 0, 0, 0, 0, 0, 0, 42, 3, 114, 97, 116, 9, 102, 101, 114, 117, 109, 98, 114, 97, 115],
        login_header: &[8, 8, 34, 215, 2, 8, 1, 16, 1, 42, 208, 2],
        login_json: br#"{"world_id":[1,147,79,16,124,0,112,2,128,91,59,17,34,51,68,2],"info":{"players_online":1,"boost":{"reset_epoch":42,"effective_from":1000,"effective_until":86401000,"creature":{"key":"rat","name":"Rat","artwork":{"kind":"outfit","look_type":21}},"boss":{"key":"ferumbras","name":"Ferumbras","artwork":{"kind":"outfit","look_type":22}}}}}"#,
    },
    Recording {
        epoch: 43,
        creature: "dragon",
        boss: "ghazbaran",
        notice: "Players online: 1 · Boosted creature: Dragon · Boosted boss: Ghazbaran",
        query: &[8, 7, 16, 1, 34, 26, 8, 8, 16, 177, 1, 34, 0, 130, 1, 16, 1, 147, 79, 16, 124, 0, 112, 1, 128, 91, 59, 17, 34, 51, 68, 1],
        result: &[8, 8, 16, 1, 24, 42, 34, 31, 8, 8, 16, 1, 42, 25, 0, 0, 0, 0, 0, 0, 0, 43, 6, 100, 114, 97, 103, 111, 110, 9, 103, 104, 97, 122, 98, 97, 114, 97, 110],
        login_header: &[8, 8, 34, 226, 2, 8, 1, 16, 1, 42, 219, 2],
        login_json: br#"{"world_id":[1,147,79,16,124,0,112,2,128,91,59,17,34,51,68,2],"info":{"players_online":1,"boost":{"reset_epoch":43,"effective_from":86401000,"effective_until":172801000,"creature":{"key":"dragon","name":"Dragon","artwork":{"kind":"outfit","look_type":21}},"boss":{"key":"ghazbaran","name":"Ghazbaran","artwork":{"kind":"outfit","look_type":22}}}}}"#,
    },
];

#[test]
fn f_w13_recorded_login_and_ingame_refresh_agree_across_reset() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Error> {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async { tokio::time::timeout(DEADLINE, exercise()).await? })
        })?
        .join()
        .map_err(|_| "daily boost recording thread panicked")?
}

async fn exercise() -> Result<(), Error> {
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    let root = cert.cert.der().clone();
    let mut tls = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_protocol_versions(&[&rustls::version::TLS13])?
    .with_no_client_auth()
    .with_single_cert(
        vec![root.clone()],
        PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der()).into(),
    )?;
    tls.alpn_protocols = vec![b"oteryn-game/1".to_vec()];
    let acceptor = TlsAcceptor::from(Arc::new(tls));
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let endpoint = GameEndpoint {
        host: "127.0.0.1".into(),
        port: listener.local_addr()?.port(),
        tls_server_name: "localhost".into(),
    };

    let (client, mut peer) = tokio::io::duplex(4096);
    let player_peer = tokio::spawn(async move {
        let _bootstrap = read_frame(&mut peer).await?;
        send_startup(&mut peer).await?;
        for recording in &RECORDINGS {
            assert_eq!(read_frame(&mut peer).await?, recording.query);
            write_frame(&mut peer, recording.result).await?;
        }
        // Keep the real Session connected until the test has checked the second result.
        let mut byte = [0];
        assert_eq!(
            tokio::io::AsyncReadExt::read(&mut peer, &mut byte).await?,
            0
        );
        Ok::<(), Error>(())
    });
    let session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: CharacterId::decode(&[
                1, 147, 79, 16, 124, 0, 112, 4, 128, 91, 59, 17, 34, 51, 68, 4,
            ])?,
            admission_material: b"daily-boost-recording",
            client_build_id: "daily-boost-test",
            supported_capabilities: &[151],
            deadline: DEADLINE,
        },
    )
    .await?;
    let (link, commands, outbox) = play_channel();
    let playing = tokio::spawn(run_session(session, commands, outbox));
    while !link.daily_boost_panel().selected {
        tokio::task::yield_now().await;
    }

    for recording in &RECORDINGS {
        let login_frame = [recording.login_header, recording.login_json].concat();
        let probe_peer = async {
            let (tcp, _) = listener.accept().await?;
            let mut stream = acceptor.accept(tcp).await?;
            assert_eq!(read_frame(&mut stream).await?, LOGIN_REQUEST);
            write_frame(&mut stream, &login_frame).await?;
            Ok::<(), Error>(())
        };
        let (notice, served) = tokio::join!(world_info::probe(WORLD, &endpoint, &root), probe_peer);
        served?;
        assert_eq!(notice, recording.notice);
        let login = oteryn_session::daily_boost::login::decode_reply(&login_frame)
            .ok_or("recorded World reply")?;
        assert_eq!(login.world_id, WORLD_BYTES);
        let boost = login
            .info
            .and_then(|info| info.boost)
            .ok_or("login boost")?;
        assert_eq!(
            (
                boost.reset_epoch,
                boost.creature.key.as_str(),
                boost.boss.key.as_str()
            ),
            (recording.epoch, recording.creature, recording.boss)
        );
        assert_play_refresh(&link, recording).await?;
    }
    drop(link);
    playing.await?;
    player_peer.await??;
    Ok(())
}

async fn send_startup(peer: &mut tokio::io::DuplexStream) -> Result<(), Error> {
    // Reuse the quest-log recording's normal snapshot and framing. Swap the
    // selected capability in ServerAccepted, and omit the quest-log domain.
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../crates/client-play/src/features/0016-quest-log/tests/wire-recorded.json"
    ))?;
    let startup: Vec<Vec<u8>> = serde_json::from_value(fixture["startup"].clone())?;
    let [mut accepted, mut begin, mut chunk, commit]: [Vec<u8>; 4] = startup
        .try_into()
        .map_err(|_| "recorded startup frame count")?;
    assert_eq!(accepted.pop(), Some(16));
    accepted.extend([151, 1]);
    accepted[3] += 1;
    assert_eq!(
        chunk.split_off(chunk.len() - 8),
        [10, 6, 8, 16, 24, 1, 34, 0]
    );
    chunk[5] -= 8;
    chunk[9] -= 8;
    begin[11] -= 8;
    for frame in [accepted, begin, chunk, commit] {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn assert_play_refresh(link: &PlayLink, recording: &Recording) -> Result<(), Error> {
    link.daily_boost_request(Intent {
        command: 177,
        payload: Vec::new(),
    });
    assert!(link.daily_boost_panel().pending);
    while link.daily_boost_panel().pending {
        tokio::task::yield_now().await;
    }
    let observed = link.daily_boost_panel().boost.ok_or("in-game boost")?;
    assert_eq!(
        (
            observed.reset_epoch,
            observed.creature_key.as_str(),
            observed.boss_key.as_str()
        ),
        (recording.epoch, recording.creature, recording.boss)
    );
    Ok(())
}
