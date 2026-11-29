//! G33: seasonal Cake and Santa (W05d). Both producers are gated by committed annual windows
//! in `content/encounters/event-schedule/schedule.json`: piece_of_cake Feb 21 to Feb 27 and
//! christmas Dec 12 to Dec 31 (end exclusive). The server evaluates them on the reset epoch's
//! immutable Europe/Berlin activated_at decision, retained across restart and clock passage.
//! 1. Admit the node-boot character and log out (proves the run can reach the world).
//! 2. Read the active epoch's persisted seasonal keys through read-only evidence SQL.
//! 3. A closed window fails qualification because it cannot exercise the seasonal actions.
use super::*;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(60), verdict::observe(journey(clients))).await;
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

// TibiaWiki BR A Piece of Cake (rev. 420248) and Christmas (rev. 431702).
// Dates refer to the Berlin server save, with an exclusive ending save.
fn expected_g33_season(month: u8, day: u8) -> Option<&'static str> {
    match (month, day) {
        (2, 21..=26) => Some("piece_of_cake"),
        (12, 12..=30) => Some("christmas"),
        _ => None,
    }
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<(&'static str, String)> {
    let mut client = connect_world(clients, 0xe1).await?;
    client.service_liveness(Duration::from_millis(50)).await?;
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("step=logout;observed=refused".into());
    }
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
    let expected = expected_g33_season(month, day);
    let mut actual = events
        .iter()
        .map(String::as_str)
        .filter(|key| matches!(*key, "piece_of_cake" | "christmas"));
    if actual.next() != expected || actual.next().is_some() {
        return Err(
            format!("step=seasonal observed=epoch-{epoch}-decision-calendar-mismatch").into(),
        );
    }
    let detail = match expected {
        Some(_) => "needed:scripted-cake-extraction-spot-and-santa-npc-placement",
        None => "content:server-active-seasonal-window-closed",
    };
    Ok((
        "FAIL",
        format!("{detail}-epoch-{epoch}-activated-date-{month:02}-{day:02}"),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_are_start_inclusive_end_exclusive() {
        assert_eq!(expected_g33_season(2, 20), None);
        assert_eq!(expected_g33_season(2, 21), Some("piece_of_cake"));
        assert_eq!(expected_g33_season(2, 26), Some("piece_of_cake"));
        assert_eq!(expected_g33_season(2, 27), None);
        assert_eq!(expected_g33_season(12, 11), None);
        assert_eq!(expected_g33_season(12, 12), Some("christmas"));
        assert_eq!(expected_g33_season(12, 30), Some("christmas"));
        assert_eq!(expected_g33_season(12, 31), None);
    }
}
