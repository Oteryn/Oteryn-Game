use crate::read::ops::parse_prometheus;
use oteryn_admin_contracts::{Operation, Status, WireError};
use oteryn_error_codes::metrics::Registry;
use serde_json::json;
use std::{io, time::Duration};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use tokio::{sync::oneshot, task::JoinHandle};

#[path = "../../../../../apps/game-server/src/node/metrics_http.rs"]
mod exporter;

const SERIES: [(&str, f64); 5] = [
    ("error_rate_per_second", 0.3),
    ("pg_pool_wait_ms", 1.5),
    ("players_online", 4.0),
    ("queue_depth", 3.0),
    ("tick_time_ms", 6.25),
];

struct Fixture {
    url: String,
    stop: oneshot::Sender<()>,
    task: JoinHandle<io::Result<()>>,
}

impl Fixture {
    async fn start() -> Result<Self, WireError> {
        let listener = exporter::bind("127.0.0.1:0".parse()?).await?;
        let url = format!("http://{}/metrics", listener.local_addr()?);
        let (stop, stopped) = oneshot::channel();
        let registry = Registry::default();
        registry.counter("monster_ai_evaluation_total", &[]).add(9);
        registry.histogram("world_tick_ms", &[]).observe(6);
        let task = tokio::spawn(async move {
            exporter::serve(
                listener,
                || {
                    exporter::Snapshot {
                        world_id: "w-antica",
                        channel_id: "channel-b",
                        tick_time: Some(Duration::from_micros(6_250)),
                        players_online: Some(4),
                        pg: Some(exporter::PoolSnapshot {
                            waiting: 2,
                            oldest_wait: Duration::from_micros(1_500),
                            size: 1,
                            idle: 0,
                        }),
                        enforcement_queue: 1,
                        error_rate: 0.3,
                    }
                    .render(&registry)
                },
                async {
                    let _ = stopped.await;
                },
            )
            .await
        });
        Ok(Self { url, stop, task })
    }

    async fn stop(self) -> Result<(), WireError> {
        self.stop.send(()).map_err(|_| "exporter already stopped")?;
        self.task.await??;
        Ok(())
    }
}

#[tokio::test]
async fn metrics_exporter_refuses_non_loopback_bind() -> Result<(), WireError> {
    for addr in ["0.0.0.0:0", "[::]:0", "192.0.2.1:0", "[::ffff:127.0.0.1]:0"] {
        let error = exporter::bind(addr.parse()?).await.err();
        assert_eq!(
            error.map(|err| err.kind()),
            Some(io::ErrorKind::InvalidInput)
        );
    }
    Ok(())
}

#[tokio::test]
async fn metrics_exporter_output_parses_with_agent() -> Result<(), WireError> {
    let exporter = Fixture::start().await?;
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(2))
        .build()?;
    let unknown = client
        .get(exporter.url.replace("/metrics", "/health"))
        .send()
        .await?;
    assert_eq!(unknown.status(), reqwest::StatusCode::NOT_FOUND);
    let method = client.post(&exporter.url).send().await?;
    assert_eq!(method.status(), reqwest::StatusCode::METHOD_NOT_ALLOWED);

    let response = client.get(&exporter.url).send().await?.error_for_status()?;
    assert_eq!(
        response.headers()["content-type"],
        "text/plain; version=0.0.4; charset=utf-8"
    );
    let body = response.text().await?;
    assert!(body.contains("players_online{world_id=\"w-antica\",channel_id=\"channel-b\"} 4"));
    assert!(body.contains("queue_depth{queue=\"pg_holder\"} 2"));
    assert!(body.contains("queue_depth{queue=\"platform_enforcement\"} 1"));
    assert!(body.contains("pg_pool_size 1\n"));
    assert!(body.contains("pg_pool_idle 0\n"));
    assert!(body.contains("world_tick_ms_bucket{le=\"10\"} 1\n"));
    assert!(body.contains("monster_ai_evaluation_total 9\n"));
    assert_eq!(
        parse_prometheus(&body, &SERIES.map(|(name, _)| name.to_owned()))
            .into_iter()
            .collect::<Vec<_>>(),
        SERIES.map(|(name, value)| (name.to_owned(), value))
    );

    let url = exporter.url.clone();
    exporter.stop().await?;
    assert!(client.get(url).send().await.is_err());
    Ok(())
}

#[test]
fn metrics_exporter_feeds_ops_metrics_series() -> Result<(), WireError> {
    // The collector is process-wide. Isolate the scrape URL from other agent tests.
    const CHILD: &str = "OTERYN_ADM_MET_TEST_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "tests::metrics_exporter::metrics_exporter_feeds_ops_metrics_series",
            ])
            .env(CHILD, "1")
            .output()?;
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(scrape_and_query())
        })?
        .join()
        .map_err(|_| "metrics test thread panicked")?
}

async fn scrape_and_query() -> Result<(), WireError> {
    let exporter = Fixture::start().await?;
    let metric = "tick_time_ms";
    let mut agent = super::channel::agent()?;
    agent.config.diagnostics = serde_json::from_value(json!({"metrics":[{
        "node_id":"node-1","world_id":"w-antica","url":exporter.url,"series":[metric]
    }]}))?;
    let op = Operation::OpsMetricsSeries;
    agent.policy.operations.insert(
        op.name().into(),
        crate::policy::OperationPolicy {
            min_risk_class: op.minimum(),
            allowed_permissions: [op.permission().into()].into(),
            worlds: ["w-antica".into()].into(),
        },
    );
    let mut request = super::request()?;
    request.operation = op.name().into();
    request.target.node_id = Some("node-1".into());
    let now = OffsetDateTime::now_utc().unix_timestamp() / 10 * 10;
    let from = OffsetDateTime::from_unix_timestamp(now)?.format(&Rfc3339)?;
    let to = OffsetDateTime::from_unix_timestamp(now + 30)?.format(&Rfc3339)?;
    request.params = json!({"metric":metric,"from":from,"to":to,"step_seconds":10});

    // Prime the collector via its normal read path, then submit one signed query.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    loop {
        if tokio::time::Instant::now() >= deadline {
            return Err("agent did not collect tick_time_ms from the exporter".into());
        }
        let result = crate::read::execute(
            op,
            &request,
            (&agent.config, &agent.policy, &agent.signing_key),
            None,
            None,
            tokio::time::Instant::now() + Duration::from_secs(1),
        )
        .await
        .map_err(|err| format!("{err:?}"))?;
        if contains_tick_sample(&serde_json::to_value(result)?) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    request.actor.permission = op.permission().into();
    super::resign(&mut request)?;
    let response = agent
        .process(&request)
        .await
        .map_err(|err| format!("{err:?}"))?;
    assert_eq!(response.status, Status::Succeeded, "{:?}", response.error);
    let result = serde_json::to_value(response.result.ok_or("signed query has no result")?)?;
    op.validate_result(&result)?;
    assert_eq!(result["metric"], metric);
    assert!(contains_tick_sample(&result));
    exporter.stop().await
}

fn contains_tick_sample(result: &serde_json::Value) -> bool {
    result["points"]
        .as_array()
        .is_some_and(|points| points.iter().any(|point| point["value"] == json!(6.25)))
}
