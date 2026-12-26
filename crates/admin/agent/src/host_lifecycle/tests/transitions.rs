//! Stop and restart, driven through the executor with a scripted host.

use super::super::{delegation::Authorization, machine::Machine, transition::DrainEvidence};
use super::*;
use oteryn_gameplay_node_files::operator_files::{LaunchAuthorizationFile, hex};
use sha2::{Digest, Sha256};
use std::{
    cell::RefCell,
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
};

pub(super) const RECEIPT: &str = "1111111111111111111111111111111111111111111111111111111111111111";

/// A host whose state changes only through the effects the executor issues.
/// A crash point never returns, as if the supervisor died there.
pub(super) struct Host {
    pub unit: RefCell<UnitState>,
    pub node: Cell<Uuid>,
    pub launch: Cell<&'static str>,
    pub binding: RefCell<String>,
    pub next: RefCell<Option<String>>,
    pub sessions: Cell<u64>,
    pub drained: Cell<bool>,
    pub store: Option<NodeStore>,
    pub crash: Cell<Option<&'static str>>,
    pub fail: Cell<Option<&'static str>>,
    pub log: RefCell<Vec<&'static str>>,
    pub reads: Cell<u32>,
    pub delegation: RefCell<Option<Authorization>>,
    /// The secret that the owner issued for the successor launch.
    pub secret: Cell<[u8; 32]>,
}

impl Host {
    pub fn running(store: Option<NodeStore>) -> Self {
        Self {
            unit: RefCell::new(UnitState::Running("invocation-1".into())),
            node: Cell::new(Uuid::now_v7()),
            launch: Cell::new("ready"),
            binding: RefCell::new("launch-1".into()),
            next: RefCell::new(Some("launch-2".into())),
            sessions: Cell::new(0),
            drained: Cell::new(true),
            store,
            crash: Cell::new(None),
            fail: Cell::new(None),
            log: RefCell::new(Vec::new()),
            reads: Cell::new(0),
            delegation: RefCell::new(None),
            secret: Cell::new([0; 32]),
        }
    }

    pub fn stopped(store: Option<NodeStore>) -> Self {
        let host = Self::running(store);
        host.unit.replace(UnitState::Stopped);
        host.launch.set("consumed");
        host.drained.set(false);
        host
    }

    pub fn effects(&self) -> Vec<&'static str> {
        self.log.borrow().clone()
    }

    async fn at(&self, point: &'static str) {
        if self.crash.get() == Some(point) {
            std::future::pending().await
        }
    }

    fn fails(&self, point: &'static str) -> bool {
        self.fail.get() == Some(point)
    }
}

impl Machine for Host {
    async fn unit(&self, _: Instant) -> Result<UnitState, ()> {
        self.reads.set(self.reads.get() + 1);
        Ok(self.unit.borrow().clone())
    }

    async fn launch(&self, _: Instant) -> Result<Launch, ()> {
        Ok(match self.launch.get() {
            "ready" => Launch::Ready(
                serde_json::from_value(json!({
                    "node_id": self.node.get(),
                    "registration_revision": "2",
                    "ownership_generation": "3",
                    "publication_revision": "4"
                }))
                .map_err(|_| ())?,
            ),
            // A stopped incarnation keeps its registration.
            "registered" | "consumed" => Launch::Registered,
            "available" => Launch::Available,
            _ => Launch::Unavailable,
        })
    }

    async fn active_sessions(&self, _: Instant) -> Result<u64, ()> {
        Ok(self.sessions.get())
    }

    fn binding(&self) -> String {
        self.binding.borrow().clone()
    }

    fn store(&self) -> Option<&NodeStore> {
        self.store.as_ref()
    }

    async fn successor(&self, _: Instant) -> Result<Option<String>, ()> {
        Ok(self.next.borrow().clone())
    }

    async fn accepts(&self, next: &str, digest: &[u8; 32], _: Instant) -> Result<bool, ()> {
        let issued: [u8; 32] = Sha256::digest(self.secret.get()).into();
        Ok(self.next.borrow().as_deref() == Some(next) && *digest == issued)
    }

    async fn delegation(&self, id: &HostId, _: Instant) -> Result<Option<Authorization>, ()> {
        let live = self.delegation.borrow().clone();
        Ok(live.filter(|live| live.binding.delegation_id == *id))
    }

