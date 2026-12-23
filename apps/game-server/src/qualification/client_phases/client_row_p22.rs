//! P22a-d client rows (Cyclopedia Bestiary and Bosstiary trackers) over live Sessions. Each
//! server reply, join snapshot and live push is compared with the durable tracker rows
//! (read-only SQL), recorded, and replayed through the native tracker panel in
//! `crates/client-ui/src/features/0197-cyclopedia-tracker/tests/e2e_p22.rs`.
use super::client_row_i17::{hex, write_capture};
use super::*;
use oteryn_dev_client::{DevClientSession, EntityKind, EntityRef, SessionEvent};
use oteryn_protocol_oteryn::attack::{AttackIntentDisposition, ChaseMode, FightModes};
use oteryn_protocol_oteryn::{CommandStatus, cyclopedia_tracker as tr};
use sqlx::Connection;

const RAT: &str = "oteryn:creature.rat";
const BOSS: &str = "oteryn:creature.ferumbras";
const UNKNOWN: &str = "oteryn:creature.invalid-ce2e";
/// The compiled Rat spawn road of P22d.full, one tile west of the spawn point.
const RAT_LANDING: TilePos = TilePos {
    x: 32490,
    y: 32169,
    floor: -7,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Row {
    /// P22a: Bestiary add, refused unknown race, remove.
    Membership,
    /// P22b: Bosstiary add and remove, gated on a credited kill.
    KillGate,
    /// P22c: the list survives a logout and a fresh admission.
    Persistence,
    /// P22d: a kill pushes the refreshed count to the open session.
    LiveRefresh,
}

impl Row {
    fn scenario(self) -> &'static str {
        match self {
            Self::Membership => "P22a.client",
            Self::KillGate => "P22b.client",
            Self::Persistence => "P22c.client",
            Self::LiveRefresh => "P22d.client",
        }
    }

    fn capture_file(self) -> &'static str {
        match self {
            Self::Membership => "p22a-exchanges.txt",
            Self::KillGate => "p22b-exchanges.txt",
            Self::Persistence => "p22c-exchanges.txt",
            Self::LiveRefresh => "p22d-exchanges.txt",
        }
    }
}

/// Tracked creature keys with their kill counts, ordered by key.
type Rows = Vec<(String, u32)>;

fn tracks(rows: &Rows, key: &str) -> bool {
    rows.iter().any(|(tracked, _)| tracked == key)
}

fn text(rows: &Rows) -> String {
    if rows.is_empty() {
        return "-".to_owned();
    }
    rows.iter()
        .map(|(key, count)| format!("{key}={count}"))
        .collect::<Vec<_>>()
        .join(",")
}

fn entries(snapshot: &tr::TrackerSnapshot) -> Rows {
    let mut rows: Rows = snapshot
        .entries
        .iter()
        .map(|entry| (entry.creature_key.clone(), entry.kill_count))
        .collect();
    rows.sort();
    rows
}

/// The server's own tracker listing (`cyclopedia_tracker.rs` `LIST`), read directly.
async fn durable(clients: &SeamClients<'_>, index: usize, boss: bool) -> TestResult<Rows> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT t.creature_key, COALESCE(b.kill_count, s.kill_count, 0)::bigint \
         FROM game_character_cyclopedia_tracker t \
         LEFT JOIN game_character_bestiary_progress b ON $2 = 1 AND b.character_id = t.character_id AND b.race_key = t.creature_key \
         LEFT JOIN game_character_bosstiary_progress s ON $2 = 2 AND s.character_id = t.character_id AND s.boss_key = t.creature_key \
         WHERE t.character_id = encode($1,'hex')::uuid AND t.tracker_kind = $2 ORDER BY t.creature_key LIMIT 100",
    )
    .bind(clients.characters[index].as_slice())
    .bind(if boss { 2_i16 } else { 1_i16 })
    .fetch_all(&mut database)
    .await?;
    let mut rows: Rows = rows
        .into_iter()
        .map(|(key, count)| Ok((key, u32::try_from(count)?)))
        .collect::<TestResult<_>>()?;
    rows.sort();
    Ok(rows)
}

/// One scripted player of the tracker: the durable row owner and the recorded exchanges.
struct Recorder<'a, 'b> {
    clients: &'a SeamClients<'b>,
    index: usize,
    log: String,
}

