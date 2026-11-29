//! W15d client replay: the quest journal lists captured before and after the guidance shrine use
//! enter the native quest reducer (`QuestState::from_snapshot` / `QuestState::apply`). The
//! shrine callback is one-way, so a refused use leaves the projection and revision unchanged and
//! a committed use changes the list; a stale or malformed list delta is refused without change.
use super::*;

type BoxError = Box<dyn std::error::Error>;

struct Capture {
    snapshot: Vec<u8>,
    before: Vec<u8>,
    after: Vec<u8>,
    expected: String,
}

fn capture() -> Result<Capture, BoxError> {
    let root =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("missing live W15d capture directory")?;
    let root = std::path::Path::new(&root);
    Ok(Capture {
        snapshot: std::fs::read(root.join("w15d-snapshot.bin"))?,
        before: std::fs::read(root.join("w15d-before.bin"))?,
        after: std::fs::read(root.join("w15d-after.bin"))?,
        expected: std::fs::read_to_string(root.join("w15d-expected.txt"))?,
    })
}

fn value<'a>(expected: &'a str, key: &str) -> Result<&'a str, BoxError> {
    expected
        .lines()
        .find_map(|line| {
            line.strip_prefix(key)
                .and_then(|rest| rest.strip_prefix('='))
        })
        .ok_or_else(|| format!("w15d expected lacks {key}").into())
}

fn number(expected: &str, key: &str) -> Result<u64, BoxError> {
    Ok(value(expected, key)?.parse()?)
}

fn visible(state: &QuestState) -> String {
    if let Some(QuestLogView::Line(line)) = &state.log.view {
        let done = line
            .missions
            .iter()
            .any(|mission| mission.name == "Shrine of Guidance" && mission.done);
        return format!("{}:{}", line.quest_index, u8::from(done));
    }
    String::new()
}

fn delta(expected: &str, stage: &str, payload: &[u8]) -> Result<AppliedDelta<QuestLog>, BoxError> {
    Ok(AppliedDelta {
        server_sequence: number(expected, &format!("{stage}_sequence"))?,
        base_revision: number(expected, &format!("{stage}_base"))?,
        new_revision: number(expected, &format!("{stage}_new"))?,
        value: decode_quest_log(payload).map_err(|error| format!("{stage}: {error:?}"))?,
    })
}

#[test]
#[ignore = "requires the live W15d node-boot capture"]
fn e2e_w15d_shrine_use_quest_list_replays_into_the_quest_reducer() -> Result<(), BoxError> {
    let capture = capture()?;
    let expected = capture.expected.as_str();
    let session = value(expected, "session")?;
    assert_eq!(std::env::var("W15D_LIVE_SESSION")?, session);
    assert!(number(expected, "use_command")? > 0);
    let before_sequence = number(expected, "before_sequence")?;
    let use_sequence = number(expected, "use_sequence")?;
    let after_sequence = number(expected, "after_sequence")?;
    assert!(before_sequence < use_sequence && use_sequence < after_sequence);
    let snapshot = GatedSnapshot {
        domain_id: STATE_DOMAIN_QUEST_LOG,
        snapshot_type: SNAPSHOT_TYPE_QUEST_LOG_V1,
        revision: number(expected, "snapshot_revision")?,
        payload: capture.snapshot.clone(),
    };
    let mut state = QuestState::from_snapshot(&[CAPABILITY_QUEST_LOG_V1], Some(&snapshot))
        .map_err(|error| format!("{error:?}"))?;
    state
        .apply(&delta(expected, "before", &capture.before)?)
        .map_err(|error| format!("{error:?}"))?;
    assert!(visible(&state).ends_with(":0"));
    assert_eq!(visible(&state), value(expected, "list_before")?);
    let before = state.clone();

    state
        .apply(&delta(expected, "after", &capture.after)?)
        .map_err(|error| format!("{error:?}"))?;
    assert!(visible(&state).ends_with(":1"));
    assert_eq!(visible(&state), value(expected, "list_after")?);
    assert_eq!(state.revision, Some(number(expected, "after_new")?));
    assert_eq!(value(expected, "use")?, "Committed");
    assert_ne!(visible(&state), visible(&before));

    let kept = state.clone();
    assert_eq!(
        state.apply(&delta(expected, "after", &capture.after)?),
        Err(QuestRefusal::RevisionMismatch)
    );
    assert_eq!(state, kept);
    Ok(())
}