    async fn drain(&self, digest: &HostHash, _: Instant) -> Result<Option<DrainEvidence>, ()> {
        Ok(
            (self.drained.get() && digest.as_str() == RECEIPT).then(|| DrainEvidence {
                receipt_digest: digest.clone(),
                node_id: self.node.get(),
                registration_revision: "2".into(),
                ownership_generation: "3".into(),
                admission_revision: Uuid::nil(),
                saved_revision: Uuid::nil(),
            }),
        )
    }

    async fn stop(&self, invocation: &str, _: &DrainEvidence, _: Instant) -> StopOutcome {
        self.at("before-stop").await;
        if self.fails("fence") {
            return StopOutcome::NotIssued(StopRefusal::EvidenceChanged);
        }
        self.log.borrow_mut().push("stop");
        if self.fails("exit") {
            return StopOutcome::IssuedUnknown;
        }
        self.unit.replace(UnitState::Stopped);
        self.launch.set("consumed");
        self.drained.set(false);
        self.at("after-stop").await;
        StopOutcome::Committed {
            stopped_invocation: invocation.into(),
        }
    }

    async fn advance(&self, next: &str, _: Instant) -> Result<(), AdvanceError> {
        if self.fails("advance") {
            return Err(AdvanceError::NotIssued(HostError::PreconditionFailed));
        }
        if self.fails("advance-commit") {
            return Err(AdvanceError::CommitUnknown);
        }
        self.log.borrow_mut().push("advance");
        self.binding.replace(next.into());
        self.next.replace(None);
        self.launch.set("available");
        self.at("after-advance").await;
        Ok(())
    }

    async fn start(&self, _: Uuid, _: Instant) -> Result<UnitCall, ReservationError> {
        self.at("before-start").await;
        if self.fails("start") {
            return Ok(UnitCall::NotIssued);
        }
        self.log.borrow_mut().push("start");
        self.unit.replace(UnitState::Running("invocation-2".into()));
        self.node.set(Uuid::now_v7());
        self.launch.set(if self.fails("readiness") {
            "registered"
        } else {
            "ready"
        });
        self.at("after-start").await;
        Ok(UnitCall::Acknowledged)
    }
}

/// A node root with the given launches staged by the owner.
pub(super) struct NodeRoot(pub TestDirectory);

impl NodeRoot {
    pub fn new(launches: &[&str]) -> Result<Self, WireError> {
        let root = Self(TestDirectory::new()?);
        for name in ["activation", "releases", "launches"] {
            files::create_dir(root.path(name))?;
        }
        symlink("../launches/launch-1", root.path("activation/launch"))?;
        for binding in launches {
            root.launch(binding, binding)?;
        }
        Ok(root)
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.0.0.join(name)
    }

    pub fn store(&self) -> Result<Option<NodeStore>, WireError> {
        self.configured().map(Some)
    }

    pub fn configured(&self) -> Result<NodeStore, WireError> {
        let owner = fs::metadata(&self.0.0)?.uid();
        Ok(NodeStore::fixture(self.0.0.clone(), owner))
    }

    pub fn selected(&self, link: &str) -> Result<PathBuf, WireError> {
        Ok(fs::read_link(self.path("activation").join(link))?)
    }

    fn launch(&self, directory: &str, binding: &str) -> Result<(), WireError> {
        let path = self.path("launches").join(directory);
        files::create_dir(&path)?;
        self.authorize(&path, binding, "0".repeat(64))
    }

    /// Stage a launch whose authorization carries `secret`.
    pub fn launch_with(&self, binding: &str, secret: [u8; 32]) -> Result<(), WireError> {
        let path = self.path("launches").join(binding);
        files::create_dir(&path)?;
        self.authorize(&path, binding, hex(&secret))
    }

    fn authorize(&self, path: &Path, binding: &str, secret: String) -> Result<(), WireError> {
        let file = LaunchAuthorizationFile {
            version: 1,
            secret,
            launch_binding: binding.into(),
            supersedes: None,
        };
        let bytes = file.encode().map_err(|_| "launch fixture")?;
        let authorization = path.join("authorization.json");
        files::write(&authorization, bytes)?;
        // Only root reads the launch secret.
        fs::set_permissions(authorization, fs::Permissions::from_mode(0o600))?;
        Ok(fs::set_permissions(
            path,
            fs::Permissions::from_mode(0o700),
        )?)
    }
}

/// One host journal with the authority that signs its commands.
pub(super) struct Bench {
    pub authority: TestAuthority,
    pub directory: TestDirectory,
    pub world: HostId,
}

/// The approval by another admin that an R4 command of two admins carries.
fn second_admin(approved_at: u64) -> serde_json::Value {
    json!([{ "admin_id": "second-admin", "approval_id": "approval-1", "approved_at": approved_at }])
}

