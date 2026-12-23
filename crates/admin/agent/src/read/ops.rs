//! Agent-local, bounded diagnostic sources. No raw log messages leave this module.
use super::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    net::IpAddr,
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

const BUDGET: usize = 32 * 1024 * 1024;
const SCRAPE_BYTES: usize = 1024 * 1024;
const LOG_BYTES: u64 = 1024 * 1024;
pub(crate) static LOG_READER: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DiagnosticsConfig {
    #[serde(default)]
    pub metrics: Vec<MetricSource>,
    #[serde(default)]
    pub logs: Vec<LogSource>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MetricSource {
    pub node_id: String,
    pub world_id: Option<String>,
    pub url: String,
    pub series: Vec<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LogSource {
    pub node_id: String,
    pub world_id: String,
    pub path: PathBuf,
    pub tokens: Vec<String>,
}
impl DiagnosticsConfig {
    pub fn validate(&self) -> Result<(), WireError> {
        if self.metrics.len() > 64 || self.logs.len() > 64 {
            return Err("diagnostic node bound exceeded".into());
        }
        let mut allocation = 2 * SCRAPE_BYTES + 2 * LOG_BYTES as usize;
        let mut nodes = BTreeSet::new();
        for source in &self.metrics {
            let url = reqwest::Url::parse(&source.url)?;
            let loopback = url
                .host_str()
                .and_then(|host| host.parse::<IpAddr>().ok())
                .is_some_and(|ip| ip.is_loopback());
            if !loopback
                || url.scheme() != "http"
                || url.path() != "/metrics"
                || !url.username().is_empty()
                || url.password().is_some()
                || url.query().is_some()
                || url.fragment().is_some()
                || source.url.len() > 256
                || source.node_id.len() > 128
                || source.world_id.as_ref().is_some_and(|w| w.len() > 128)
                || !nodes.insert(&source.node_id)
                || source.series.is_empty()
                || source.series.len() > 32
            {
                return Err("invalid metrics source".into());
            }
            let unique: BTreeSet<_> = source.series.iter().collect();
            if unique.len() != source.series.len()
                || source.series.iter().any(|s| {
                    s.is_empty()
                        || s.len() > 128
                        || !s
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b':')
                })
            {
                return Err("invalid metrics allowlist".into());
            }
            // Conservative reservation: ring capacity, map/allocator overhead and all
            // bounded identifiers; temporary scrape work is serialized below.
            allocation += 4096 + source.series.len() * 16 * 1024;
        }
        let mut log_nodes = BTreeSet::new();
        for source in &self.logs {
            if !source.path.is_absolute()
                || source.path.as_os_str().len() > 4096
                || source.node_id.len() > 128
                || source.world_id.len() > 128
                || !log_nodes.insert(&source.node_id)
                || source.tokens.len() > 128
                || source
                    .tokens
                    .iter()
                    .any(|token| DiagnosticToken::try_from(token.clone()).is_err())
            {
                return Err("invalid log source".into());
            }
            allocation += 4096 + source.tokens.len() * 256;
        }
        // One closed Line ring and its serialization buffer, including optional fields.
        allocation += 2000 * 4096;
        if allocation > BUDGET {
            return Err("diagnostics exceed 32 MiB budget".into());
        }
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct Ring(VecDeque<(i64, Option<f64>)>);
impl Ring {
    pub fn push(&mut self, at: i64, value: Option<f64>) {
        while self.0.front().is_some_and(|(old, _)| *old <= at - 3600) || self.0.len() >= 360 {
            self.0.pop_front();
        }
        self.0.push_back((at, value));
    }
    pub fn value(&self, at: i64) -> Option<f64> {
        self.0
            .iter()
            .find(|(time, _)| *time == at / 10 * 10)
            .and_then(|(_, value)| *value)
    }
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.0.len()
    }
}

pub(crate) fn parse_prometheus(text: &str, names: &[String]) -> BTreeMap<String, f64> {
    let mut values = BTreeMap::new();
    let mut duplicate = BTreeSet::new();
    for line in text.lines().filter(|line| line.len() <= 1024) {
        let mut words = line.split_whitespace();
        let Some(name) = words.next() else { continue };
        if !names.iter().any(|allowed| allowed == name) {
            continue;
        }
        let Some(value) = words
            .next()
            .and_then(|word| word.parse::<f64>().ok())
            .filter(|v| v.is_finite())
        else {
            continue;
        };
        if words.next().is_some() {
            continue;
        }
        if values.insert(name.to_string(), value).is_some() {
            duplicate.insert(name.to_string());
        }
    }
    for name in duplicate {
        values.remove(&name);
    }
    values
}

pub(crate) fn redact(raw: &str, allowed: &[String]) -> Option<DiagnosticLine> {
    if raw.len() > 8192 {
        return None;
    }
    if contains_sensitive_text(raw) {
        return None;
    }
    let input: Value = if raw.trim_start().starts_with('{') {
        let input: Value = serde_json::from_str(raw).ok()?;
        // JSON escapes must pass the same checks after decoding.
        if contains_sensitive_text(&input.to_string()) {
            return None;
        }
        input
    } else {
        let native = oteryn_error_codes::parse_line(raw).ok()?;
        if native
            .detail
            .as_deref()
            .is_some_and(contains_sensitive_text)
        {
            return None;
        }
        json!({
            "process": native.process, "ts": native.ts, "level": native.level.as_str(),
            "module": native.module, "event": native.event, "build": native.build,
            "code": native.code.map(|code| format!("E{code:04}")), "wire": native.wire,
            "world": native.world, "channel": native.channel,
        })
    };
    let mut safe = serde_json::Map::new();
    for key in [
        "process", "ts", "level", "module", "event", "build", "code", "wire", "world", "channel",
    ] {
        if let Some(value) = input.get(key) {
            if !["ts", "level", "wire"].contains(&key)
                && !value.is_null()
                && !value
                    .as_str()
                    .is_some_and(|token| allowed.iter().any(|a| a == token))
            {
                return None;
            }
            safe.insert(key.to_string(), value.clone());
        }
    }
    serde_json::from_value(Value::Object(safe)).ok()
}

fn contains_sensitive_text(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    [
        "bearer",
        "authorization",
        "seed",
        "mnemonic",
        "private_key",
        "private-key",
    ]
    .iter()
    .any(|word| text.contains(word))
}

type Samples = Arc<Mutex<BTreeMap<(String, String), Ring>>>;
struct Collector {
    binding: String,
    samples: Samples,
}
static COLLECTOR: OnceLock<Mutex<Option<Collector>>> = OnceLock::new();

fn start(config: &DiagnosticsConfig) -> Result<Samples, E> {
    config.validate().map_err(|_| E::AdmInvalidParams)?;
    let binding = digest(config).map_err(|_| E::AdmInternal)?;
    let mut collector = COLLECTOR
        .get_or_init(|| Mutex::new(None))
        .lock()
        .map_err(|_| E::AdmInternal)?;
    if let Some(active) = collector.as_ref() {
        if active.binding != binding {
            return Err(E::AdmPreconditionFailed);
        }
        return Ok(Arc::clone(&active.samples));
    }
    let samples: Samples = Arc::new(Mutex::new(BTreeMap::new()));
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_millis(100))
        .build()
        .map_err(|_| E::AdmInternal)?;
    let sources = config.metrics.clone();
    let output = Arc::clone(&samples);
    // One bounded scrape at a time. Skip a tick rather than burst after delays.
    oteryn_task_supervisor::spawn_lifecycle_supervised("admin.metrics_scrape", None, async move {
        let mut interval = tokio::time::interval(Duration::from_secs(10));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            let at = OffsetDateTime::now_utc().unix_timestamp() / 10 * 10;
            for source in &sources {
                let values = scrape(&client, source).await.unwrap_or_default();
                if let Ok(mut output) = output.lock() {
                    for name in &source.series {
                        output
                            .entry((source.node_id.clone(), name.clone()))
                            .or_default()
                            .push(at, values.get(name).copied());
                    }
                }
            }
        }
    });
    *collector = Some(Collector {
        binding,
        samples: Arc::clone(&samples),
    });
    Ok(samples)
}
async fn scrape(
    client: &reqwest::Client,
    source: &MetricSource,
) -> Result<BTreeMap<String, f64>, E> {
    let mut response = client
        .get(&source.url)
        .send()
        .await
        .map_err(|_| E::AdmTargetUnavailable)?;
    if !response.status().is_success() {
        return Err(E::AdmTargetUnavailable);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| E::AdmTargetUnavailable)?
    {
        if bytes.len() + chunk.len() > SCRAPE_BYTES {
            return Err(E::AdmLimitExceeded);
        }
        bytes.extend_from_slice(&chunk);
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| E::AdmTargetUnavailable)?;
    Ok(parse_prometheus(text, &source.series))
}
fn range(from: &str, to: &str) -> Result<(i64, i64), E> {
    let from = crate::policy::timestamp(from).ok_or(E::AdmInvalidParams)?;
    let to = crate::policy::timestamp(to).ok_or(E::AdmInvalidParams)?;
    if from < 0 || from >= to || to - from > 400 * 86400 {
        return Err(E::AdmInvalidParams);
    }
    Ok((from, to))
}
fn text_time(at: i64) -> Result<String, E> {
    OffsetDateTime::from_unix_timestamp(at)
        .map_err(|_| E::AdmInternal)?
        .format(&Rfc3339)
        .map_err(|_| E::AdmInternal)
}
fn number(value: &impl Serialize) -> Result<u64, E> {
    serde_json::to_value(value)
        .map_err(|_| E::AdmInternal)?
        .as_u64()
        .ok_or(E::AdmInternal)
}
fn scoped<'a>(
    node: &'a Option<String>,
    config: &Config,
    live: Option<&[(Uuid, Uuid)]>,
) -> Result<&'a str, E> {
    let id = required(node)?;
    let known = match live {
        Some(live) => live.iter().any(|(_, node)| node.to_string() == id),
        None => config.nodes.iter().any(|node| node == id),
    };
    if known {
        Ok(id)
    } else {
        Err(E::AdmTargetNotFound)
    }
}

