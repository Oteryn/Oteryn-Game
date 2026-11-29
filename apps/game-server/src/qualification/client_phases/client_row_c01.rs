//! C01 records the server stream and replays it through the native Session.
use super::*;
use oteryn_dev_client::SessionEvent;
use oteryn_dev_client::native_session::{Admission, Session, SessionStream};
use oteryn_protocol_oteryn::attack::{
    self, ActorCombatState, AttackIntentDisposition, ChaseMode, FightModes,
};
use sha2::{Digest, Sha256};
use std::io::{self, Write};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Mutex;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

const MAX_CAPTURE_BYTES: usize = 8 * 1024 * 1024;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::observe(capture(clients)).await {
        Ok(()) => evidence("C01_CAPTURE_READY"),
        Err(error) => evidence(&format!(
            "SEAM_EVIDENCE e2e_all scenario=C01.client status=FAIL evidence={error}"
        )),
    }
}

// Allocate atomically with owner-only permissions beneath this invocation's evidence root.
fn fresh_capture_directory(parent: &Path) -> TestResult<PathBuf> {
    let parent = parent.canonicalize()?;
    let output = std::process::Command::new("mktemp")
        .arg("-d")
        .arg(parent.join("q-c01-wire.XXXXXX"))
        .output()?;
    if !output.status.success() {
        return Err("C01 could not allocate a fresh capture directory".into());
    }
    Ok(PathBuf::from(
        std::str::from_utf8(&output.stdout)?.trim_end(),
    ))
}

async fn capture(clients: &SeamClients<'_>) -> TestResult {
    let index = 1;
    wait_character_released(clients, index).await?;
    let (live, live_capacity) =
        verdict::indexed_timeout(Duration::from_secs(20), capture_wire(clients, index))
            .await
            .map_err(|_| "C01 live and replay wire deadline")??;
    let mut fresh = verdict::indexed_timeout(Duration::from_secs(20), connect_world(clients, 0xc2))
        .await
        .map_err(|_| "C01 fresh admission wire deadline")??;
    if fresh.join_snapshot().game_session_id == live.session {
        return Err("C01 relog reused the live session".into());
    }
    check_idle_baseline(fresh.session_mut())?;
    let committed = capacity_baseline(clients, index).await?;
    if committed != live_capacity {
        return Err("C01 committed capacity or carried weight changed across relog".into());
    }
    let expected = oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity::from_carried(
        committed.0,
        committed.1,
    )
    .ok_or("C01 invalid relog capacity")?;
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let mut observed = false;
            for event in fresh.take_events() {
                verify_no_collateral(&event)?;
                if let SessionEvent::InventoryCapacity(delta) = event {
                    if delta.value != expected {
                        return Err(format!(
                            "C01 relog capacity {:?}, expected {expected:?}",
                            delta.value
                        )
                        .into());
                    }
                    observed = true;
                }
            }
            if observed {
                return Ok::<(), Box<dyn std::error::Error>>(());
            }
            fresh.service_liveness(Duration::from_millis(20)).await?;
        }
    })
    .await??;
    harness_support::asserted_logout(&mut fresh, clients.url).await?;
    evidence(&format!(
        "C01_RELOG fresh_session=true chase=stand target=none in_fight=false capacity={expected:?} carried={}",
        committed.1
    ));
    Ok(())
}