impl Bench {
    pub fn new() -> Result<Self, WireError> {
        Ok(Self {
            authority: TestAuthority::new()?,
            directory: TestDirectory::new()?,
            world: HostId::try_from(Uuid::now_v7().to_string())?,
        })
    }

    pub fn open(&self) -> Result<ExecutorState, WireError> {
        // Another test may be starting a process. Between fork and exec that child still holds a
        // copy of the journal lock which this bench has just dropped.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut state = loop {
            match state(&self.directory.0, HostEnvironment::Test) {
                Err(error)
                    if std::time::Instant::now() < deadline
                        && matches!(
                            error.downcast_ref(),
                            Some(std::fs::TryLockError::WouldBlock)
                        ) =>
                {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                opened => break opened?,
            }
        };
        state.world_id = self.world.clone();
        state.recover()?;
        Ok(state)
    }

    /// The next command, with every R4 control except the preview digest.
    pub fn draft(
        &self,
        state: &ExecutorState,
        verb: &str,
        arguments: serde_json::Value,
        dry_run: bool,
    ) -> Result<serde_json::Value, WireError> {
        let seq = state.journal.entries.len() as u64 + 1;
        let mut value = parse_json(&self.authority.command(verb, seq, dry_run)?)?;
        let now = unix_now()?;
        value["action"]["arguments"] = arguments;
        value["controls"]["step_up_at"] = json!(now - 1);
        if !dry_run {
            // One admin stops or restarts a node; such a command carries no approval.
            if !matches!(verb, "stop" | "restart") {
                value["controls"]["approvals"] = second_admin(now - 1);
            }
            value["controls"]["target_confirmation"] = json!(self.authority.node_id);
        }
        Ok(value)
    }

    /// Sign the draft as a command of its own: a refused command id is never usable again.
    pub fn sign(&self, mut value: serde_json::Value) -> Result<Vec<u8>, WireError> {
        value["command_id"] = json!(Uuid::now_v7());
        value["signature"] = sign(&value, &self.authority.signer)?.into();
        Ok(serde_json::to_vec(&value)?)
    }

    pub async fn send(
        &self,
        state: &mut ExecutorState,
        machine: &impl Machine,
        wire: &[u8],
    ) -> Result<HostReceipt, Refusal> {
        state.execute(wire, self.authority.context(), machine).await
    }

    pub async fn preview(
        &self,
        state: &mut ExecutorState,
        machine: &impl Machine,
        verb: &str,
        arguments: &serde_json::Value,
    ) -> Result<HostImpact, WireError> {
        let wire = self.sign(self.draft(state, verb, arguments.clone(), true)?)?;
        let receipt = result(self.send(state, machine, &wire).await)?;
        receipt
            .impact
            .ok_or_else(|| format!("{verb} preview refused: {:?}", receipt.error).into())
    }

    /// A signed R4 command bound to a fresh preview of the same action.
    pub async fn previewed(
        &self,
        state: &mut ExecutorState,
        machine: &impl Machine,
        verb: &str,
        arguments: serde_json::Value,
    ) -> Result<Vec<u8>, WireError> {
        let preview = self.preview(state, machine, verb, &arguments).await?;
        let mut value = self.draft(state, verb, arguments, false)?;
        value["controls"]["preview_digest"] = json!(preview.digest);
        self.sign(value)
    }

    /// Run a complete command, then restore the journal to its last in-progress
    /// record, as if the supervisor died before the final receipt.
    pub async fn interrupt(
        &self,
        mut state: ExecutorState,
        machine: &impl Machine,
        wire: &[u8],
    ) -> Result<ExecutorState, WireError> {
        let path = self.directory.0.join("journal.json");
        let mut recorded = None;
        let run = state.execute_emitting(wire, self.authority.context(), machine, |receipt| {
            if receipt.status == HostReceiptStatus::InProgress {
                recorded = Some(fs::read(&path));
            }
        });
        result(run.await)?;
        drop(state);
        files::write(&path, recorded.ok_or("no in-progress receipt")??)?;
        self.open()
    }

    /// Run the command until the host stops answering, then reopen the journal.
    pub async fn crash(
        &self,
        mut state: ExecutorState,
        machine: &impl Machine,
        wire: &[u8],
    ) -> Result<ExecutorState, WireError> {
        let run = self.send(&mut state, machine, wire);
        if let Ok(outcome) = tokio::time::timeout(Duration::from_secs(1), run).await {
            return Err(format!("command finished before the crash: {outcome:?}").into());
        }
        drop(state);
        self.open()
    }
}