/// Whether the source labelled `label` for `world` reports on `node`. A source
/// names its Node by a fixed ID. With `live` holders that ID is only a label, so
/// the source counts for the World's one current Node and never for one of several.
pub(crate) fn reports_on(
    live: Option<&[(Uuid, Uuid)]>,
    label: &str,
    world: &str,
    node: &str,
) -> bool {
    let Some(live) = live else {
        return label == node;
    };
    let mut holders = live.iter().filter(|(id, _)| id.to_string() == world);
    holders.next().is_some_and(|(_, id)| id.to_string() == node) && holders.next().is_none()
}

fn single<T>(mut sources: impl Iterator<Item = T>) -> Result<T, E> {
    match (sources.next(), sources.next()) {
        (Some(source), None) => Ok(source),
        _ => Err(E::AdmTargetUnavailable),
    }
}

pub(super) fn metrics(
    config: &Config,
    worlds: &[String],
    target: &Target,
    live: Option<&[(Uuid, Uuid)]>,
    params: MetricsParams,
) -> Result<MetricsResult, E> {
    let node = scoped(&target.node_id, config, live)?;
    let source = single(config.diagnostics.metrics.iter().filter(|s| {
        s.world_id
            .as_ref()
            .is_some_and(|w| worlds.contains(w) && reports_on(live, &s.node_id, w, node))
    }))?;
    let name = serde_json::to_value(params.metric).map_err(|_| E::AdmInternal)?;
    let name = name.as_str().ok_or(E::AdmInternal)?;
    if !source.series.iter().any(|s| s == name) {
        return Err(E::AdmTargetUnavailable);
    }
    let (from, to) = range(&params.from, &params.to)?;
    let step = i64::try_from(number(&params.step_seconds)?).map_err(|_| E::AdmInvalidParams)?;
    if to - from > 3600 || step < 10 || step % 10 != 0 {
        return Err(E::AdmInvalidParams);
    }
    let samples = start(&config.diagnostics)?;
    let samples = samples.lock().map_err(|_| E::AdmInternal)?;
    let ring = samples.get(&(source.node_id.clone(), name.to_string()));
    let mut points = Vec::new();
    let mut at = from;
    while at < to {
        points.push(json!({"at":text_time(at)?, "value":ring.and_then(|r| r.value(at))}));
        at += step;
    }
    serde_json::from_value(json!({"metric":params.metric,"points":points}))
        .map_err(|_| E::AdmInternal)
}