/// Read the qualification character's committed roots and all carried descendants.
async fn capacity_baseline(clients: &SeamClients<'_>, index: usize) -> TestResult<(u64, u64)> {
    use sqlx::Connection;

    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let mut tx = database.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .execute(&mut *tx)
        .await?;
    let character = clients.characters[index].as_slice();
    let (level, vocation): (i64, String) = sqlx::query_as(
        "SELECT p.level, COALESCE(b.vocation, 'none')
         FROM game_character_progression_state p LEFT JOIN game_character_build_state b USING (character_id)
         WHERE p.character_id = encode($1,'hex')::uuid",
    ).bind(character).fetch_one(&mut *tx).await?;
    let level = u64::try_from(level)?;
    if level == 0 {
        return Err("C01 capacity baseline has level zero".into());
    }
    // TibiaWiki Formulae and the D1199 Global 600 oz base. The
    // no-vocation profile is the D1230l Global 600 oz at level 2 curve.
    let capacity = match vocation.as_str() {
        "none" => 56_000 + level * 2_000,
        "sorcerer" => 59_000 + level * 1_000,
        _ => return Err(format!("unsupported C01 capacity fixture vocation {vocation}").into()),
    };
    let rows: Vec<(String, String, i64)> = sqlx::query_as(
        "WITH RECURSIVE carried(id) AS (
           (SELECT item_instance_id FROM game_item_container_slots WHERE character_id=encode($1,'hex')::uuid
           UNION SELECT item_instance_id FROM game_character_equipment_slots WHERE character_id=encode($1,'hex')::uuid
           UNION SELECT n.item_instance_id FROM game_item_character_inbox_locations p
             JOIN game_item_instances pouch ON pouch.item_instance_id=p.item_instance_id
             JOIN game_item_nested_entries n ON n.parent_item_instance_id=p.item_instance_id
             WHERE p.character_id=encode($1,'hex')::uuid AND p.world_id=encode($2,'hex')::uuid
               AND pouch.definition_production_key='oteryn:item.tibia.i23721')
           UNION
           SELECT e.item_instance_id FROM carried c JOIN (
             SELECT item_instance_id,parent_item_instance_id FROM game_item_container_entries
             UNION ALL SELECT item_instance_id,parent_item_instance_id FROM game_item_nested_entries
           ) e ON e.parent_item_instance_id=c.id
         )
         SELECT definition_production_key, definition_revision_ref, quantity::bigint
         FROM carried JOIN game_item_instances i ON i.item_instance_id=carried.id
         WHERE i.world_id=encode($2,'hex')::uuid AND lifecycle=1",
    ).bind(character).bind(clients.world.as_slice()).fetch_all(&mut *tx).await?;
    tx.rollback().await?;
    let mut carried = 0_u64;
    for (key, revision, quantity) in rows {
        let weight = global_weight(&key, &revision)
            .ok_or_else(|| format!("C01 Global weight is not pinned for {key}/{revision}"))?;
        carried = carried
            .checked_add(weight.checked_mul(u64::try_from(quantity)?).ok_or("C01 item weight overflow")?)
            .ok_or("C01 carried weight overflow")?;
    }
    evidence(&format!(
        "FIXTURE row=C01.client vocation={vocation} level={level} capacity={capacity} carried={carried}"
    ));
    Ok((capacity, carried))
}

// Current Global item weights in hundredths of an ounce for the Newhaven
// Sorcerer kit and the unvocationed backpack. Gold Coin is 0.01 oz since
// 15.12.c7d92c (TibiaWiki Gold Coin, Platinum Coin and Crystal Coin).
fn global_weight(key: &str, revision: &str) -> Option<u64> {
    if revision != "definition-r1" {
        return None;
    }
    Some(match key.strip_prefix("oteryn:item.tibia.i")? {
        "266" | "268" => 270,            // Health and mana potions
        "2854" | "3003" | "3559" => 1800, // Backpack, rope and leather legs
        "3031" => 1,
        "3035" | "3043" => 10,
        "3355" => 2200, // Leather helmet
        "3457" => 3500, // Shovel
        "3552" => 900,  // Leather boots
        "3561" => 2400, // Jacket
        "3578" => 520,  // Fish
        "21348" => 1500, // Scorcher
        "21351" => 210,  // Light stone shower rune
        "21400" => 1400, // Spellbook of the novice
        "34017" => 500, // Lit torch
        _ => return None,
    })
}