pub(super) fn drained() -> serde_json::Value {
    json!({ "drain_receipt": RECEIPT })
}

pub(super) fn last(state: &ExecutorState) -> Result<&Entry, WireError> {
    Ok(state.journal.entries.last().ok_or("empty journal")?)
}

#[tokio::test]
async fn stop_commits_after_process_exit_and_replays_without_a_second_stop() -> Result<(), WireError>
{
    let bench = Bench::new()?;
    let mut state = bench.open()?;
    let host = Host::running(None);
    let wire = bench
        .previewed(&mut state, &host, "stop", drained())
        .await?;
    assert!(host.effects().is_empty(), "a preview has no effect");
    let mut emitted = Vec::new();
    let receipt = result(
        state
            .execute_emitting(&wire, bench.authority.context(), &host, |receipt| {
                emitted.push(receipt.clone());
            })
            .await,
    )?;
    assert_eq!(
        (receipt.status, receipt.state, receipt.safe_point),
        (
            HostReceiptStatus::Succeeded,
            HostState::Stopped,
            HostSafePoint::AfterSave
        )
    );
    assert_eq!(
        emitted.iter().map(|r| r.status).collect::<Vec<_>>(),
        [
            HostReceiptStatus::Accepted,
            HostReceiptStatus::InProgress,
            HostReceiptStatus::Succeeded
        ]
    );
    match &last(&state)?.effect {
        Some(Effect::Stopped(stop)) => {
            assert_eq!(stop.stopped_invocation, "invocation-1");
            assert_eq!(stop.drain.receipt_digest.as_str(), RECEIPT);
        }
        effect => return Err(format!("missing stop evidence: {effect:?}").into()),
    }

    drop(state);
    let mut reopened = bench.open()?;
    let replay = result(bench.send(&mut reopened, &host, &wire).await)?;
    assert_eq!(
        serde_json::to_value(replay)?,
        serde_json::to_value(receipt)?
    );
    assert_eq!(host.effects(), ["stop"]);
    Ok(())
}

#[tokio::test]
async fn restart_consumes_the_next_launch_and_waits_for_new_readiness() -> Result<(), WireError> {
    let bench = Bench::new()?;
    let root = NodeRoot::new(&["launch-1", "launch-2"])?;
    let mut state = bench.open()?;
    let host = Host::running(root.store()?);
    let old_node = host.node.get();
    let wire = bench
        .previewed(&mut state, &host, "restart", drained())
        .await?;
    let receipt = result(bench.send(&mut state, &host, &wire).await)?;
    assert_eq!(
        (receipt.status, receipt.state, receipt.safe_point),
        (
            HostReceiptStatus::Succeeded,
            HostState::Running,
            HostSafePoint::AfterSwitch
        )
    );
    assert_eq!(
        last(&state)?
            .progress()
            .map(|receipt| (receipt.state, receipt.safe_point))
            .collect::<Vec<_>>(),
        [
            (HostState::Running, HostSafePoint::AfterSave),
            (HostState::Stopped, HostSafePoint::AfterSwitch)
        ]
    );
    assert_eq!(host.effects(), ["stop", "advance", "start"]);
    assert_eq!(
        root.selected("launch")?,
        Path::new("../launches/launch-2"),
        "the unit reads the superseding launch"
    );
    match &last(&state)?.effect {
        Some(Effect::Transitioned {
            stop: Some(stop),
            running,
            ..
        }) => {
            assert_eq!(stop.stopped_invocation, "invocation-1");
            assert_eq!(running.invocation_id, "invocation-2");
            assert_ne!(running.readiness.node_id, old_node);
        }
        effect => return Err(format!("missing restart evidence: {effect:?}").into()),
    }
    drop(state);
    let mut reopened = bench.open()?;
    let replay = result(bench.send(&mut reopened, &host, &wire).await)?;
    assert_eq!(
        serde_json::to_value(replay)?,
        serde_json::to_value(receipt)?
    );
    assert_eq!(host.effects(), ["stop", "advance", "start"]);
    Ok(())
}