impl Recorder<'_, '_> {
    async fn connect(&self, tag: u8) -> TestResult<DevClientSession> {
        let supported = world_join_capabilities(&[tr::CAPABILITY_CYCLOPEDIA_TRACKER_V1], &[]);
        let client =
            connect_character_with_capabilities(self.clients, tag, self.index, &supported).await?;
        if !client
            .selected_capabilities()
            .contains(&tr::CAPABILITY_CYCLOPEDIA_TRACKER_V1)
        {
            return Err("step=admission;needed:capability-197".into());
        }
        Ok(client)
    }

    /// The join snapshot must list exactly the durable rows of both trackers.
    async fn join(
        &mut self,
        client: &mut DevClientSession,
        label: &str,
    ) -> TestResult<(Rows, Rows)> {
        let payload = client
            .session_mut()
            .gated_snapshot(tr::STATE_DOMAIN_CYCLOPEDIA_TRACKER)
            .ok_or_else(|| format!("step={label};observed=no-tracker-join-snapshot"))?
            .payload
            .clone();
        self.snapshot(label, &payload).await
    }

    async fn snapshot(&mut self, label: &str, payload: &[u8]) -> TestResult<(Rows, Rows)> {
        let (bestiary, bosstiary) = tr::decode_domain_snapshot(payload)
            .ok_or_else(|| format!("step={label};observed=undecodable-tracker-domain"))?;
        let observed = (entries(&bestiary), entries(&bosstiary));
        let truth = (
            durable(self.clients, self.index, false).await?,
            durable(self.clients, self.index, true).await?,
        );
        if observed != truth {
            return Err(
                format!("step={label};observed={observed:?};needed=durable:{truth:?}").into(),
            );
        }
        self.log.push_str(&format!(
            "snapshot {label} {} {} {}\n",
            hex(payload),
            text(&truth.0),
            text(&truth.1)
        ));
        Ok(truth)
    }

    /// Send one tracker command. An accepted reply must list the durable rows; a refused one must
    /// leave them unchanged.
    async fn command(
        &mut self,
        client: &mut DevClientSession,
        label: &str,
        boss: bool,
        intent: &str,
        key: &str,
        wanted: CommandStatus,
    ) -> TestResult<Rows> {
        let request = match intent {
            "read" => tr::TrackerRequest::Read,
            "add" | "remove" => tr::TrackerRequest::Change {
                action: if intent == "add" {
                    tr::TrackerAction::Add
                } else {
                    tr::TrackerAction::Remove
                },
                creature_key: key.to_owned(),
            },
            other => return Err(format!("unknown tracker intent {other}").into()),
        };
        let kind = if boss {
            tr::COMMAND_TYPE_BOSSTIARY_TRACKER
        } else {
            tr::COMMAND_TYPE_BESTIARY_TRACKER
        };
        let payload =
            tr::encode_request(&request).ok_or("step=encode;observed=request-not-encodable")?;
        let before = durable(self.clients, self.index, boss).await?;
        let reply = client
            .session_mut()
            .gated_command(tr::CAPABILITY_CYCLOPEDIA_TRACKER_V1, kind, &payload)
            .await?;
        if reply.status != wanted {
            return Err(
                format!("step={label};observed={:?};needed={wanted:?}", reply.status).into(),
            );
        }
        let rows = durable(self.clients, self.index, boss).await?;
        if wanted == CommandStatus::Accepted {
            let snapshot = tr::decode_snapshot(&reply.payload)
                .ok_or_else(|| format!("step={label};observed=undecodable-tracker-snapshot"))?;
            if snapshot.boss != boss || entries(&snapshot) != rows {
                return Err(format!(
                    "step={label};observed={:?};needed=durable:{rows:?}",
                    entries(&snapshot)
                )
                .into());
            }
        } else if rows != before {
            return Err(format!("step={label};observed=refusal-changed:{rows:?}").into());
        }
        self.log.push_str(&format!(
            "cmd {label} {} {intent} {key} {} {kind} {} {:?} {} {}\n",
            u8::from(boss),
            tr::CAPABILITY_CYCLOPEDIA_TRACKER_V1,
            hex(&payload),
            reply.status,
            if reply.payload.is_empty() {
                "-".to_owned()
            } else {
                hex(&reply.payload)
            },
            text(&rows)
        ));
        Ok(rows)
    }
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    let result = client.session_mut().logout().await?.result;
    if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("step=logout;observed={result:?}").into());
    }
    Ok(())
}