pub(super) async fn logs(
    config: &Config,
    worlds: &[String],
    target: &Target,
    live: Option<&[(Uuid, Uuid)]>,
    params: LogsParams,
) -> Result<LogsResult, E> {
    let node = scoped(&target.node_id, config, live)?;
    let source = single(config.diagnostics.logs.iter().filter(|s| {
        worlds.contains(&s.world_id) && reports_on(live, &s.node_id, &s.world_id, node)
    }))?;
    let from = OffsetDateTime::parse(&params.from, &Rfc3339)
        .map_err(|_| E::AdmInvalidParams)?
        .unix_timestamp_nanos();
    let to = OffsetDateTime::parse(&params.to, &Rfc3339)
        .map_err(|_| E::AdmInvalidParams)?
        .unix_timestamp_nanos();
    if from < 0 || from >= to || to - from > 400 * 86400 * 1_000_000_000i128 {
        return Err(E::AdmInvalidParams);
    }
    let permit = LOG_READER.try_acquire().map_err(|_| E::AdmBusy)?;
    let path = source.path.clone();
    let (bytes, first) = oteryn_task_supervisor::spawn_blocking_lifecycle_supervised(
        "admin.log_read",
        None,
        move || {
            use std::io::{Read, Seek};
            let _permit = permit;
            if !std::fs::metadata(&path)
                .map_err(|_| E::AdmTargetUnavailable)?
                .is_file()
            {
                return Err(E::AdmTargetUnavailable);
            }
            let mut file = std::fs::File::open(path).map_err(|_| E::AdmTargetUnavailable)?;
            let len = file.metadata().map_err(|_| E::AdmTargetUnavailable)?.len();
            let offset = len.saturating_sub(LOG_BYTES);
            let mut partial = false;
            if offset > 0 {
                file.seek(std::io::SeekFrom::Start(offset - 1))
                    .map_err(|_| E::AdmTargetUnavailable)?;
                let mut previous = [0];
                file.read_exact(&mut previous)
                    .map_err(|_| E::AdmTargetUnavailable)?;
                partial = previous[0] != b'\n';
            }
            let mut bytes = Vec::new();
            file.take(LOG_BYTES)
                .read_to_end(&mut bytes)
                .map_err(|_| E::AdmTargetUnavailable)?;
            let first = if partial {
                bytes
                    .iter()
                    .position(|&byte| byte == b'\n')
                    .map_or(bytes.len(), |i| i + 1)
            } else {
                0
            };
            Ok::<_, E>((bytes, first))
        },
    )
    .await
    .map_err(|_| E::AdmInternal)??;
    let limit = usize::try_from(number(&params.limit)?).map_err(|_| E::AdmInvalidParams)?;
    let level = params
        .level
        .map(serde_json::to_value)
        .transpose()
        .map_err(|_| E::AdmInternal)?;
    let mut lines = VecDeque::new();
    for raw in bytes[first..]
        .split(|&byte| byte == b'\n')
        .filter_map(|line| std::str::from_utf8(line).ok())
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
    {
        let Some(line) = redact(raw, &source.tokens) else {
            continue;
        };
        let safe = serde_json::to_value(&line).map_err(|_| E::AdmInternal)?;
        let ts = i128::from(safe["ts"].as_u64().ok_or(E::AdmInternal)?) * 1_000_000;
        if ts < from
            || ts >= to
            || safe["world"].as_str() != Some(&source.world_id)
            || params
                .channel_id
                .as_ref()
                .is_some_and(|c| safe["channel"].as_str() != Some(c))
            || level.as_ref().is_some_and(|l| safe["level"] != *l)
        {
            continue;
        }
        if lines.len() == limit {
            lines.pop_front();
        }
        lines.push_back(line);
    }
    serde_json::from_value(json!({"lines":lines})).map_err(|_| E::AdmInternal)
}