#[tokio::test]
async fn transitions_require_every_r4_control_before_a_host_read() -> Result<(), WireError> {
    let bench = Bench::new()?;
    let root = NodeRoot::new(&["launch-1", "launch-2"])?;
    for verb in ["stop", "restart"] {
        let mut state = bench.open()?;
        let host = Host::running(root.store()?);
        let good = bench.previewed(&mut state, &host, verb, drained()).await?;
        let good = parse_json(&good)?;
        let entries = state.journal.entries.len();
        let reads = host.reads.get();
        for (pointer, value, error) in [
            (
                "/controls/approvals",
                second_admin(unix_now()? - 1),
                HostError::InvalidParams,
            ),
            (
                "/controls/step_up_at",
                json!(null),
                HostError::ControlMissing,
            ),
            (
                "/controls/target_confirmation",
                json!("other-node"),
                HostError::ControlMissing,
            ),
            (
                "/controls/preview_digest",
                json!(null),
                HostError::PreviewStale,
            ),
        ] {
            let mut bad = good.clone();
            *bad.pointer_mut(pointer).ok_or("unknown control")? = value;
            let outcome = bench.send(&mut state, &host, &bench.sign(bad)?).await;
            assert!(
                matches!(&outcome, Err(Refusal::Host(actual)) if *actual == error),
                "{verb} {pointer}: {outcome:?}"
            );
        }
        assert_eq!(host.reads.get(), reads, "{verb}");
        assert_eq!(state.journal.entries.len(), entries);
        assert!(host.effects().is_empty());
    }
    Ok(())
}

#[tokio::test]
async fn a_changed_host_or_action_invalidates_the_preview() -> Result<(), WireError> {
    let bench = Bench::new()?;
    let host = Host::running(None);
    let mut state = bench.open()?;
    let sessions = bench
        .previewed(&mut state, &host, "stop", drained())
        .await?;
    host.sessions.set(1);
    let stale = |outcome: &Result<HostReceipt, Refusal>| {
        matches!(outcome, Err(Refusal::Host(HostError::PreviewStale)))
    };
    let outcome = bench.send(&mut state, &host, &sessions).await;
    assert!(stale(&outcome), "{outcome:?}");
    host.sessions.set(0);
    host.unit.replace(UnitState::Running("invocation-9".into()));
    let reissued = bench.sign(parse_json(&sessions)?)?;
    let outcome = bench.send(&mut state, &host, &reissued).await;
    assert!(stale(&outcome), "{outcome:?}");
    host.unit.replace(UnitState::Running("invocation-1".into()));

    // A preview of a stop never authorizes a restart.
    let mut other = parse_json(&sessions)?;
    other["action"]["verb"] = json!("restart");
    let outcome = bench.send(&mut state, &host, &bench.sign(other)?).await;
    assert!(stale(&outcome), "{outcome:?}");

    let mut invented = parse_json(&sessions)?;
    invented["controls"]["preview_digest"] = json!("2".repeat(64));
    let outcome = bench.send(&mut state, &host, &bench.sign(invented)?).await;
    assert!(stale(&outcome), "{outcome:?}");

    let expiry = unix_now()? + 121;
    let mut late = parse_json(&sessions)?;
    late["not_before"] = json!(expiry);
    late["expires_at"] = json!(expiry + 60);
    let wire = bench.sign(late)?;
    let outcome = state
        .execute_emitting_at(
            &wire,
            bench.authority.context(),
            &host,
            |_| {},
            || Ok(expiry),
        )
        .await;
    assert!(stale(&outcome), "{outcome:?}");
    assert!(host.effects().is_empty());
    Ok(())
}

#[tokio::test]
async fn transitions_refuse_without_current_drain_evidence_or_a_next_launch()
-> Result<(), WireError> {
    let bench = Bench::new()?;
    let staged = NodeRoot::new(&["launch-1", "launch-2"])?;
    let unstaged = NodeRoot::new(&["launch-1"])?;
    let foreign = NodeRoot::new(&["launch-1"])?;
    foreign.launch("launch-2", "launch-3")?;
    let linked = NodeRoot::new(&["launch-1"])?;
    symlink("launch-1", linked.path("launches/launch-2"))?;
    let (mut roots, mut readable) = (Vec::new(), Vec::new());
    for (case, mode) in [("group-readable", 0o640), ("world-readable", 0o604)] {
        let root = NodeRoot::new(&["launch-1", "launch-2"])?;
        let secret = root.path("launches/launch-2/authorization.json");
        fs::set_permissions(secret, fs::Permissions::from_mode(mode))?;
        readable.push((case, "restart", drained(), Host::running(root.store()?)));
        roots.push(root);
    }
    let undrained = Host::running(staged.store()?);
    undrained.drained.set(false);
    let no_successor = Host::running(staged.store()?);
    no_successor.next.replace(None);
    let other_receipt = json!({ "drain_receipt": "2".repeat(64) });
    for (case, verb, arguments, host) in [
        ("undrained", "stop", drained(), undrained),
        (
            "unknown receipt",
            "stop",
            other_receipt.clone(),
            Host::running(staged.store()?),
        ),
        (
            "unknown receipt",
            "restart",
            other_receipt,
            Host::running(staged.store()?),
        ),
        ("stopped", "stop", drained(), Host::stopped(staged.store()?)),
        ("no successor", "restart", drained(), no_successor),
        ("no store", "restart", drained(), Host::running(None)),
        (
            "unstaged launch",
            "restart",
            drained(),
            Host::running(unstaged.store()?),
        ),
        (
            "foreign launch",
            "restart",
            drained(),
            Host::running(foreign.store()?),
        ),
        (
            "linked launch",
            "restart",
            drained(),
            Host::running(linked.store()?),
        ),
    ]
    .into_iter()
    .chain(readable)
    {
        let mut state = bench.open()?;
        let wire = bench.sign(bench.draft(&state, verb, arguments, true)?)?;
        let receipt = result(bench.send(&mut state, &host, &wire).await)?;
        assert_eq!(receipt.status, HostReceiptStatus::Failed, "{case}");
        assert_eq!(receipt.error, Some(HostError::PreconditionFailed), "{case}");
        assert!(receipt.impact.is_none(), "{case}");
        assert!(host.effects().is_empty(), "{case}");
    }
    Ok(())
}

