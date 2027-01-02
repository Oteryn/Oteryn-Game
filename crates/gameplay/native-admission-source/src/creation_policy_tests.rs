use super::*;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

const SOURCE: &str = "oteryn:character-authority:primary";
const WORLD: &str = "01934f10-7c02-7001-805b-3b1122334401";

fn policy(vocation_at_creation: &'static str, policy_revision: u64) -> Policy {
    Policy {
        world_id: WORLD.into(),
        vocation_at_creation,
        policy_revision,
    }
}

fn answer(result: &str, revision: &str) -> Vec<u8> {
    format!(
        r#"{{"contract_version":1,"result":"{result}","world_id":"{WORLD}","policy_revision":"{revision}"}}"#
    )
    .into_bytes()
}

#[test]
fn the_request_is_the_contract_example() {
    assert_eq!(
        encode(SOURCE, &policy("FORBIDDEN", 2), 1_790_000_000).unwrap(),
        r#"{"contract_version":1,"operation":"PublishWorldCreationPolicyV1","source_authority":"oteryn:character-authority:primary","world_id":"01934f10-7c02-7001-805b-3b1122334401","vocation_at_creation":"FORBIDDEN","policy_revision":"2","observed_at":"1790000000"}"#
    );
    assert!(encode(SOURCE, &policy("OPTIONAL", 2), 1_790_000_000).is_err());
    assert!(encode(SOURCE, &policy("FORBIDDEN", 0), 1_790_000_000).is_err());
}

#[test]
fn only_an_exact_answer_accepts_or_raises() {
    let sent = policy("FORBIDDEN", 2);
    let judge = |status, raw: &[u8]| outcome(&sent, status, raw);
    let invalid = Outcome::Failed(Failure::InvalidResponse);
    assert_eq!(judge(200, &answer("accepted", "2")), Outcome::Accepted);
    assert_eq!(judge(200, &answer("accepted", "3")), invalid);
    assert_eq!(judge(200, &answer("conflict", "2")), invalid);
    assert_eq!(judge(409, &answer("conflict", "7")), Outcome::Held(7));
    assert_eq!(judge(409, &answer("conflict", "2")), Outcome::Held(2));
    assert_eq!(judge(409, &answer("conflict", "1")), invalid);
    assert_eq!(judge(409, &answer("conflict", "07")), invalid);
    assert_eq!(judge(409, b""), invalid);
    assert_eq!(judge(404, b""), Outcome::Failed(Failure::NotFound));
    assert_eq!(judge(404, b"<html>"), invalid);
    assert_eq!(judge(503, b""), Outcome::Failed(Failure::Unavailable));
}

#[derive(Clone, Default)]
struct Clock(Arc<Mutex<Vec<Duration>>>);

impl ReportClock for Clock {
    fn elapsed(&self) -> Duration {
        Duration::ZERO
    }
    fn unix_now(&self) -> i64 {
        1_790_000_000
    }
    fn sleep(&self, duration: Duration) -> impl Future<Output = ()> + Send {
        self.0.lock().unwrap().push(duration);
        std::future::ready(())
    }
}

type Answers = VecDeque<Result<(u16, Vec<u8>), Failure>>;

/// Answers from the script, then never again.
struct Peer {
    script: Answers,
    sent: Arc<Mutex<Vec<String>>>,
}

impl PolicyPeer for Peer {
    fn publish(
        &mut self,
        body: &str,
    ) -> impl Future<Output = Result<(u16, Vec<u8>), Failure>> + Send {
        let next = self.script.pop_front();
        if next.is_some() {
            self.sent.lock().unwrap().push(body.into());
        }
        async move {
            match next {
                Some(answer) => answer,
                None => std::future::pending().await,
            }
        }
    }
}

struct Store {
    reads: VecDeque<Policy>,
    held: Policy,
    raised: Arc<Mutex<Vec<u64>>>,
}

impl Policies for Store {
    fn current(&mut self) -> impl Future<Output = Option<Vec<Policy>>> + Send {
        if let Some(next) = self.reads.pop_front() {
            self.held = next;
        }
        std::future::ready(Some(vec![self.held.clone()]))
    }
    fn raise(&mut self, _world_id: &str, held: u64) -> impl Future<Output = bool> + Send {
        self.raised.lock().unwrap().push(held);
        self.held.policy_revision = held + 1;
        std::future::ready(true)
    }
}

/// Run until the script is used up; the requests, the raises and the waits.
fn run(script: Answers, reads: Vec<Policy>) -> (Vec<String>, Vec<u64>, Vec<Duration>) {
    let (sent, raised, clock) = (Arc::default(), Arc::default(), Clock::default());
    let publisher = run_publications(
        clock.clone(),
        Peer {
            script,
            sent: Arc::clone(&sent),
        },
        Store {
            held: reads[0].clone(),
            reads: reads.into(),
            raised: Arc::clone(&raised),
        },
        SOURCE,
        |_| {},
    );
    let mut publisher = std::pin::pin!(publisher);
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    assert!(publisher.as_mut().poll(&mut context).is_pending());
    let sent = sent.lock().unwrap().clone();
    let raised = raised.lock().unwrap().clone();
    let waits = clock.0.lock().unwrap().clone();
    (sent, raised, waits)
}

#[test]
fn a_restored_game_raises_past_platform_and_publishes_again() {
    let (sent, raised, waits) = run(
        [
            Ok((409, answer("conflict", "7"))),
            Ok((200, answer("accepted", "8"))),
        ]
        .into(),
        vec![policy("REQUIRED", 2)],
    );
    assert_eq!(raised, [7]);
    assert!(sent[1].contains(r#""vocation_at_creation":"REQUIRED","policy_revision":"8""#));
    assert_eq!(waits, [POLL, REPEAT]);
}

#[test]
fn a_change_by_another_node_is_not_raised() {
    let (sent, raised, _) = run(
        [
            Ok((409, answer("conflict", "3"))),
            Ok((200, answer("accepted", "3"))),
        ]
        .into(),
        vec![policy("REQUIRED", 2), policy("FORBIDDEN", 3)],
    );
    assert!(raised.is_empty());
    assert!(sent[1].contains(r#""vocation_at_creation":"FORBIDDEN","policy_revision":"3""#));
}

#[test]
fn an_unanswered_policy_backs_off_to_the_bound() {
    let mut script: Answers = std::iter::repeat_n(Err(Failure::Unavailable), 6).collect();
    script.push_back(Ok((200, answer("accepted", "1"))));
    let (_, raised, waits) = run(script, vec![policy("REQUIRED", 1)]);
    assert!(raised.is_empty());
    assert_eq!(waits, [1, 2, 4, 8, 10, 10, 60].map(Duration::from_secs));
}
