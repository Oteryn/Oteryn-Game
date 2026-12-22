//! G33: seasonal Cake and Santa (W05d). Both producers are gated by committed annual windows
//! in `content/encounters/event-schedule/schedule.json`: piece_of_cake Feb 21 to Feb 27 and
//! christmas Dec 12 to Dec 31 (end exclusive). The server evaluates them on the reset epoch's
//! immutable Europe/Berlin activated_at decision, retained across restart and clock passage.
//! 1. Read the active epoch's persisted seasonal keys through read-only evidence SQL and
//!    require them to match the committed calendar.
//! 2. Admit the node-boot character. With christmas active, walk to the server-placed Santa,
//!    ask for the present, require one present bag (6510) and require it after a fresh
//!    admission. Santa's gift needs the same character only once.
//! 3. Only a verified closed server-active decision is content SKIPPED. An active season
//!    stays FAIL: no epoch of this run makes piece_of_cake and christmas both provable, and
//!    the Cake extraction has no driver.
use super::*;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(Duration::from_secs(60), verdict::observe(journey(clients))).await;
    let (status, detail) = match result {
        Ok(Ok(detail)) => detail,
        Ok(Err(error)) => ("FAIL", token(&error.to_string())),
        Err(_) => ("FAIL", "step=journey;observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=G33.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn token(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join("-")
}

fn seasonal_verdict(events: &[String]) -> (&'static str, String) {
    if events
        .iter()
        .any(|key| matches!(key.as_str(), "piece_of_cake" | "christmas"))
    {
        (
            "FAIL",
            "needed:piece-of-cake-reset-epoch-fixture-and-cake-extraction-driver".to_owned(),
        )
    } else {
        (
            "SKIPPED",
            "content:server-active-seasonal-window-closed".to_owned(),
        )
    }
}

const SANTA: &str = "oteryn:npc.santa_claus";
const PRESENT_BAG: u32 = 6510;

fn bags(client: &oteryn_dev_client::DevClientSession) -> TestResult<u64> {
    Ok(full_row_w19a::quantities(client)?
        .get(&PRESENT_BAG)
        .copied()
        .unwrap_or(0))
}

/// Santa is placed by the reset calendar, not by the bundle catalogue, at the first of the
/// server's Santa positions near the Thais temple (`bundle_npcs/seasonal.rs`).
async fn santa_present(clients: &SeamClients<'_>) -> TestResult {
    use oteryn_dev_client::client_runtime::npc_shop as runtime;
    use oteryn_protocol_oteryn::npc_service as wire;
    use oteryn_world_bundle::npc::{Direction, Npc, Placement};
    let npc = Npc {
        key: SANTA.to_owned(),
        placements: vec![Placement {
            x: 32357,
            y: 32210,
            floor: -7,
            direction: Direction::South,
        }],
    };
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let mut client = connect_world(clients, 0xe1).await?;
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        npc.placements.iter().any(|place| {
            place.floor == at.floor && at.x.abs_diff(place.x).max(at.y.abs_diff(place.y)) <= 3
        })
    })
    .ok_or("step=walk observed=no-route-to-santa")?;
    walk(&mut client, world, &path).await?;
    let actor = npc_lookup::live_npc(&mut client, world, &npc).await?;
    let before = bags(&client)?;
    for text in ["hi", "present"] {
        let reply = runtime::talk(
            client.session_mut(),
            &wire::NpcTalkIntent {
                npc_actor: actor,
                text: text.into(),
            },
        )
        .await?;
        if reply != wire::NpcIntentDisposition::Ok {
            return Err(format!("step=talk;text={text};observed={reply:?}").into());
        }
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while bags(&client)? != before + 1 {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "step=present observed=bags:{before}->{};needed=one-present-bag",
                bags(&client)?
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
    }
    let (result, detail, _, _) = logout_once(&mut client).await?;
    if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("step=logout observed={detail}").into());
    }
    drop(client);
    let mut fresh = connect_world(clients, 0xe2).await?;
    let durable = bags(&fresh)?;
    let (result, detail, _, _) = fixture_logout_retrying_busy(&mut fresh).await?;
    if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("step=logout observed={detail}").into());
    }
    if durable != before + 1 {
        return Err(format!("step=fresh observed=bags:{durable};needed={}", before + 1).into());
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<(&'static str, String)> {
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    let decision: Option<(String, i16, Vec<String>, i16, i16)> = sqlx::query_as(
        "SELECT a.reset_epoch::text,e.seasonal_calendar_revision,e.seasonal_event_keys, \
         extract(month FROM r.activated_at AT TIME ZONE 'Europe/Berlin')::smallint, \
         extract(day FROM r.activated_at AT TIME ZONE 'Europe/Berlin')::smallint \
         FROM game_world_reset_active a JOIN game_world_reset_epochs r USING(world_id,reset_epoch) \
         JOIN game_world_event_epochs e USING(world_id,reset_epoch) \
         WHERE a.world_id=encode($1,'hex')::uuid",
    )
    .bind(clients.world.as_slice())
    .fetch_optional(&mut connection)
    .await?;
    let (epoch, revision, events, month, day) =
        decision.ok_or("step=seasonal observed=missing-active-seasonal-decision")?;
    if revision != 1 {
        return Err(format!("step=seasonal observed=epoch-{epoch}-calendar-revision-{revision} needed=committed-seasonal-calendar-v1").into());
    }
    let month = u8::try_from(month)?;
    let day = u8::try_from(day)?;
    let expected =
        oteryn_gameplay_foundation::scheduled_events::content_schedule().seasonal_at(month, day);
    if events.iter().map(String::as_str).collect::<Vec<_>>() != expected {
        return Err(
            format!("step=seasonal observed=epoch-{epoch}-decision-calendar-mismatch").into(),
        );
    }
    let (status, mut detail) = seasonal_verdict(&events);
    if events.iter().any(|key| key == "christmas") {
        santa_present(clients).await?;
        detail = format!("santa-present-proven;{detail}");
    }
    Ok((
        status,
        format!("{detail}-epoch-{epoch}-activated-date-{month:02}-{day:02}"),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_epoch_seasonal_keys_control_verdict_instead_of_process_date() {
        for season in ["piece_of_cake", "christmas"] {
            assert_eq!(seasonal_verdict(&[season.into()]).0, "FAIL");
        }
        let closed = seasonal_verdict(&["halloween".into()]);
        assert_eq!(closed.0, "SKIPPED");
        assert!(
            closed
                .1
                .starts_with("content:server-active-seasonal-window-closed")
        );
        assert_eq!(seasonal_verdict(&[]).0, "SKIPPED");
    }

    #[test]
    fn windows_are_start_inclusive_end_exclusive() {
        let in_window = |(month, day)| {
            let events = oteryn_gameplay_foundation::scheduled_events::content_schedule()
                .seasonal_at(month, day)
                .into_iter()
                .map(str::to_owned)
                .collect::<Vec<_>>();
            seasonal_verdict(&events).0 == "FAIL"
        };
        assert!(in_window((2, 21)) && in_window((2, 26)) && !in_window((2, 27)));
        assert!(in_window((12, 12)) && in_window((12, 30)) && !in_window((12, 31)));
        assert!(!in_window((11, 10)));
    }
}