#[tokio::test]
async fn a_launch_secret_the_node_rejects_refuses_before_the_node_stops() -> Result<(), WireError> {
    for (case, secret) in [
        ("empty", String::new()),
        ("short", "0".repeat(62)),
        ("long", "0".repeat(66)),
        ("uppercase", "A".repeat(64)),
        ("not hexadecimal", "g".repeat(64)),
        ("stale", "1".repeat(64)),
    ] {
        let bench = Bench::new()?;
        let root = NodeRoot::new(&["launch-1", "launch-2"])?;
        let host = Host::running(root.store()?);
        let mut state = bench.open()?;
        let wire = bench
            .previewed(&mut state, &host, "restart", drained())
            .await?;
        root.authorize(&root.path("launches/launch-2"), "launch-2", secret)?;
        for wire in [Some(wire), None] {
            let wire = match wire {
                Some(wire) => wire,
                None => bench.sign(bench.draft(&state, "restart", drained(), true)?)?,
            };
            let receipt = result(bench.send(&mut state, &host, &wire).await)?;
            assert_eq!(
                (receipt.status, receipt.error),
                (
                    HostReceiptStatus::Failed,
                    Some(HostError::PreconditionFailed)
                ),
                "{case}"
            );
        }
        assert!(host.effects().is_empty(), "{case}");
        assert!(matches!(&*host.unit.borrow(), UnitState::Running(_)));
        assert_eq!(
            root.selected("launch")?,
            Path::new("../launches/launch-1"),
            "{case}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn a_start_refuses_a_successor_with_a_stale_secret() -> Result<(), WireError> {
    let bench = Bench::new()?;
    let root = NodeRoot::new(&["launch-1", "launch-2"])?;
    let host = Host::stopped(root.store()?);
    host.secret.set([1; 32]);
    let mut state = bench.open()?;
    let start = bench.sign(bench.draft(&state, "start", json!({}), false)?)?;
    let receipt = result(bench.send(&mut state, &host, &start).await)?;
    assert_eq!(receipt.error, Some(HostError::PreconditionFailed));
    assert_eq!(receipt.safe_point, HostSafePoint::BeforeEffect);
    assert!(host.effects().is_empty(), "the launch must not advance");
    assert_eq!(root.selected("launch")?, Path::new("../launches/launch-1"));
    Ok(())
}

#[tokio::test]
async fn a_launch_name_may_start_with_a_dot_but_must_be_one_directory() -> Result<(), WireError> {
    let bench = Bench::new()?;
    let root = NodeRoot::new(&["launch-1", ".node-a"])?;
    let host = Host::running(root.store()?);
    host.next.replace(Some(".node-a".into()));
    let mut state = bench.open()?;
    let wire = bench
        .previewed(&mut state, &host, "restart", drained())
        .await?;
    let receipt = result(bench.send(&mut state, &host, &wire).await)?;
    assert_eq!(receipt.state, HostState::Running, "{:?}", receipt.error);
    assert_eq!(root.selected("launch")?, Path::new("../launches/.node-a"));
    let store = root.configured()?;
    let launch = || store.inventory().map(|inventory| inventory.launch);
    assert!(matches!(launch(), Ok(Some(name)) if name == ".node-a"));

    // Each of these paths holds an authorization for the name that reaches it.
    let launches = root.path("launches");
    for (name, directory) in [
        ("", launches.clone()),
        (".", launches.clone()),
        ("..", root.0.0.clone()),
        ("launch-1/nested", launches.join("launch-1/nested")),
    ] {
        files::create_dir_all(&directory)?;
        root.authorize(&directory, name, "0".repeat(64))?;
        assert!(store.verify_launch(name).is_err(), "{name:?}");
        fs::remove_file(root.path("activation/launch"))?;
        symlink(
            format!("../launches/{name}"),
            root.path("activation/launch"),
        )?;
        assert!(launch().is_err(), "{name:?}");
    }

    // A copy still in progress carries the authorization of its final name.
    let pending = format!(".{}", Uuid::now_v7());
    root.launch(&pending, "launch-3")?;
    assert!(store.verify_launch(&pending).is_err());
    fs::remove_file(root.path("activation/launch"))?;
    assert!(matches!(launch(), Ok(None)));
    symlink(
        format!("../nodespecs/{pending}"),
        root.path("activation/nodespec"),
    )?;
    assert!(launch().is_err(), "pending nodespec");
    Ok(())
}

#[tokio::test]
async fn evidence_lost_at_the_fence_leaves_the_node_running() -> Result<(), WireError> {
    let bench = Bench::new()?;
    let mut state = bench.open()?;
    let host = Host::running(None);
    let wire = bench
        .previewed(&mut state, &host, "stop", drained())
        .await?;
    host.fail.set(Some("fence"));
    let receipt = result(bench.send(&mut state, &host, &wire).await)?;
    assert_eq!(receipt.status, HostReceiptStatus::Failed);
    assert_eq!(receipt.error, Some(HostError::PreconditionFailed));
    assert!(host.effects().is_empty());
    assert!(state.open_reconciliations().is_empty());
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn an_unproven_transition_step_requires_reconciliation() -> Result<(), WireError> {
    for (verb, fail, effects) in [
        ("stop", "exit", &["stop"][..]),
        ("restart", "exit", &["stop"]),
        ("restart", "advance-commit", &["stop"]),
        ("restart", "readiness", &["stop", "advance", "start"]),
    ] {
        let bench = Bench::new()?;
        let root = NodeRoot::new(&["launch-1", "launch-2"])?;
        let mut state = bench.open()?;
        let host = Host::running(root.store()?);
        let wire = bench.previewed(&mut state, &host, verb, drained()).await?;
        host.fail.set(Some(fail));
        let receipt = result(bench.send(&mut state, &host, &wire).await)?;
        assert_eq!(receipt.status, HostReceiptStatus::Failed, "{verb} {fail}");
        assert_eq!(receipt.state, HostState::Reconciling, "{verb} {fail}");
        assert_eq!(host.effects(), effects, "{verb} {fail}");
        host.fail.set(None);
        let next = bench.sign(bench.draft(&state, "start", json!({}), false)?)?;
        assert!(matches!(
            bench.send(&mut state, &host, &next).await,
            Err(Refusal::Host(HostError::PreconditionFailed))
        ));
    }
    Ok(())
}

#[tokio::test]
async fn a_restart_halted_after_exit_reports_stopped_and_allows_a_start() -> Result<(), WireError> {
    for fail in ["advance", "start"] {
        let bench = Bench::new()?;
        let root = NodeRoot::new(&["launch-1", "launch-2"])?;
        let mut state = bench.open()?;
        let host = Host::running(root.store()?);
        let wire = bench
            .previewed(&mut state, &host, "restart", drained())
            .await?;
        host.fail.set(Some(fail));
        let receipt = result(bench.send(&mut state, &host, &wire).await)?;
        assert_eq!(receipt.status, HostReceiptStatus::Failed, "{fail}");
        assert_eq!(receipt.state, HostState::Stopped, "{fail}");
        assert!(state.open_reconciliations().is_empty(), "{fail}");

        host.fail.set(None);
        let start = bench.sign(bench.draft(&state, "start", json!({}), false)?)?;
        let receipt = result(bench.send(&mut state, &host, &start).await)?;
        assert_eq!(receipt.state, HostState::Running, "{fail}");
        assert_eq!(host.effects(), ["stop", "advance", "start"], "{fail}");
        assert_eq!(root.selected("launch")?, Path::new("../launches/launch-2"));
    }
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn a_crash_at_any_boundary_never_repeats_an_effect() -> Result<(), WireError> {
    for (verb, crash, safe_point, effects) in [
        ("stop", "before-stop", HostSafePoint::AfterSave, &[][..]),
        ("stop", "after-stop", HostSafePoint::AfterSave, &["stop"]),
        ("restart", "before-stop", HostSafePoint::AfterSave, &[]),
        ("restart", "after-stop", HostSafePoint::AfterSave, &["stop"]),
        (
            "restart",
            "after-advance",
            HostSafePoint::AfterSave,
            &["stop", "advance"],
        ),
        (
            "restart",
            "before-start",
            HostSafePoint::AfterSwitch,
            &["stop", "advance"],
        ),
        (
            "restart",
            "after-start",
            HostSafePoint::AfterSwitch,
            &["stop", "advance", "start"],
        ),
    ] {
        let bench = Bench::new()?;
        let root = NodeRoot::new(&["launch-1", "launch-2"])?;
        let mut state = bench.open()?;
        let host = Host::running(root.store()?);
        let wire = bench.previewed(&mut state, &host, verb, drained()).await?;
        host.crash.set(Some(crash));
        let mut state = bench.crash(state, &host, &wire).await?;
        host.crash.set(None);
        let receipt = result(bench.send(&mut state, &host, &wire).await)?;
        assert_eq!(receipt.status, HostReceiptStatus::Failed, "{verb} {crash}");
        assert_eq!(receipt.state, HostState::Reconciling, "{verb} {crash}");
        assert_eq!(receipt.safe_point, safe_point, "{verb} {crash}");
        assert_eq!(host.effects(), effects, "{verb} {crash}");
        assert_eq!(state.open_reconciliations().len(), 1, "{verb} {crash}");
    }
    Ok(())
}

/// Every verb with well-formed arguments.
pub(super) fn verbs() -> [(&'static str, serde_json::Value); 9] {
    let digest = "1".repeat(64);
    [
        ("status", json!({})),
        ("start", json!({})),
        ("stop", drained()),
        ("restart", drained()),
        (
            "deploy",
            json!({"release":{"image_digest":digest,"git_sha":"2".repeat(40),"package_digest":digest,
                "rules_abi":"v1","migration_scope":"none","rollback_safe":true,
                "signer_key_id":"test-release","signature":"A".repeat(86)},
                "mode":"forward","drain_receipt":digest}),
        ),
        (
            "apply-nodespec",
            json!({"nodespec_digest":digest,"expected_revision":digest}),
        ),
        (
            "provision-node",
            json!({"profile_id":"node","nodespec_digest":digest}),
        ),
        (
            "install-cert",
            json!({"certificate_digest":digest,"spki_digest":digest}),
        ),
        (
            "clear-reconciliation",
            json!({"reconciliation_id":"incident","evidence_digest":digest}),
        ),
    ]
}

/// The public executor over the real machine, with no reachable database.
#[tokio::test]
async fn production_refuses_every_verb_at_the_installed_executor() -> Result<(), WireError> {
    let bench = Bench::new()?;
    let shape = state(&bench.directory.0, HostEnvironment::Test)?;
    let mut commands = Vec::new();
    for (verb, arguments) in verbs() {
        for environment in ["production", "test"] {
            for dry_run in [false, true] {
                let mut value = bench.draft(&shape, verb, arguments.clone(), dry_run)?;
                value["environment"] = json!(environment);
                commands.push((verb, bench.sign(value)?));
            }
        }
    }
    drop(shape);
    let target: RuntimeTarget = serde_json::from_value(json!({
        "world_id": Uuid::now_v7(), "channel_id": Uuid::now_v7(), "launch_binding": "launch-1"
    }))?;
    let root = NodeRoot::new(&["launch-1", "launch-2"])?;
    let mut executor = HostExecutor::open(
        HostEnvironment::Production,
        bench.directory.0.clone(),
        HostId::try_from(String::from("test-receipt"))?,
        SigningKey::from_bytes(&[17; 32]),
        target,
        root.store()?,
        PgPool::connect_lazy_with(sqlx::postgres::PgConnectOptions::new().socket("/nonexistent")),
    )?;
    for (verb, wire) in commands {
        let mut context = bench.authority.context();
        context.environment = HostEnvironment::Production;
        let outcome = executor.execute(&wire, context).await;
        assert!(
            matches!(outcome, Err(Refusal::Policy(ErrorCode::AdmForbidden))),
            "{verb}: {outcome:?}"
        );
    }
    assert!(executor.state.journal.entries.is_empty());
    assert_eq!(root.selected("launch")?, Path::new("../launches/launch-1"));
    Ok(())
}