pub(super) async fn alerts(
    conn: &mut sqlx::PgConnection,
    worlds: &[Uuid],
    nodes: &[Uuid],
    target: &Target,
    params: AlertsParams,
) -> Result<AlertsResult, E> {
    let limit = number(&params.limit)?;
    let rows: Vec<Json<Alert>> = sqlx::query_scalar("SELECT jsonb_build_object('alert_id',alert_id::text,'kind',kind,'opened_at',to_char(opened_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'),'world_id',world_id::text,'node_id',node_id::text,'acknowledged_at',CASE WHEN acknowledged_at IS NULL THEN NULL ELSE to_char(acknowledged_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') END) FROM admin_read.alerts WHERE world_id=ANY($1) AND (node_id IS NULL OR node_id=ANY($5)) AND ($2::uuid IS NULL OR node_id=$2) AND ($3::uuid IS NULL OR alert_id>$3) ORDER BY alert_id LIMIT $4")
        .bind(worlds).bind(optional_uuid(target.node_id.as_deref())?).bind(optional_uuid(params.cursor.as_deref())?).bind(limit as i64 + 1).bind(nodes).fetch_all(conn).await.map_err(db_error)?;
    let (alerts, next_cursor) = page(json_rows(rows), limit as u16, |a| a.alert_id.clone());
    serde_json::from_value(json!({"alerts":alerts,"next_cursor":next_cursor}))
        .map_err(|_| E::AdmInternal)
}