fn require(ok: bool, step: &str, observed: &Rows) -> TestResult {
    if ok {
        Ok(())
    } else {
        Err(format!("step={step};observed={observed:?}").into())
    }
}

/// A known start for a re-run; the reply is not judged.
async fn clear(client: &mut DevClientSession, boss: bool, key: &str) -> TestResult {
    let request = tr::TrackerRequest::Change {
        action: tr::TrackerAction::Remove,
        creature_key: key.to_owned(),
    };
    let kind = if boss {
        tr::COMMAND_TYPE_BOSSTIARY_TRACKER
    } else {
        tr::COMMAND_TYPE_BESTIARY_TRACKER
    };
    let payload =
        tr::encode_request(&request).ok_or("step=encode;observed=request-not-encodable")?;
    client
        .session_mut()
        .gated_command(tr::CAPABILITY_CYCLOPEDIA_TRACKER_V1, kind, &payload)
        .await?;
    Ok(())
}

async fn membership(recorder: &mut Recorder<'_, '_>) -> TestResult<String> {
    use CommandStatus::{Accepted, Rejected};
    let mut client = recorder.connect(0x6c).await?;
    clear(&mut client, false, RAT).await?;
    let rows = recorder
        .command(&mut client, "read-baseline", false, "read", "-", Accepted)
        .await?;
    require(!tracks(&rows, RAT), "read-baseline", &rows)?;
    let rows = recorder
        .command(&mut client, "add", false, "add", RAT, Accepted)
        .await?;
    require(tracks(&rows, RAT), "add", &rows)?;
    recorder
        .command(&mut client, "add-unknown", false, "add", UNKNOWN, Rejected)
        .await?;
    let rows = recorder
        .command(&mut client, "read", false, "read", "-", Accepted)
        .await?;
    require(tracks(&rows, RAT) && !tracks(&rows, UNKNOWN), "read", &rows)?;
    let rows = recorder
        .command(&mut client, "remove", false, "remove", RAT, Accepted)
        .await?;
    require(!tracks(&rows, RAT), "remove", &rows)?;
    let rows = recorder
        .command(
            &mut client,
            "read-after-remove",
            false,
            "read",
            "-",
            Accepted,
        )
        .await?;
    require(!tracks(&rows, RAT), "read-after-remove", &rows)?;
    logout(&mut client).await?;
    Ok("add-refusal-remove=pass".to_owned())
}

async fn persistence(recorder: &mut Recorder<'_, '_>) -> TestResult<String> {
    use CommandStatus::{Accepted, Rejected};
    let mut client = recorder.connect(0x6d).await?;
    let first = client.join_snapshot().game_session_id;
    clear(&mut client, false, RAT).await?;
    let rows = recorder
        .command(&mut client, "add", false, "add", RAT, Accepted)
        .await?;
    require(tracks(&rows, RAT), "add", &rows)?;
    logout(&mut client).await?;

    let mut client = recorder.connect(0x6e).await?;
    let second = client.join_snapshot().game_session_id;
    if second == first {
        return Err("step=relog;observed=reused-session".into());
    }
    let (bestiary, _) = recorder.join(&mut client, "relog").await?;
    require(tracks(&bestiary, RAT), "relog", &bestiary)?;
    recorder
        .command(&mut client, "add-unknown", false, "add", UNKNOWN, Rejected)
        .await?;
    let rows = recorder
        .command(&mut client, "read", false, "read", "-", Accepted)
        .await?;
    require(tracks(&rows, RAT), "read", &rows)?;
    let rows = recorder
        .command(&mut client, "remove", false, "remove", RAT, Accepted)
        .await?;
    require(!tracks(&rows, RAT), "remove", &rows)?;
    logout(&mut client).await?;

    let mut client = recorder.connect(0x6f).await?;
    if client.join_snapshot().game_session_id == second {
        return Err("step=relog-after-remove;observed=reused-session".into());
    }
    let (bestiary, _) = recorder.join(&mut client, "relog-after-remove").await?;
    require(!tracks(&bestiary, RAT), "relog-after-remove", &bestiary)?;
    logout(&mut client).await?;
    Ok("persisted-across-login=pass".to_owned())
}

