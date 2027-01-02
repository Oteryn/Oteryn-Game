use super::*;
use crate::durability::platform_streams::enforcement_transport::Publication;
use crate::durability::platform_streams::ip_ban_wire::{
    SourceAddress, StreamPosition, encode_result,
};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn fixture(name: &str) -> TestResult<Vec<u8>> {
    Ok(std::fs::read(format!(
        "{}/../../../docs/contracts/fixtures/game-ip-ban-wire-v2/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    ))?)
}

#[test]
fn fixtures_round_trip_byte_exact() -> TestResult {
    for name in [
        "command-apply",
        "command-apply-ipv6",
        "command-expire",
        "command-revoke",
    ] {
        let raw = fixture(name)?;
        let command = IpBanCommand::parse(&raw).ok_or(name)?;
        assert_eq!(command.encode().ok_or(name)?, raw, "{name}");
    }
    for (command, name) in [
        ("command-apply", "result-applied"),
        ("command-revoke", "result-revoked"),
        ("command-expire", "result-pending-expiry"),
    ] {
        let raw = fixture(name)?;
        let result = parse_result(&raw).ok_or(name)?;
        assert_eq!(encode_result(&result).ok_or(name)?, raw, "{name}");
        assert_eq!(result.command_digest, digest(&fixture(command)?));
    }
    // The two page parsers accept only bytes equal to their own encoding.
    let page = IpBanPage::parse(&fixture("stream-page")?).ok_or("page")?;
    assert_eq!((page.items.len(), page.checkpoint.through_position), (3, 3));
    assert!(IpBanPage::parse(&fixture("stream-empty")?).is_some());
    let page = IpBanReconcilePage::parse(&fixture("reconcile-page")?).ok_or("reconcile")?;
    assert_eq!(
        page.items[0].result_digest.as_deref(),
        Some(digest(&fixture("result-applied")?).as_str())
    );
    assert_eq!(
        stream_request(Some("v2:1:3".into())),
        Some(fixture("stream-request")?)
    );
    assert_eq!(reconcile_request(None), Some(fixture("reconcile-request")?));
    assert_eq!(
        read_request("019a0000-0000-7000-8000-000000000701"),
        Some(fixture("read-request")?)
    );
    assert!(acknowledged(&fixture("result-ack")?));
    assert!(!acknowledged(
        br#"{"schema":"oteryn.enforcement_result_ack.v1","result":"accepted"}"#
    ));
    Ok(())
}

#[test]
fn only_the_canonical_literal_is_an_address() {
    for literal in ["198.51.100.7", "2001:db8::7", "2001:db8:0:1::", "::1"] {
        assert_eq!(
            SourceAddress::parse(literal).map(SourceAddress::literal),
            Some(literal.to_owned())
        );
    }
    for literal in [
        "",
        " 198.51.100.7",
        "198.51.100.07",
        "198.51.100.0/24",
        "198.51.100.7:7172",
        "::ffff:198.51.100.7",
        "[2001:db8::7]",
        "2001:DB8::7",
        "2001:db8:0:0::7",
        "2001:db8::0007",
        "fe80::1%eth0",
        "198.51.100.7,198.51.100.8",
    ] {
        assert!(SourceAddress::parse(literal).is_none(), "{literal}");
    }
}

#[test]
fn the_v2_wire_refuses_v1_values_and_effects_admission_cannot_have() -> TestResult {
    let command = String::from_utf8(fixture("command-apply")?)?;
    for (from, to) in [
        ("\"command_version\":2", "\"command_version\":1"),
        ("\"IP_BAN\"", "\"MUTE\""),
        ("198.51.100.7", "198.51.100.007"),
        ("\"reason_code\":7", "\"reason_code\":7,\"note\":1"),
        (
            "\"prior_decision_revision\":null",
            "\"prior_decision_revision\":1",
        ),
    ] {
        let bad = command.replace(from, to);
        assert_ne!(bad, command);
        assert!(IpBanCommand::parse(bad.as_bytes()).is_none(), "{to}");
    }
    let result = String::from_utf8(fixture("result-applied")?)?;
    for (from, to) in [
        ("result.v2", "result.v1"),
        ("ON_NEXT_ADMISSION", "ONLINE_APPLIED"),
        ("ON_NEXT_ADMISSION", "NONE"),
        ("oteryn.enforcement.ip-ban.v2", "enforcement.1"),
    ] {
        assert!(
            parse_result(result.replace(from, to).as_bytes()).is_none(),
            "{to}"
        );
    }
    let page = String::from_utf8(fixture("stream-page")?)?;
    for (from, to) in [
        ("\"v2:1:3\"", "\"v1:3\""),
        ("\"v2:1:3\"", "\"v2:1:03\""),
        ("\"v2:1:3\"", "\"v2:2:3\""),
        ("\"v2:1:3\"", "\"v2:1:4\""),
        ("\"v2:1:3\"", "null"),
        (",\"complete_through_ms\":1700000901000", ""),
    ] {
        let bad = page.replace(from, to);
        assert_ne!(bad, page);
        assert!(IpBanPage::parse(bad.as_bytes()).is_none(), "{to}");
    }
    Ok(())
}

#[test]
fn the_switch_is_off_by_default_and_needs_its_own_identities() {
    assert!(matches!(clients(|_| None), Ok(None)));
    assert!(matches!(
        clients(|key| (key == ENABLED_VAR).then(|| "yes".into())),
        Err(ClientConfigError::Invalid(ENABLED_VAR))
    ));
    assert!(matches!(
        clients(|key| (key == ENABLED_VAR).then(|| "true".into())),
        Err(ClientConfigError::Invalid(READER_IDENTITY_VAR))
    ));
}

#[test]
fn an_identity_of_another_enabled_client_is_refused() -> TestResult {
    use crate::platform_streams::enforcement::transport as v1;
    let files = crate::platform_streams::tests::IdentityFiles::new()?;
    let mut paths = Vec::new();
    for body in ["YQ==", "Yg==", "Yw=="] {
        let pem = format!("-----BEGIN CERTIFICATE-----\n{body}\n-----END CERTIFICATE-----\n");
        paths.push(
            files
                .write(&format!("{}.pem", paths.len()), &pem)?
                .into_os_string(),
        );
    }
    let values = HashMap::from([
        (ENABLED_VAR, OsString::from("true")),
        (READER_IDENTITY_VAR, paths[0].clone()),
        (RESULTS_IDENTITY_VAR, paths[1].clone()),
        (
            crate::platform_streams::enforcement::ENABLED_VAR,
            OsString::from("true"),
        ),
        (v1::READER_IDENTITY_VAR, paths[2].clone()),
        // The v1 publisher presents the certificate of the v2 publisher.
        (v1::RESULTS_IDENTITY_VAR, paths[1].clone()),
    ]);
    assert!(matches!(
        clients(|key| values.get(key).cloned()),
        Err(ClientConfigError::Invalid(RESULTS_IDENTITY_VAR))
    ));
    Ok(())
}

/// An owner in memory: it records the order of the steps and answers from fixed facts.
#[derive(Default)]
struct Memory {
    steps: RefCell<Vec<String>>,
    stored: HashMap<String, Vec<u8>>,
    outbox: Option<Vec<u8>>,
    unproven: Option<&'static str>,
    undecidable: Option<&'static str>,
}
impl Owner for Memory {
    async fn act(&self, action: Action) -> Result<Reply, DurabilityError> {
        let mut steps = self.steps.borrow_mut();
        Ok(match action {
            Action::Cursor { .. } => Reply::Cursor(None),
            Action::Due => Reply::Commands(Vec::new()),
            Action::Decide(raw) => {
                let command =
                    IpBanCommand::parse(&raw).ok_or(DurabilityError::InvalidStoredState)?;
                if self.undecidable == Some(command.operation_id.as_str()) {
                    return Err(DurabilityError::Unavailable);
                }
                steps.push(format!("decide {}", &command.operation_id[33..]));
                Reply::Result(None)
            }
            Action::Examine(_) => self.unproven.map_or(Reply::Done, Reply::Unproven),
            Action::Advance(Page {
                items,
                next,
                checkpoint,
                ..
            }) => {
                let next = next.as_deref().and_then(StreamPosition::parse);
                steps.push(format!(
                    "advance {items} {:?} {}",
                    next.map(|next| next.position),
                    checkpoint.through_position
                ));
                self.unproven.map_or(Reply::Done, Reply::Unproven)
            }
            Action::AdvanceReconcile { next, .. } => {
                steps.push(format!("reconciled {}", next.unwrap_or_default()));
                Reply::Done
            }
            Action::Next => Reply::Publication(self.outbox.clone().map(|bytes| {
                let publication = Publication {
                    operation: String::new(),
                    revision: 1,
                    bytes,
                };
                (9, publication)
            })),
            Action::Delivered { position, accepted } => {
                steps.push(format!("delivered {position} {accepted}"));
                Reply::Done
            }
            Action::Lookup { operation } => Reply::Result(self.stored.get(&operation).cloned()),
            Action::Reattest { operation } => {
                steps.push(format!("reattest {}", &operation[33..]));
                Reply::Done
            }
        })
    }
}

struct Platform(Mutex<VecDeque<Result<Vec<u8>, Failure>>>);
impl Platform {
    fn new(answers: impl IntoIterator<Item = Result<Vec<u8>, Failure>>) -> Self {
        Self(Mutex::new(answers.into_iter().collect()))
    }
}
impl Peer for Platform {
    async fn request(&self, _: Route, _: Vec<u8>) -> Result<Vec<u8>, Failure> {
        self.0
            .lock()
            .map_err(|_| Failure::Defect)?
            .pop_front()
            .unwrap_or(Err(Failure::Defect))
    }
}

#[tokio::test]
async fn the_cursor_moves_only_behind_the_last_receipt_of_its_page() -> TestResult {
    let owner = Memory::default();
    let platform = Platform::new([Ok(fixture("stream-page")?), Ok(fixture("stream-empty")?)]);
    assert_eq!(pull(&owner, &platform).await, Ok(Step::More));
    assert_eq!(pull(&owner, &platform).await, Ok(Step::Idle));
    assert_eq!(
        owner.steps.take(),
        [
            "decide 701",
            "decide 702",
            "decide 703",
            "advance 3 Some(3) 3",
            "advance 0 None 3"
        ]
    );
    let owner = Memory {
        undecidable: Some("019a0000-0000-7000-8000-000000000702"),
        ..Memory::default()
    };
    let platform = Platform::new([Ok(fixture("stream-page")?)]);
    let halt = pull(&owner, &platform).await;
    assert_eq!(halt.map_err(|halt| halt.reason), Err("ip_ban_store"));
    assert_eq!(owner.steps.take(), ["decide 701"]);
    Ok(())
}

#[tokio::test]
async fn a_page_of_another_epoch_decides_none_of_its_commands() -> TestResult {
    let owner = Memory {
        unproven: Some("ip_ban_epoch"),
        ..Memory::default()
    };
    let halt = pull(&owner, &Platform::new([Ok(fixture("stream-page")?)])).await;
    assert_eq!(halt.map_err(|halt| halt.reason), Err("ip_ban_epoch"));
    assert!(owner.steps.take().is_empty());
    Ok(())
}

#[tokio::test]
async fn an_unproven_or_unreadable_page_is_a_named_halt() -> TestResult {
    let owner = Memory {
        unproven: Some("ip_ban_gap"),
        ..Memory::default()
    };
    let v1 = String::from_utf8(fixture("stream-empty")?)?.replace("page.v2", "page.v1");
    for (answer, reason) in [
        (Ok(fixture("stream-empty")?), "ip_ban_gap"),
        (Ok(v1.into_bytes()), "ip_ban_defect"),
        (Err(Failure::Configuration), "ip_ban_configuration"),
        (Err(Failure::Retry(None)), "ip_ban_transport"),
    ] {
        let halt = pull(&owner, &Platform::new([answer])).await;
        assert_eq!(halt.map_err(|halt| halt.reason), Err(reason));
    }
    Ok(())
}

#[tokio::test]
async fn a_result_is_cleared_by_its_acknowledgement_and_held_by_a_refusal() -> TestResult {
    let owner = Memory {
        outbox: Some(fixture("result-applied")?),
        ..Memory::default()
    };
    for (answer, step) in [
        (Ok(fixture("result-ack")?), Some("delivered 9 true")),
        (Err(Failure::Conflict), Some("delivered 9 false")),
        (Err(Failure::Missing), Some("delivered 9 false")),
        (Ok(b"{}".to_vec()), None),
        (Err(Failure::Configuration), None),
        (Err(Failure::Retry(None)), None),
    ] {
        let sent = publish(&owner, &Platform::new([answer])).await;
        assert_eq!(sent.is_ok(), step.is_some());
        assert_eq!(owner.steps.take(), step.into_iter().collect::<Vec<_>>());
    }
    Ok(())
}

#[tokio::test]
async fn reconciliation_reattests_pending_and_reads_missing_operations() -> TestResult {
    let operation = |n: u16| format!("019a0000-0000-7000-8000-000000000{n}");
    let owner = Memory {
        stored: HashMap::from([
            (operation(701), fixture("result-applied")?),
            (operation(702), fixture("result-revoked")?),
        ]),
        ..Memory::default()
    };
    let platform = Platform::new([Ok(fixture("reconcile-page")?)]);
    assert_eq!(
        reconcile(&owner, &platform, &mut None).await,
        Ok(Step::Idle)
    );
    assert_eq!(owner.steps.take(), ["reattest 702", "reconciled v2:1:2"]);

    let owner = Memory {
        stored: HashMap::from([(operation(701), fixture("result-applied")?)]),
        ..Memory::default()
    };
    let platform = Platform::new([
        Ok(fixture("reconcile-page")?),
        Ok(fixture("command-revoke")?),
        Ok(fixture("stream-empty")?),
    ]);
    assert_eq!(
        reconcile(&owner, &platform, &mut None).await,
        Ok(Step::Idle)
    );
    assert_eq!(owner.steps.take(), ["decide 702", "reconciled v2:1:2"]);

    // Platform answered another operation than the one asked for.
    let platform = Platform::new([
        Ok(fixture("reconcile-page")?),
        Ok(fixture("command-apply")?),
    ]);
    let halt = reconcile(&owner, &platform, &mut None).await;
    assert_eq!(halt.map_err(|halt| halt.reason), Err("ip_ban_defect"));
    assert!(owner.steps.take().is_empty());
    Ok(())
}

#[tokio::test]
async fn reconciliation_decides_a_missing_operation_only_under_the_proven_journal() -> TestResult {
    let platform = |stream: &str| -> TestResult<Platform> {
        Ok(Platform::new([
            Ok(fixture("reconcile-page")?),
            Ok(fixture("command-apply")?),
            Ok(fixture(stream)?),
        ]))
    };
    // Platform was restored after the last poll: its command may end a ban that is still ours.
    let owner = Memory {
        unproven: Some("ip_ban_epoch"),
        ..Memory::default()
    };
    let halt = reconcile(&owner, &platform("stream-empty")?, &mut None).await;
    assert_eq!(halt.map_err(|halt| halt.reason), Err("ip_ban_epoch"));
    assert!(owner.steps.take().is_empty());

    // The journal still has to bring commands: it decides them in their order.
    let owner = Memory {
        stored: HashMap::from([(
            "019a0000-0000-7000-8000-000000000702".to_owned(),
            fixture("result-revoked")?,
        )]),
        ..Memory::default()
    };
    let step = reconcile(&owner, &platform("stream-page")?, &mut None).await;
    assert_eq!(step, Ok(Step::Idle));
    assert_eq!(owner.steps.take(), ["reattest 702", "reconciled v2:1:2"]);
    Ok(())
}

/// A Platform that answers each request after three seconds.
struct Slow(Platform);
impl Peer for Slow {
    async fn request(&self, route: Route, body: Vec<u8>) -> Result<Vec<u8>, Failure> {
        tokio::time::sleep(Duration::from_secs(3)).await;
        self.0.request(route, body).await
    }
}

#[tokio::test(start_paused = true)]
async fn a_slow_reconcile_page_stops_for_the_next_poll_and_goes_on_behind_it() -> TestResult {
    let owner = Memory::default();
    let platform = Slow(Platform::new([
        Ok(fixture("reconcile-page")?),
        Ok(fixture("command-apply")?),
        Ok(fixture("stream-empty")?),
        Ok(fixture("command-revoke")?),
        Ok(fixture("stream-empty")?),
    ]));
    let mut open = None;
    assert_eq!(
        reconcile(&owner, &platform, &mut open).await,
        Ok(Step::More)
    );
    assert_eq!(owner.steps.take(), ["decide 701"]);
    assert_eq!(
        reconcile(&owner, &platform, &mut open).await,
        Ok(Step::Idle)
    );
    assert_eq!(owner.steps.take(), ["decide 702", "reconciled v2:1:2"]);
    assert!(open.is_none());
    Ok(())
}

/// An owner whose every step takes three seconds.
struct Busy(Memory);
impl Owner for Busy {
    async fn act(&self, action: Action) -> Result<Reply, DurabilityError> {
        tokio::time::sleep(Duration::from_secs(3)).await;
        self.0.act(action).await
    }
}

#[tokio::test(start_paused = true)]
async fn stored_receipts_also_end_the_turn_and_keep_their_place() -> TestResult {
    let operation = |n: u16| format!("019a0000-0000-7000-8000-000000000{n}");
    let owner = Busy(Memory {
        stored: HashMap::from([
            (operation(701), fixture("result-applied")?),
            (operation(702), fixture("result-revoked")?),
        ]),
        ..Memory::default()
    });
    let platform = Platform::new([Ok(fixture("reconcile-page")?)]);
    let mut open = None;
    assert_eq!(
        reconcile(&owner, &platform, &mut open).await,
        Ok(Step::More)
    );
    assert!(owner.0.steps.take().is_empty());
    // The page is not asked for again and its last operation is reached.
    assert_eq!(
        reconcile(&owner, &platform, &mut open).await,
        Ok(Step::Idle)
    );
    assert_eq!(owner.0.steps.take(), ["reattest 702", "reconciled v2:1:2"]);
    Ok(())
}