async fn verify_capacity_transcript(mut wire: &[u8], capacity: u64, carried: u64) -> TestResult {
    use oteryn_protocol_oteryn::{
        MessageType, decode_server_accepted, decode_state_delta, decode_wire_envelope,
    };
    let accepted = oteryn_dev_client::native_session::read_frame(&mut wire).await?;
    let accepted = decode_server_accepted(decode_wire_envelope(&accepted)?.payload())?;
    let expected = oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity::from_carried(
        capacity, carried,
    )
    .ok_or("C01 invalid committed capacity")?;
    let mut audit = harness_support::CapacityAssertions::new(
        &accepted.selected_capabilities,
        expected,
        carried,
        accepted.current_server_sequence + 1,
    )?;
    while !wire.is_empty() {
        let frame = oteryn_dev_client::native_session::read_frame(&mut wire).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::StateDelta {
            audit.observe_delta(
                decode_state_delta(envelope.payload())?,
                envelope.server_sequence(),
                &mut None,
            )?;
        }
    }
    audit.require_initial_publication()?;
    evidence(&format!(
        "C01_CAPACITY committed={expected:?} carried={carried}"
    ));
    Ok(())
}

async fn capture_wire(
    clients: &SeamClients<'_>,
    index: usize,
) -> TestResult<(Observation, (u64, u64))> {
    let parent = PathBuf::from(required("E2E_ALL_CAPTURE_DIR")?);
    let directory = fresh_capture_directory(&parent)?;
    let path = directory.join("c01-server-stream.bin");
    evidence(&format!("C01_CAPTURE directory={}", directory.display()));
    let token = if requires_platform_grant(&clients.accounts[index]) {
        platform_row_grant(clients, index).await?
    } else {
        let generation = platform_generation(clients.descriptor, &clients.accounts[index]).await?;
        let (nonce, attempt) = fresh_grant_material(0xc1)?;
        let grant = Grant {
            signing: clients.signing,
            key_id: clients.key_id,
            account_id: &clients.accounts[index],
            character_id: clients.characters[index],
            world_id: clients.world,
            channel_id: clients.channel,
            security_generation: generation,
            scope_generation: clients.scope_generation,
            nonce,
            attempt,
        };
        sign_grant(&grant, now_seconds()?)
    };
    let tcp = tokio::net::TcpStream::connect(clients.address).await?;
    let tls = connector(clients.certificate, &EXACT)?
        .connect(ServerName::try_from("localhost")?, tcp)
        .await?;
    if tls.get_ref().1.alpn_protocol() != EXACT.alpn {
        return Err("C01 gameplay ALPN absent".into());
    }
    let admission = Admission {
        appearance_items: None,
        schema_revision: 1,
        character_id: crate::foundation::CharacterId::decode(&clients.characters[index])?,
        admission_material: token.as_bytes(),
        client_build_id: "oteryn-dev-client/world-qualification",
        supported_capabilities: &[4, 6, 11, 12, 14, 15, 17, 18, 21, 30, 508],
        deadline: Duration::from_secs(20),
    };
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    let bytes = Arc::new(Mutex::new(Vec::new()));
    let boundary = || Ok(bytes.lock().map_err(|_| "C01 capture lock poisoned")?.len());
    let live = observe(
        RecordingStream {
            stream: tls,
            bytes: Arc::clone(&bytes),
        },
        admission,
        Some(clients.url),
        boundary,
        boundary,
    )
    .await?;
    file.write_all(&bytes.lock().map_err(|_| "C01 capture lock poisoned")?)?;
    drop(file);

    let captured = std::fs::read(&path)?;
    let (capacity, carried) = capacity_baseline(clients, index).await?;
    verify_capacity_transcript(&captured, capacity, carried).await?;
    verify_transcript_consumed(
        bytes
            .lock()
            .map_err(|_| "C01 capture lock poisoned")?
            .as_slice(),
        &captured,
    )?;
    let replay = replay_live_combat_stream(&captured, admission, live.logout_offset).await?;
    if replay != live {
        return Err(
            "C01 replay session, admission bytes or combat sequence differ from live".into(),
        );
    }
    evidence(&format!(
        "C01_REPLAY test=replay_live_combat_stream session={:?} result_sequence={} delta_sequence={} logout_sequence={}",
        live.session, live.result_sequence, live.delta_sequence, live.logout_sequence
    ));
    let mut manifest = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(parent.join("c01.capture"))?;
    writeln!(manifest, "{}", path.display())?;
    let hex = |bytes: &[u8]| bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
    let character = hex(&clients.characters[index]);
    let session = hex(live.session.as_bytes());
    writeln!(manifest, "{character}\n{session}")?;
    writeln!(manifest, "{}", live.command_offset)?;
    writeln!(manifest, "{}", live.logout_offset)?;
    writeln!(manifest, "{} {}", live.command_id, live.logout_id)?;
    writeln!(manifest, "{} {} {}", live.result_sequence, live.delta_sequence, live.logout_sequence)?;
    for byte in Sha256::digest(&captured) {
        write!(manifest, "{byte:02x}")?;
    }
    writeln!(manifest)?;
    evidence(&format!("C01_CAPTURE_ADMISSION {character} {session}"));
    Ok((live, (capacity, carried)))
}

