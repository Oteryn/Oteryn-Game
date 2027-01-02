use oteryn_client::play::{play_channel, run_session};
use oteryn_client_ui::cyclopedia_tracker::tracker_rows;
use oteryn_session::test_support::wire::{
    DomainSnapshot,
    cyclopedia_tracker::{
        CAPABILITY_CYCLOPEDIA_TRACKER_V1, SNAPSHOT_TYPE_CYCLOPEDIA_TRACKER_V1,
        STATE_DOMAIN_CYCLOPEDIA_TRACKER, TrackerEntry, TrackerSnapshot, encode_domain_snapshot,
    },
};
use oteryn_session::write_frame;

#[path = "../../../crates/client-play/src/features/0086-house-transfer/tests/refusal_peer.rs"]
mod refusal_peer;

type TestResult = Result<(), Box<dyn std::error::Error + Send + Sync>>;

const BOSS: &str = "oteryn:creature.ferumbras";

// Recorded with encode_state_delta for connection 1, sequence 1 and domain 98 revision 1 -> 2.
// The single Bosstiary entry crosses Nemesis mastery from four kills to five.
const MASTERY_DELTA: &[u8] =
    b"\x08\x09\x10\x01\x18\x01\x22\x38\x08\x62\x10\x01\x18\x02\x20\x01\x2a\x2e\x01\x00\x01\x19\
oteryn:creature.ferumbras\
\x00\x00\x00\x05\x00\x00\x00\x01\x00\x00\x00\x03\x00\x00\x00\x05\x01";

#[test]
fn boss_mastery_delta_updates_the_tracker_and_preserves_bestiary() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async { tokio::time::timeout(refusal_peer::DEADLINE, scenario()).await? })
        })?
        .join()
        .map_err(|_| "tracker scenario panicked")?
}

async fn scenario() -> TestResult {
    let rat = TrackerEntry {
        creature_key: "oteryn:creature.rat".into(),
        kill_count: 10,
        thresholds: [10, 100, 250],
        completed: false,
    };
    let boss = TrackerEntry {
        creature_key: BOSS.into(),
        kill_count: 4,
        thresholds: [1, 3, 5],
        completed: false,
    };
    let join = encode_domain_snapshot(
        &TrackerSnapshot {
            boss: false,
            entries: vec![rat.clone()],
        },
        &TrackerSnapshot {
            boss: true,
            entries: vec![boss.clone()],
        },
    )
    .ok_or("tracker join snapshot")?;
    let (session, mut peer) = refusal_peer::admit(
        &[CAPABILITY_CYCLOPEDIA_TRACKER_V1],
        &[DomainSnapshot {
            domain_id: STATE_DOMAIN_CYCLOPEDIA_TRACKER,
            revision: 1,
            snapshot_type: SNAPSHOT_TYPE_CYCLOPEDIA_TRACKER_V1,
            payload: &join,
        }],
    )
    .await?;
    let (link, commands, outbox) = play_channel();
    tokio::select! {
        () = run_session(session, commands, outbox) => Err("play session ended before publishing mastery".into()),
        result = async {
            loop {
                let panel = link.cyclopedia_tracker_panel();
                if panel.bosstiary_snapshot.is_some() {
                    assert_eq!(tracker_rows(&panel, true), [&boss]);
                    assert_eq!(tracker_rows(&panel, false), [&rat]);
                    break;
                }
                tokio::task::yield_now().await;
            }
            write_frame(&mut peer, MASTERY_DELTA).await?;
            loop {
                let panel = link.cyclopedia_tracker_panel();
                let rows = tracker_rows(&panel, true);
                if rows != [&boss] {
                    assert_eq!(rows, [&TrackerEntry { kill_count: 5, completed: true, ..boss }]);
                    assert_eq!(tracker_rows(&panel, false), [&rat]);
                    return Ok(());
                }
                tokio::task::yield_now().await;
            }
        } => result,
    }
}