async fn kill_gate(recorder: &mut Recorder<'_, '_>) -> TestResult<String> {
    use CommandStatus::{Accepted, Rejected};
    let mut database = sqlx::PgConnection::connect(recorder.clients.url).await?;
    let credited: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_bosstiary_progress \
         WHERE character_id=encode($1,'hex')::uuid AND boss_key=$2 AND kill_count::bigint > 0",
    )
    .bind(recorder.clients.characters[recorder.index].as_slice())
    .bind(BOSS)
    .fetch_one(&mut database)
    .await?;
    database.close().await?;

    let mut client = recorder.connect(0x70).await?;
    clear(&mut client, true, BOSS).await?;
    let rows = recorder
        .command(&mut client, "read-baseline", true, "read", "-", Accepted)
        .await?;
    require(!tracks(&rows, BOSS), "read-baseline", &rows)?;
    let wanted = if credited > 0 { Accepted } else { Rejected };
    let rows = recorder
        .command(&mut client, "add", true, "add", BOSS, wanted)
        .await?;
    if credited == 0 {
        require(!tracks(&rows, BOSS), "add", &rows)?;
        logout(&mut client).await?;
        // The refusal half is proven; the accepted half has no node route to a credited kill.
        return Err(format!(
            "step=boss-add;observed=Rejected;needed:credited-kill-of-{BOSS}-has-no-node-boot-route"
        )
        .into());
    }
    require(tracks(&rows, BOSS), "add", &rows)?;
    logout(&mut client).await?;

    let mut client = recorder.connect(0x71).await?;
    let (_, bosses) = recorder.join(&mut client, "relog").await?;
    require(tracks(&bosses, BOSS), "relog", &bosses)?;
    let rows = recorder
        .command(&mut client, "remove", true, "remove", BOSS, Accepted)
        .await?;
    require(!tracks(&rows, BOSS), "remove", &rows)?;
    logout(&mut client).await?;
    Ok("kill-gated-add-remove=pass".to_owned())
}

/// Attack one visible Rat and return the tracker push that shows its credited kill.
async fn kill_rat(client: &mut DevClientSession) -> TestResult<Vec<u8>> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(180);
    verdict::Harness::global().bounded_wait(deadline, "p22d-client-rat-kill");
    let modes = FightModes {
        chase: ChaseMode::Chase,
        ..FightModes::DEFAULT
    };
    let mode = client.session_mut().set_fight_modes(&modes).await?;
    if mode.disposition != AttackIntentDisposition::Ok {
        return Err(format!("step=chase-mode;observed={:?}", mode.disposition).into());
    }
    let mut attacked: Option<EntityRef> = None;
    loop {
        for event in client.take_events() {
            let SessionEvent::GatedSnapshotReplaced(delta) = event else {
                continue;
            };
            if delta.value.domain_id != tr::STATE_DOMAIN_CYCLOPEDIA_TRACKER {
                continue;
            }
            let (bestiary, _) = tr::decode_domain_snapshot(&delta.value.payload)
                .ok_or("step=live-refresh;observed=undecodable-domain")?;
            let count = entries(&bestiary)
                .into_iter()
                .find_map(|(key, count)| (key == RAT).then_some(count));
            match count {
                Some(0) => {}
                Some(1) if attacked.is_some() => return Ok(delta.value.payload),
                other => {
                    return Err(format!("step=live-refresh;observed=count:{other:?}").into());
                }
            }
        }
        // One target only: a second kill would make the count two.
        if attacked.is_none() {
            let at = tile(client.world_spatial().actor_position)?;
            let target = client.world_entities().and_then(|view| {
                view.iter()
                    .filter(|entity| {
                        entity.kind == EntityKind::Creature
                            && entity
                                .display_name
                                .is_some_and(|name| name.as_str() == Ok("Rat"))
                    })
                    .filter_map(|entity| {
                        let position = tile(entity.position).ok()?;
                        Some((
                            position.x.abs_diff(at.x).max(position.y.abs_diff(at.y)),
                            entity.entity,
                        ))
                    })
                    .min_by_key(|(range, _)| *range)
                    .map(|(_, entity)| entity)
            });
            if let Some(target) = target {
                let attack = client.session_mut().attack_target(Some(&target)).await?;
                if attack.disposition == AttackIntentDisposition::Ok {
                    attacked = Some(target);
                }
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "step=live-refresh;observed=no-push;attacked={}",
                attacked.is_some()
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
    }
}

async fn rat_progress(clients: &SeamClients<'_>, index: usize) -> TestResult<i64> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_scalar(
        "SELECT COALESCE((SELECT kill_count::bigint FROM game_character_bestiary_progress \
         WHERE character_id=encode($1,'hex')::uuid AND race_key=$2), 0)",
    )
    .bind(clients.characters[index].as_slice())
    .bind(RAT)
    .fetch_one(&mut database)
    .await?)
}