#[derive(PartialEq, Eq)]
struct Observation {
    session: oteryn_protocol_oteryn::GameSessionId,
    snapshot: Vec<u8>,
    command_id: u64,
    logout_id: u64,
    result_sequence: u64,
    delta_sequence: u64,
    logout_sequence: u64,
    command_offset: usize,
    logout_offset: usize,
}

fn check_idle_baseline(stream: &Session<impl SessionStream>) -> TestResult<()> {
    let initial = idle_baseline();
    if stream.combat_state() != Some(&initial) {
        return Err("C01 admission did not install the idle combat baseline".into());
    }
    Ok(())
}

fn idle_baseline() -> ActorCombatState {
    ActorCombatState {
        target: None,
        modes: FightModes::DEFAULT,
        in_fight: false,
    }
}

async fn observe<S: SessionStream>(
    stream: S,
    admission: Admission<'_>,
    live_database: Option<&str>,
    before_command: impl FnOnce() -> TestResult<usize>,
    before_logout: impl FnOnce() -> TestResult<usize>,
) -> TestResult<Observation> {
    let mut session = Session::admit(stream, admission).await?;
    let snapshot = session
        .admission_snapshot(attack::STATE_DOMAIN_ACTOR_COMBAT_STATE)
        .ok_or("domain-10 combat admission snapshot absent")?;
    if snapshot.snapshot_type != attack::SNAPSHOT_TYPE_ACTOR_COMBAT_STATE_V1 {
        return Err("C01 unexpected combat admission snapshot type".into());
    }
    check_idle_baseline(&session)?;
    let revision = snapshot.revision;
    let snapshot = snapshot.payload.clone();
    let expected = ActorCombatState {
        modes: FightModes {
            chase: ChaseMode::Chase,
            ..FightModes::DEFAULT
        },
        ..idle_baseline()
    };
    let command_offset = before_command()?;
    let reply = session.set_fight_modes(&expected.modes).await?;
    if reply.disposition != AttackIntentDisposition::Ok {
        return Err(format!("fight/chase command refused: {reply:?}").into());
    }

    let delta_sequence = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let events = session.take_events();
            if let Some(sequence) = verify_combat_batch(
                events,
                session.combat_state(),
                reply.result_server_sequence,
                revision,
                expected,
            )? {
                return Ok::<_, Box<dyn std::error::Error>>(sequence);
            }
            session.service_liveness(Duration::from_millis(20)).await?;
        }
    })
    .await
    .map_err(|_| "fight/chase domain-10 delta absent")??;
    let logout_offset = before_logout()?;
    let logout = if let Some(url) = live_database {
        harness_support::asserted_session_logout(&mut session, url).await?
    } else {
        session.logout().await?
    };
    if logout.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("C01 clean logout refused: {logout:?}").into());
    }
    if !session.take_duplicate_outcomes().is_empty() {
        return Err("C01 unexpected duplicate command outcome".into());
    }
    verify_logout_combat(session.take_events(), session.combat_state(), expected)?;
    let logout_sequence = logout.result_server_sequence;
    if live_database.is_none() {
        session.drain_through_logout(logout).await?;
    }
    Ok(Observation {
        session: session.join_snapshot().game_session_id,
        snapshot,
        command_id: reply.command_id,
        logout_id: logout.command_id,
        result_sequence: reply.result_server_sequence,
        delta_sequence,
        logout_sequence,
        command_offset,
        logout_offset,
    })
}

fn verify_logout_combat(
    events: impl IntoIterator<Item = SessionEvent>,
    installed: Option<&ActorCombatState>,
    expected: ActorCombatState,
) -> TestResult {
    for event in events {
        verify_no_collateral(&event)?;
        if let SessionEvent::ActorCombatState(delta) = event {
            return Err(format!("C01 unexpected combat delta before logout: {delta:?}").into());
        }
    }
    if installed != Some(&expected) {
        return Err("C01 combat state changed before logout".into());
    }
    Ok(())
}

fn verify_combat_batch(
    events: impl IntoIterator<Item = SessionEvent>,
    installed: Option<&ActorCombatState>,
    result_sequence: u64,
    admission_revision: u64,
    expected: ActorCombatState,
) -> TestResult<Option<u64>> {
    let mut first = None;
    for event in events {
        verify_no_collateral(&event)?;
        if let SessionEvent::ActorCombatState(delta) = event {
            if delta.server_sequence <= result_sequence
                || delta.value != expected
                || first.is_some()
                || delta.base_revision != admission_revision
            {
                return Err(format!("C01 conflicting post-result combat delta: {delta:?}").into());
            }
            first = Some(delta.server_sequence);
        }
    }
    if first.is_some() && installed != Some(&expected) {
        return Err("C01 installed combat state differs from expected".into());
    }
    Ok(first)
}

fn verify_no_collateral(event: &SessionEvent) -> TestResult {
    use oteryn_protocol_oteryn::container_tree::STATE_DOMAIN_CONTAINER_VIEWS;
    use oteryn_protocol_oteryn::item_view::{
        STATE_DOMAIN_CHARACTER_INVENTORY, STATE_DOMAIN_OPEN_CONTAINER,
    };

    if matches!(
        event.domain_id(),
        STATE_DOMAIN_CHARACTER_INVENTORY
            | STATE_DOMAIN_OPEN_CONTAINER
            | STATE_DOMAIN_CONTAINER_VIEWS
    ) || matches!(event, SessionEvent::AchievementEarned(_))
    {
        return Err(format!(
            "C01 unexpected collateral update in domain {}",
            event.domain_id()
        )
        .into());
    }
    Ok(())
}