/// Level the row's own Sorcerer and release it on the Rat road.
async fn prepare_hunter(clients: &SeamClients<'_>) -> TestResult {
    character_prep::declare_seeded(
        "P22d.client",
        "sorcerer-build,rat-road-placement",
        "leveling and the walk are not the mechanic under test",
    );
    let mut client = connect_character(clients, 0x72, 0).await?;
    request_fixture_control(
        uuid_text(client.join_snapshot().game_session_id.as_bytes()),
        "--profile",
        "sorcerer".to_owned(),
    )
    .await?;
    logout(&mut client).await?;
    drop(client);
    character_prep::place_released_character(clients, 0, "P22d.client", RAT_LANDING, "rat-road")
        .await
}

async fn live_refresh(recorder: &mut Recorder<'_, '_>) -> TestResult<String> {
    let mut client = recorder.connect(0x73).await?;
    if rat_progress(recorder.clients, recorder.index).await? != 0 {
        return Err("step=precondition;observed=rat-already-killed;needed:fresh-character".into());
    }
    let observed = tracked_kill(recorder, &mut client).await;
    // The World keeps a dropped connection's character in the fight; the next row would meet it.
    let left = full_row_p05::logout_after_combat(&mut client).await;
    observed?;
    left?;
    drop(client);
    wait_character_released(recorder.clients, recorder.index).await?;

    let mut client = recorder.connect(0x74).await?;
    let (bestiary, _) = recorder.join(&mut client, "relog").await?;
    require(bestiary == [(RAT.to_owned(), 1)], "relog", &bestiary)?;
    logout(&mut client).await?;
    Ok("kill-push-count-1=pass".to_owned())
}

/// The tracked kill: the push after it, the durable count and a read all say one.
async fn tracked_kill(
    recorder: &mut Recorder<'_, '_>,
    client: &mut DevClientSession,
) -> TestResult {
    use CommandStatus::Accepted;
    let (bestiary, _) = recorder.join(client, "join-before").await?;
    require(bestiary.is_empty(), "join-before", &bestiary)?;
    let rows = recorder
        .command(client, "add", false, "add", RAT, Accepted)
        .await?;
    require(rows == [(RAT.to_owned(), 0)], "add", &rows)?;

    let pushed = kill_rat(client).await?;
    if rat_progress(recorder.clients, recorder.index).await? != 1 {
        return Err("step=live-refresh;observed=durable-kill-count-not-1".into());
    }
    let (bestiary, _) = recorder.snapshot("live", &pushed).await?;
    require(bestiary == [(RAT.to_owned(), 1)], "live", &bestiary)?;
    let rows = recorder
        .command(client, "read", false, "read", "-", Accepted)
        .await?;
    require(rows == [(RAT.to_owned(), 1)], "read", &rows)
}

async fn journey(clients: &SeamClients<'_>, row: Row) -> TestResult<String> {
    let identity;
    let owned;
    let (clients, index) = if row == Row::LiveRefresh {
        identity = character_prep::dedicated_character(clients, "NODE_BOOT_P22D_CLIENT_ACCOUNT").await?;
        owned = identity.clients(clients);
        prepare_hunter(&owned).await?;
        (&owned, 0)
    } else {
        (clients, 1)
    };
    let mut recorder = Recorder {
        clients,
        index,
        log: String::new(),
    };
    let result = match row {
        Row::Membership => membership(&mut recorder).await,
        Row::KillGate => kill_gate(&mut recorder).await,
        Row::Persistence => persistence(&mut recorder).await,
        Row::LiveRefresh => live_refresh(&mut recorder).await,
    };
    write_capture(row.capture_file(), &recorder.log)?;
    result
}

pub(super) async fn run_row(clients: &SeamClients<'_>, row: Row) {
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(
        Duration::from_secs(300),
        verdict::observe(journey(clients, row)),
    )
    .await;
    let (status, detail) = match result {
        Ok(Ok(detail)) => ("PASS", detail),
        Ok(Err(error)) => ("FAIL", error.to_string()),
        Err(_) => ("FAIL", "step=journey;observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario={} status={status} seconds={:.3} evidence={}",
        row.scenario(),
        started.elapsed().as_secs_f64(),
        detail.split_whitespace().collect::<Vec<_>>().join("-")
    ));
}