async fn replay_live_combat_stream(
    bytes: &[u8],
    admission: Admission<'_>,
    logout_offset: usize,
) -> TestResult<Observation> {
    if bytes.is_empty() || bytes.len() > MAX_CAPTURE_BYTES {
        return Err("C01 replay transcript outside capture bounds".into());
    }
    let (before_logout, after_logout) = bytes
        .split_at_checked(logout_offset)
        .filter(|(before, after)| !before.is_empty() && !after.is_empty())
        .ok_or("C01 missing recorded logout boundary")?;
    let (client, mut peer) = tokio::io::duplex(bytes.len());
    peer.write_all(before_logout).await?;
    // In live traffic the logout reply cannot reach the idle reader. Expose
    // exactly the recorded suffix when the replay reaches the same boundary.
    let (ready, start_logout) = tokio::sync::oneshot::channel();
    let consumed = Arc::new(Mutex::new(Vec::new()));
    let replay = observe(
        RecordingStream {
            stream: client,
            bytes: Arc::clone(&consumed),
        },
        admission,
        None,
        || {
            Ok(consumed
                .lock()
                .map_err(|_| "C01 replay lock poisoned")?
                .len())
        },
        || {
            verify_transcript_consumed(
                before_logout,
                consumed
                    .lock()
                    .map_err(|_| "C01 replay lock poisoned")?
                    .as_slice(),
            )?;
            ready
                .send(())
                .map_err(|_| "C01 replay lost logout writer")?;
            Ok(logout_offset)
        },
    );
    let logout_writer = async move {
        start_logout
            .await
            .map_err(|_| "C01 replay did not reach logout")?;
        peer.write_all(after_logout).await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (result, ()) = tokio::try_join!(replay, logout_writer)?;
    verify_transcript_consumed(
        bytes,
        consumed
            .lock()
            .map_err(|_| "C01 replay lock poisoned")?
            .as_slice(),
    )?;
    Ok(result)
}

fn verify_transcript_consumed(captured: &[u8], consumed: &[u8]) -> TestResult {
    if captured != consumed {
        return Err("C01 replay did not consume the exact transcript".into());
    }
    Ok(())
}

struct RecordingStream<S> {
    stream: S,
    bytes: Arc<Mutex<Vec<u8>>>,
}

impl<S: AsyncRead + Unpin> AsyncRead for RecordingStream<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let start = buffer.filled().len();
        match Pin::new(&mut this.stream).poll_read(cx, buffer) {
            Poll::Ready(Ok(())) => {
                let mut bytes = this
                    .bytes
                    .lock()
                    .map_err(|_| io::Error::other("C01 capture lock poisoned"))?;
                let read = &buffer.filled()[start..];
                if read.len() > MAX_CAPTURE_BYTES - bytes.len() {
                    return Poll::Ready(Err(io::Error::other("C01 capture limit exceeded")));
                }
                bytes.extend_from_slice(read);
                Poll::Ready(Ok(()))
            }
            outcome => outcome,
        }
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for RecordingStream<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.get_mut().stream).poll_write(cx, bytes)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().stream).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().stream).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_protocol_oteryn::attack::FightMode;

    #[test]
    fn creates_two_independent_directories() -> TestResult {
        let parent = std::env::temp_dir();
        let first = fresh_capture_directory(&parent)?;
        let second = fresh_capture_directory(&parent)?;
        assert_ne!(first, second);
        std::fs::write(first.join("c01-server-stream.bin"), b"prior capture")?;
        assert!(!second.join("c01-server-stream.bin").exists());
        std::fs::remove_dir_all(first)?;
        std::fs::remove_dir(second)?;
        Ok(())
    }

    #[test]
    fn rejects_later_conflict_and_wrong_installed_state() -> TestResult {
        use oteryn_dev_client::native_session::AppliedDelta;

        let initial = idle_baseline();
        let mut expected = initial;
        expected.modes.chase = ChaseMode::Chase;
        let event = |server_sequence, base_revision, value| {
            SessionEvent::ActorCombatState(AppliedDelta {
                server_sequence,
                base_revision,
                new_revision: base_revision + 1,
                value,
            })
        };
        assert_eq!(
            verify_combat_batch([event(3, 1, expected)], Some(&expected), 1, 1, expected)?,
            Some(3)
        );
        assert!(
            verify_combat_batch(
                [event(3, 1, expected), event(4, 2, initial)],
                Some(&initial),
                1,
                1,
                expected,
            )
            .is_err()
        );
        assert!(
            verify_combat_batch(
                [
                    event(3, 1, expected),
                    event(4, 2, initial),
                    event(5, 3, expected)
                ],
                Some(&expected),
                1,
                1,
                expected,
            )
            .is_err()
        );
        assert!(
            verify_combat_batch([event(3, 1, expected)], Some(&initial), 1, 1, expected).is_err()
        );
        assert!(
            verify_combat_batch(
                [event(1, 1, initial), event(3, 2, expected)],
                Some(&expected),
                2,
                2,
                expected,
            )
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn rejects_duplicate_combat_publication() {
        use oteryn_dev_client::native_session::AppliedDelta;

        let expected = idle_baseline();
        let delta = |server_sequence, base_revision| {
            SessionEvent::ActorCombatState(AppliedDelta {
                server_sequence,
                base_revision,
                new_revision: base_revision + 1,
                value: expected,
            })
        };
        assert!(
            verify_combat_batch([delta(3, 1), delta(4, 2)], Some(&expected), 2, 1, expected,)
                .is_err()
        );
        assert!(verify_logout_combat([delta(4, 2)], Some(&expected), expected).is_err());
    }

    #[test]
    fn logout_rejects_conflict_even_when_later_event_restores_expected() {
        use oteryn_dev_client::native_session::AppliedDelta;

        let idle = idle_baseline();
        let mut expected = idle;
        expected.modes.fight_mode = FightMode::Offensive;
        expected.modes.chase = ChaseMode::Chase;
        let event = |sequence, value| {
            SessionEvent::ActorCombatState(AppliedDelta {
                server_sequence: sequence,
                base_revision: sequence - 1,
                new_revision: sequence,
                value,
            })
        };
        assert!(verify_logout_combat([], Some(&expected), expected).is_ok());
        assert!(
            verify_logout_combat(
                [event(4, idle), event(5, expected)],
                Some(&expected),
                expected
            )
            .is_err()
        );
        assert!(verify_logout_combat([], Some(&idle), expected).is_err());
        let mut ignored_stance = expected;
        ignored_stance.modes.fight_mode = FightMode::Balanced;
        assert!(
            verify_combat_batch(
                [event(2, ignored_stance)],
                Some(&ignored_stance),
                1,
                1,
                expected,
            )
            .is_err()
        );
    }

    #[test]
    fn rejects_collateral_snapshot_before_and_during_logout() {
        use oteryn_dev_client::native_session::{AppliedDelta, GatedSnapshot};
        use oteryn_protocol_oteryn::container_tree::STATE_DOMAIN_CONTAINER_VIEWS;

        let event = SessionEvent::GatedSnapshotReplaced(AppliedDelta {
            server_sequence: 4,
            base_revision: 1,
            new_revision: 2,
            value: GatedSnapshot {
                domain_id: STATE_DOMAIN_CONTAINER_VIEWS,
                snapshot_type: 1,
                revision: 2,
                payload: vec![1],
            },
        });
        let expected = idle_baseline();
        assert!(verify_combat_batch([event.clone()], Some(&expected), 1, 1, expected).is_err());
        assert!(verify_logout_combat([event], Some(&expected), expected).is_err());
    }

    #[test]
    fn replay_rejects_a_valid_prefix_with_an_unread_tail() {
        assert!(verify_transcript_consumed(b"admit delta logout", b"admit delta logout").is_ok());
        assert!(
            verify_transcript_consumed(b"admit delta logout extra", b"admit delta logout").is_err()
        );
    }

    #[tokio::test]
    async fn recording_preserves_inbound_fragments_without_client_bytes() -> TestResult {
        let (stream, mut peer) = tokio::io::duplex(64);
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let mut recording = RecordingStream {
            stream,
            bytes: Arc::clone(&bytes),
        };
        recording.write_all(b"client request").await?;
        peer.write_all(b"server frames").await?;
        let mut first = [0; 3];
        let mut rest = [0; 10];
        recording.read_exact(&mut first).await?;
        recording.read_exact(&mut rest).await?;
        assert_eq!(&first, b"ser");
        assert_eq!(&rest, b"ver frames");
        assert_eq!(
            &*bytes.lock().map_err(|_| "C01 capture lock poisoned")?,
            b"server frames"
        );
        Ok(())
    }
}
